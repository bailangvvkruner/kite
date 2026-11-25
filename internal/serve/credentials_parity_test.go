package serve_test

import (
	"bytes"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/auth"
	"github.com/kite-plus/kite/internal/serve"
)

// The studio's account is the first part of the API whose state is a secret, and
// the first whose answers carry a cookie rather than a document. Both halves are
// compared here: giving an open studio a password, changing the one it has, and
// taking it away again -- with the two routes that mint a session in the first
// place, which is how any of it is reached.
//
// The two projects hold the same account file, byte for byte. That is not
// tidiness: a token is signed with a key derived from the account's own hash and
// secret, so the only way to ask the second question -- is a cookie minted here a
// session there? -- is for both sides to be guarding the same bytes. Two
// independently created accounts would make that check pass by refusing
// everything.

func TestTheRustApiGivesAnOpenStudioAPassword(t *testing.T) {
	p := &pair{goRoot: newProject(t, 1), rustRoot: newProject(t, 1)}
	p.fromGo = newServer(t, p.goRoot, serve.Options{Admin: true, Write: true}).Handler()
	p.fromRust = newServer(t, p.rustRoot, serve.Options{
		Admin: true, Write: true,
		APIUpstream: rustImplWriting(t, p.rustRoot, true),
	}).Handler()

	// Nothing to store, said in the field it would have been stored in.
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{}, "")
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"password": "short",
	}, "")
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"user": "ad\u0000min", "password": "correct horse battery",
	}, "")
	// A name of nothing but spaces is no name at all, which is the default an
	// open studio gives itself -- and the password is still checked.
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"user": "   ", "password": "short",
	}, "")

	want := sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"password": "correct horse battery",
	}, "")
	if body := want.Body.String(); !strings.Contains(body, `"protected":true,"user":"admin"`) {
		t.Fatalf("the studio was given a password and says %s", body)
	}
	// Whoever chose the password is signed in by having chosen it, rather than
	// being asked for the password they just typed.
	if body := want.Body.String(); !strings.Contains(body, `"session":{"expires_at":"`) {
		t.Fatalf("whoever set the password was not signed in: %s", body)
	}

	// Each side stored an account: the same name, and a password that verifies.
	// The two files are not the same bytes -- the salt and the session secret are
	// minted rather than derived, which is what they are for -- so the session
	// each side minted is only asked about its own account here. The pair below,
	// whose projects hold one file, is where a cookie is asked to be a session on
	// both sides at once.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		account, err := auth.Load(root)
		if err != nil {
			t.Fatalf("%s: %v", root, err)
		}
		if account.User() != "admin" {
			t.Fatalf("%s: the account is %q", root, account.User())
		}
		if err := account.Verify("admin", "correct horse battery"); err != nil {
			t.Fatalf("%s: the stored password does not verify: %v", root, err)
		}
	}
	if body := send(t, p.fromRust, http.MethodGet, "/api/v1/account", nil,
		signIn(t, p.fromRust, "admin", "correct horse battery", false),
	).Body.String(); !strings.Contains(body, `"user":"admin"`) {
		t.Fatalf("the session the password was set with says %s", body)
	}
}

// A pair whose two projects hold the same account, byte for byte.
func accountPair(t *testing.T, password string, write bool) (*pair, *auth.Account) {
	t.Helper()
	p := &pair{goRoot: newProject(t, 1), rustRoot: newProject(t, 1)}
	account, err := auth.SetPassword(p.goRoot, "admin", password)
	if err != nil {
		t.Fatal(err)
	}
	copyAccount(t, p.goRoot, p.rustRoot)

	p.fromGo = newServer(t, p.goRoot, serve.Options{
		Admin: true, Write: write, Auth: auth.New(account),
	}).Handler()
	p.fromRust = newServer(t, p.rustRoot, serve.Options{
		Admin: true, Write: write, Auth: auth.New(account),
		APIUpstream: rustImplWriting(t, p.rustRoot, write),
	}).Handler()
	return p, account
}

// copyAccount puts one project's account file in another, which is what makes a
// session interchangeable between the two.
func copyAccount(t *testing.T, from, to string) {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(from, filepath.FromSlash(auth.File)))
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(to, filepath.FromSlash(auth.File))
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
}

// send is call for a request that carries a cookie, which every route here but
// signing in does.
func send(t *testing.T, h http.Handler, method, path string, body any, cookie string) *httptest.ResponseRecorder {
	t.Helper()
	return sendWith(t, h, method, path, body, cookie, "", "")
}

// sendWith is send with one more header, for the one route whose answer depends
// on where the visitor came from.
func sendWith(t *testing.T, h http.Handler, method, path string, body any, cookie, header, value string) *httptest.ResponseRecorder {
	t.Helper()
	var data []byte
	if body != nil {
		var err error
		if data, err = json.Marshal(body); err != nil {
			t.Fatal(err)
		}
	}
	req := httptest.NewRequest(method, path, bytes.NewReader(data))
	req.Header.Set("Content-Type", "application/json")
	if cookie != "" {
		req.Header.Set("Cookie", cookie)
	}
	if header != "" {
		req.Header.Set(header, value)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// sameSendBoth runs one write on both sides and compares the whole answer: the
// status, the headers a browser acts on, the body with the second a session was
// minted at blanked out, and the cookie with its token blanked out.
func sameSendBoth(t *testing.T, p *pair, method, path string, body any, cookie string) (*httptest.ResponseRecorder, *httptest.ResponseRecorder) {
	t.Helper()
	want := send(t, p.fromGo, method, path, body, cookie)
	got := send(t, p.fromRust, method, path, body, cookie)
	sameAnswers(t, method+" "+path, want, got)
	return want, got
}

// sameSend is sameSendBoth for a request whose answer is not a session.
func sameSend(t *testing.T, p *pair, method, path string, body any, cookie string) *httptest.ResponseRecorder {
	t.Helper()
	from, _ := sameSendBoth(t, p, method, path, body, cookie)
	return from
}

func sameAnswers(t *testing.T, what string, want, got *httptest.ResponseRecorder) {
	t.Helper()
	if want.Code != got.Code {
		t.Fatalf("%s: status: go %d, rust %d\n  go:   %s\n  rust: %s",
			what, want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control", "Retry-After"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: %s: go %q, rust %q", what, header, a, b)
		}
	}
	a, b := withoutMoment(want.Body.String()), withoutMoment(got.Body.String())
	if a != b {
		t.Fatalf("%s: body differs\n%s", what, differ(a, b))
	}
	// A refusal is only half compared by its status: the field it names is what
	// a client corrects.
	if want.Code >= 400 && want.Body.Len() < 10 {
		t.Fatalf("%s: go answered %d with a body it did not explain: %q", what, want.Code, want.Body)
	}
	sameCookie(t, what, want, got)
}

// sessionMoment is the instant a session ends, in the two places an answer names
// it. The shape is the contract, the value is not: the two questions are
// milliseconds apart and an answer names the second.
var sessionMoment = regexp.MustCompile(`"expires_at":"[^"]*"`)

var cookieMoment = regexp.MustCompile(`Expires=[^;]*`)

// withoutMoment blanks the instant a session ends out of an answer body.
func withoutMoment(body string) string {
	return sessionMoment.ReplaceAllString(body, `"expires_at":"<moment>"`)
}

// sameCookie compares two answers' cookies: how many there are, and every
// attribute but the token and the second it was minted.
func sameCookie(t *testing.T, what string, want, got *httptest.ResponseRecorder) {
	t.Helper()
	a, b := want.Header().Values("Set-Cookie"), got.Header().Values("Set-Cookie")
	if len(a) != len(b) {
		t.Fatalf("%s: go set %d cookies, rust %d\n  go:   %q\n  rust: %q", what, len(a), len(b), a, b)
	}
	for i := range a {
		if x, y := withoutToken(a[i]), withoutToken(b[i]); x != y {
			t.Fatalf("%s: Set-Cookie: go %q, rust %q", what, a[i], b[i])
		}
	}
}

// withoutToken blanks the token and the instant out of one Set-Cookie header.
func withoutToken(cookie string) string {
	if value := cookieValue(cookie); value != "" {
		cookie = strings.Replace(cookie, "kite_session="+value, "kite_session=<token>", 1)
	}
	return cookieMoment.ReplaceAllString(cookie, "Expires=<moment>")
}

// cookieValue is the session token of a Set-Cookie header, or "".
func cookieValue(cookie string) string {
	const name = "kite_session="
	if !strings.HasPrefix(cookie, name) {
		return ""
	}
	rest := cookie[len(name):]
	if end := strings.IndexByte(rest, ';'); end >= 0 {
		return rest[:end]
	}
	return rest
}

// cookiesOf is the token of every session cookie an answer set.
func cookiesOf(t *testing.T, rec *httptest.ResponseRecorder) []string {
	t.Helper()
	var tokens []string
	for _, cookie := range rec.Result().Cookies() {
		tokens = append(tokens, cookie.Value)
	}
	return tokens
}

// sessionOf is the cookie an answer set, which every answer that signs somebody
// in sets exactly one of.
func sessionOf(t *testing.T, rec *httptest.ResponseRecorder) string {
	t.Helper()
	tokens := cookiesOf(t, rec)
	if len(tokens) != 1 {
		t.Fatalf("an answer of %d set %d cookies: %s", rec.Code, len(tokens), rec.Body)
	}
	return "kite_session=" + tokens[0]
}

// signIn signs in and hands back the cookie, which is the session every route
// below is asked with.
func signIn(t *testing.T, h http.Handler, user, password string, remember bool) string {
	t.Helper()
	rec := send(t, h, http.MethodPost, "/api/v1/auth/login", map[string]any{
		"user": user, "password": password, "remember": remember,
	}, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("signing in got %d %s", rec.Code, rec.Body)
	}
	return sessionOf(t, rec)
}

func TestTheRustApiChangesAPasswordAsTheGoSideDoes(t *testing.T) {
	p, _ := accountPair(t, "correct horse battery", true)
	cookie := signIn(t, p.fromGo, "admin", "correct horse battery", false)

	// The current password is what a change is made against, not the cookie:
	// whoever finds a signed-in browser must not be able to lock its owner out.
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"current_password": "wrong horse battery", "password": "another battery",
	}, cookie)
	// No current password at all is the same refusal.
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"user": "somebody else",
	}, cookie)
	// And nothing to change is its own answer, told apart from a wrong password.
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery",
	}, cookie)
	// A name sent back unchanged is not a change either, which is what lets the
	// form post it along with a new password.
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery", "user": "admin",
	}, cookie)
	// A field the route does not have is refused rather than dropped.
	sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery", "nope": 1,
	}, cookie)

	// A new name, which is a change on its own and keeps the password.
	ours, theirs := sameSendBoth(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery", "user": "ada",
	}, cookie)
	if body := ours.Body.String(); !strings.Contains(body, `"user":"ada"`) {
		t.Fatalf("the account was renamed and says %s", body)
	}
	// The name is part of the key a token is signed with, so renaming ends every
	// session -- the one the rename was asked with included -- and hands back a
	// new one. From here each side carries its own session, because the two
	// projects now hold two account files: the salt a password is hashed with is
	// minted rather than derived, so the key on one side is no longer the key on
	// the other. A server has one account file, and a token is a signature over
	// it; that is the whole of the contract.
	for _, side := range []struct {
		name string
		h    http.Handler
		rec  *httptest.ResponseRecorder
	}{
		{"go", p.fromGo, ours},
		{"rust", p.fromRust, theirs},
	} {
		if refused := callAs(t, side.h, http.MethodGet, "/api/v1/account", cookie); refused.Code !=
			http.StatusUnauthorized {
			t.Fatalf("%s: the session from before the rename is answered %d %s",
				side.name, refused.Code, refused.Body)
		}
		if body := send(t, side.h, http.MethodGet, "/api/v1/account", nil,
			sessionOf(t, side.rec)).Body.String(); !strings.Contains(body, `"user":"ada"`) {
			t.Fatalf("%s: the session the rename handed back says %s", side.name, body)
		}
	}

	// A new password, asked with each side's own session: the form is told to keep
	// working rather than to sign in again, and the answer is the same on both.
	changed := map[string]*httptest.ResponseRecorder{}
	for name, side := range map[string]struct {
		h      http.Handler
		cookie string
	}{
		"go":   {p.fromGo, sessionOf(t, ours)},
		"rust": {p.fromRust, sessionOf(t, theirs)},
	} {
		changed[name] = send(t, side.h, http.MethodPut, "/api/v1/account/credentials", map[string]any{
			"current_password": "correct horse battery", "password": "new horse battery",
		}, side.cookie)
	}
	sameAnswers(t, "changing a password", changed["go"], changed["rust"])

	// The new password is the one the next sign-in is asked for, and the form that
	// changed it was not signed out by the change.
	for name, side := range map[string]struct {
		h   http.Handler
		old string
		rec *httptest.ResponseRecorder
	}{
		"go":   {p.fromGo, sessionOf(t, ours), changed["go"]},
		"rust": {p.fromRust, sessionOf(t, theirs), changed["rust"]},
	} {
		if refused := callAs(t, side.h, http.MethodGet, "/api/v1/account", side.old); refused.Code !=
			http.StatusUnauthorized {
			t.Fatalf("%s: the session from before the change is answered %d %s",
				name, refused.Code, refused.Body)
		}
		if body := send(t, side.h, http.MethodGet, "/api/v1/account", nil,
			sessionOf(t, side.rec)).Body.String(); !strings.Contains(body, `"user":"ada"`) {
			t.Fatalf("%s: the session the change handed back says %s", name, body)
		}
		if refused := send(t, side.h, http.MethodPost, "/api/v1/auth/login", map[string]any{
			"user": "ada", "password": "correct horse battery",
		}, ""); refused.Code != http.StatusUnauthorized {
			t.Fatalf("%s: the password from before the change still signs in: %d %s",
				name, refused.Code, refused.Body)
		}
		if rec := send(t, side.h, http.MethodPost, "/api/v1/auth/login", map[string]any{
			"user": "ada", "password": "new horse battery",
		}, ""); rec.Code != http.StatusOK {
			t.Fatalf("%s: the new password does not sign in: %d %s", name, rec.Code, rec.Body)
		}
	}

	// Both sides wrote the same account: the name, and a password that verifies.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		stored, err := auth.Load(root)
		if err != nil {
			t.Fatalf("%s: %v", root, err)
		}
		if stored.User() != "ada" {
			t.Fatalf("%s: the account is %q", root, stored.User())
		}
		if err := stored.Verify("ada", "new horse battery"); err != nil {
			t.Fatalf("%s: the new password does not verify: %v", root, err)
		}
		if err := stored.Verify("ada", "correct horse battery"); err == nil {
			t.Fatalf("%s: the old password still verifies", root)
		}
	}

	// A server that was started to be read from cannot store an account, and
	// says so before it looks at the body.
	readOnly, _ := accountPair(t, "correct horse battery", false)
	readOnlyCookie := signIn(t, readOnly.fromGo, "admin", "correct horse battery", false)
	sameSend(t, readOnly, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery", "password": "another battery",
	}, readOnlyCookie)
}

// A deployment that supplies its account in the environment can have no password
// stored in the project's own file, and says where the account came from.
func TestTheRustApiRefusesToChangeAnAccountItDidNotStore(t *testing.T) {
	hash, err := auth.Hash("correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("KITE_ADMIN_USER", "deployed")
	t.Setenv("KITE_ADMIN_PASSWORD_HASH", hash)

	p := &pair{goRoot: newProject(t, 1), rustRoot: newProject(t, 1)}
	account, err := auth.Open(p.goRoot)
	if err != nil {
		t.Fatal(err)
	}
	p.fromGo = newServer(t, p.goRoot, serve.Options{
		Admin: true, Write: true, Auth: auth.New(account),
	}).Handler()
	p.fromRust = newServer(t, p.rustRoot, serve.Options{
		Admin: true, Write: true, Auth: auth.New(account),
		APIUpstream: rustImplWriting(t, p.rustRoot, true),
	}).Handler()

	token, _, err := account.Issue(time.Now(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	cookie := "kite_session=" + token
	want := sameSend(t, p, http.MethodPut, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery", "password": "another battery",
	}, cookie)
	if body := want.Body.String(); !strings.Contains(body, `"code":"account_fixed"`) {
		t.Fatalf("an environment account answers %s", body)
	}
	// Nothing was written anywhere: the account still comes from the environment.
	if _, err := auth.Load(p.rustRoot); !errors.Is(err, auth.ErrNoAccount) {
		t.Fatalf("the rust project now holds an account: %v", err)
	}
}

func TestTheRustApiTakesAPasswordAwayAsTheGoSideDoes(t *testing.T) {
	p, _ := accountPair(t, "correct horse battery", true)
	cookie := signIn(t, p.fromGo, "admin", "correct horse battery", false)

	// The password goes, and a wrong one does not take it.
	sameSend(t, p, http.MethodDelete, "/api/v1/account/credentials", map[string]any{
		"current_password": "wrong horse battery",
	}, cookie)
	ours, theirs := sameSendBoth(t, p, http.MethodDelete, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery",
	}, cookie)
	if body := ours.Body.String(); !strings.Contains(body, `"protected":false`) {
		t.Fatalf("the password was taken away and says %s", body)
	}
	// The cookie ends here, and the words it ends with are the contract: they are
	// what a browser reads to drop it. Not even the date is blanked out -- an
	// expiry in the past is the whole point, and the epoch is where every browser
	// agrees it has been.
	cleared := `kite_session=; Path=/; Expires=Thu, 01 Jan 1970 00:00:01 GMT; ` +
		`Max-Age=0; HttpOnly; SameSite=Lax`
	for name, rec := range map[string]*httptest.ResponseRecorder{"go": ours, "rust": theirs} {
		if got := rec.Header().Get("Set-Cookie"); got != cleared {
			t.Fatalf("%s cleared the cookie with %q, want %q", name, got, cleared)
		}
	}

	// An open studio again: answered without a session, and with nothing stored.
	sameAnswerWith(t, p.fromGo, p.fromRust, http.MethodGet, "/api/v1/account", "")
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if _, err := auth.Load(root); !errors.Is(err, auth.ErrNoAccount) {
			t.Fatalf("%s still holds an account: %v", root, err)
		}
	}
	// And there is nothing left to take away.
	sameSend(t, p, http.MethodDelete, "/api/v1/account/credentials", map[string]any{
		"current_password": "correct horse battery",
	}, cookie)
}

func TestTheRustApiSignsInAndOutAsTheGoSideDoes(t *testing.T) {
	// An open studio has no account to sign in to, and says so rather than
	// refusing for a reason that would suggest one exists.
	open := &pair{goRoot: newProject(t, 1), rustRoot: newProject(t, 1)}
	open.fromGo = newServer(t, open.goRoot, serve.Options{Admin: true, Write: true}).Handler()
	open.fromRust = newServer(t, open.rustRoot, serve.Options{
		Admin: true, Write: true,
		APIUpstream: rustImplWriting(t, open.rustRoot, true),
	}).Handler()
	sameSend(t, open, http.MethodPost, "/api/v1/auth/login", map[string]any{
		"user": "admin", "password": "correct horse battery",
	}, "")

	p, _ := accountPair(t, "correct horse battery", true)

	// One message for a wrong name and a wrong password: telling them apart
	// would turn the form into a way to ask whether an account exists.
	sameSend(t, p, http.MethodPost, "/api/v1/auth/login", map[string]any{
		"user": "admin", "password": "wrong horse battery",
	}, "")
	sameSend(t, p, http.MethodPost, "/api/v1/auth/login", map[string]any{
		"user": "somebody", "password": "correct horse battery",
	}, "")

	// The session itself: a cookie that ends with the browser window, and an
	// answer that describes it.
	want := sameSend(t, p, http.MethodPost, "/api/v1/auth/login", map[string]any{
		"user": "admin", "password": "correct horse battery",
	}, "")
	if body := want.Body.String(); !strings.Contains(
		body, `"required":true,"authenticated":true,"user":"admin","expires_at":"`) {
		t.Fatalf("signing in answered %s", body)
	}
	cookie := sessionOf(t, want)
	if got := withoutToken(want.Header().Get("Set-Cookie")); got !=
		"kite_session=<token>; Path=/; HttpOnly; SameSite=Lax" {
		t.Fatalf("a session that ends with the window is set as %q", got)
	}
	// Seen from the other side, the same cookie is a session, and the menu's own
	// answer says whose.
	sameAnswerWith(t, p.fromGo, p.fromRust, http.MethodGet, "/api/v1/account", cookie)
	if body := send(t, p.fromRust, http.MethodGet, "/api/v1/auth/session", nil, cookie).Body.String(); !strings.Contains(
		body, `"authenticated":true,"user":"admin"`) {
		t.Fatalf("the session is described as %s", body)
	}

	// A session that remembers its browser keeps it past the window, which is
	// the only difference the form makes -- and the answer names the instant.
	keptRec := sameSend(t, p, http.MethodPost, "/api/v1/auth/login", map[string]any{
		"user": "admin", "password": "correct horse battery", "remember": true,
	}, "")
	// Thirty days, counted down from the instant the cookie was written rather
	// than from the second it names, so a session minted partway through a second
	// is written one second shorter. Both numbers are the same lifetime; the two
	// sides agreeing on which one is the comparison above.
	kept := withoutToken(keptRec.Header().Get("Set-Cookie"))
	head := "kite_session=<token>; Path=/; Expires=<moment>; Max-Age="
	tail := "; HttpOnly; SameSite=Lax"
	if !strings.HasPrefix(kept, head) || !strings.HasSuffix(kept, tail) {
		t.Fatalf("a remembered session is set as %q", kept)
	}
	if age := strings.TrimSuffix(strings.TrimPrefix(kept, head), tail); age != "2592000" &&
		age != "2591999" {
		t.Fatalf("a remembered session lasts %s seconds, which is not thirty days", age)
	}
	if raw := keptRec.Header().Get("Set-Cookie"); !strings.Contains(raw, "GMT;") {
		t.Fatalf("a remembered session ends at %q, which is not an HTTP date", raw)
	}
	keptCookie := sessionOf(t, keptRec)
	sameAnswerWith(t, p.fromGo, p.fromRust, http.MethodGet, "/api/v1/account", keptCookie)
	if body := send(t, p.fromRust, http.MethodGet, "/api/v1/account", nil, keptCookie).Body.String(); !strings.Contains(
		body, `"remembered":true`) {
		t.Fatalf("a remembered session is described as %s", body)
	}

	// Behind a proxy that says the visitor is on https, the cookie is only ever
	// sent back over https, and the one that ends a session is too.
	var secured []string
	for _, side := range []http.Handler{p.fromGo, p.fromRust} {
		rec := sendWith(t, side, http.MethodPost, "/api/v1/auth/login", map[string]any{
			"user": "admin", "password": "correct horse battery",
		}, "", "X-Forwarded-Proto", "https")
		if rec.Code != http.StatusOK {
			t.Fatalf("signing in over https got %d %s", rec.Code, rec.Body)
		}
		got := withoutToken(rec.Header().Get("Set-Cookie"))
		if !strings.HasSuffix(got, "; Secure; SameSite=Lax") {
			t.Fatalf("a session minted over https is set as %q", got)
		}
		secured = append(secured, got)
	}
	if secured[0] != secured[1] {
		t.Fatalf("a session over https is set as %q and %q", secured[0], secured[1])
	}

	// Signing out says nothing about whether there was a session to end, and
	// clears the cookie with the words a browser acts on.
	want = sameSend(t, p, http.MethodPost, "/api/v1/auth/logout", nil, cookie)
	if want.Code != http.StatusNoContent || want.Body.Len() != 0 {
		t.Fatalf("signing out answered %d %q", want.Code, want.Body)
	}
	cleared := `kite_session=; Path=/; Expires=Thu, 01 Jan 1970 00:00:01 GMT; ` +
		`Max-Age=0; HttpOnly; SameSite=Lax`
	if got := want.Header().Get("Set-Cookie"); got != cleared {
		t.Fatalf("signing out cleared the cookie with %q, want %q", got, cleared)
	}

	// Signing out everywhere else: the account gets a new secret, so every token
	// minted before now stops being a session -- except the one that asked, which
	// is issued again. A secret is minted rather than derived, so from here each
	// side carries its own session.
	ours, theirs := sameSendBoth(t, p, http.MethodDelete, "/api/v1/account/sessions", nil, cookie)
	for _, side := range []struct {
		name string
		h    http.Handler
		rec  *httptest.ResponseRecorder
	}{
		{"go", p.fromGo, ours},
		{"rust", p.fromRust, theirs},
	} {
		if refused := callAs(t, side.h, http.MethodGet, "/api/v1/account", cookie); refused.Code !=
			http.StatusUnauthorized {
			t.Fatalf("%s: the old session is still one: %d %s",
				side.name, refused.Code, refused.Body)
		}
		if body := send(t, side.h, http.MethodGet, "/api/v1/account", nil,
			sessionOf(t, side.rec)).Body.String(); !strings.Contains(body, `"user":"admin"`) {
			t.Fatalf("%s: the session signing out everywhere handed back says %s", side.name, body)
		}
	}
}

func TestTheRustApiCountsFailedSignInsTheWayTheGoSideDoes(t *testing.T) {
	p, _ := accountPair(t, "correct horse battery", true)

	// Each side is put through the whole script on its own rather than in step,
	// because a wait is measured from the failure that earned it. A step taken on
	// one side costs the other side the time it took -- and that is long enough,
	// on a machine where one of the two spend a second and a half on a password,
	// to turn "too many attempts" into a sign in all by itself. The same script on
	// both sides, and the transcripts compared one answer at a time.
	script := func(h http.Handler) []*httptest.ResponseRecorder {
		var answers []*httptest.ResponseRecorder
		for _, password := range []string{
			// Six guesses are free -- five is already well past a typo.
			"wrong horse battery", "wrong horse battery", "wrong horse battery",
			"wrong horse battery", "wrong horse battery", "wrong horse battery",
			// The seventh waits.
			"wrong horse battery",
			// And so does the right password: the door is shut, not the lock, and an
			// attempt turned away at the door does not make the wait longer -- only a
			// password actually guessed wrong does that.
			"correct horse battery",
		} {
			answers = append(answers, send(t, h, http.MethodPost, "/api/v1/auth/login",
				map[string]any{"user": "admin", "password": password}, ""))
		}
		// The wait ends by itself, at the second it promised.
		time.Sleep(1200 * time.Millisecond)
		for _, password := range []string{
			"correct horse battery",
			// One success is all it takes: the next wrong guess is free again.
			"wrong horse battery",
		} {
			answers = append(answers, send(t, h, http.MethodPost, "/api/v1/auth/login",
				map[string]any{"user": "admin", "password": password}, ""))
		}
		return answers
	}
	steps := []string{
		"the first guess", "the second guess", "the third guess", "the fourth guess",
		"the fifth guess", "the sixth guess", "the seventh guess",
		"the right password while the door is shut", "the right password once the wait is over",
		"the guess after a sign in",
	}
	ours, theirs := script(p.fromGo), script(p.fromRust)
	for i := range ours {
		sameAnswers(t, steps[i], ours[i], theirs[i])
	}

	// The answers say how many guesses are left only by getting slower, and how
	// long is left in a header a client can read without parsing a sentence.
	if body := ours[5].Body.String(); !strings.Contains(body, `"code":"unauthorized"`) {
		t.Fatalf("the sixth guess is answered %s", body)
	}
	if body := ours[6].Body.String(); !strings.Contains(body, `"code":"too_many_attempts"`) ||
		!strings.Contains(body, "try again in 1s") {
		t.Fatalf("the seventh guess is answered %s", body)
	}
	if got := ours[6].Header().Get("Retry-After"); got != "1" {
		t.Fatalf("the wait is %q, want 1", got)
	}
	if body := ours[7].Body.String(); !strings.Contains(body, `"code":"too_many_attempts"`) {
		t.Fatalf("the right password is answered %s while the door is shut", body)
	}
	if ours[8].Code != http.StatusOK {
		t.Fatalf("the wait ended and signing in got %d %s", ours[8].Code, ours[8].Body)
	}
	if body := ours[9].Body.String(); !strings.Contains(body, `"code":"unauthorized"`) {
		t.Fatalf("the guess after a sign in is answered %s", body)
	}
}
