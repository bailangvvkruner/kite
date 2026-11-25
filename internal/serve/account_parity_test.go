package serve_test

import (
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/auth"
	"github.com/kite-plus/kite/internal/serve"
)

// The studio's own menu is the fifth thing a browser asks for, and the last read
// the editor needs before it draws: who is signed in, whether they may change
// that, and how they are shown. It is also the first route whose answer depends
// on two kinds of stored state at once -- the account, which decides what is
// offered, and the profile, which is what is shown -- so it is where a server
// that read one of them and not the other starts to differ.

func TestTheRustApiDescribesAnAccountAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 1)

	// Before anybody has claimed the project: nothing to sign in to, and nothing
	// stored about anybody.
	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	const open = `{"protected":false,"editable":false,"removable":false,"profile_editable":false,` +
		`"min_password_length":8,"profile":{"name":"","email":""}}` + "\n"
	if body := call(t, fromGo, http.MethodGet, "/api/v1/account", nil).Body.String(); body != open {
		t.Fatalf("an open studio describes itself as %s, want %s", body, open)
	}
	sameAnswer(t, fromGo, fromRust, "/api/v1/account")

	// A studio that can be written to offers its profile to be edited, and one
	// nobody else can reach offers to be left open. Both come from `--write` and
	// from the address the server listens on, so they are compared where they
	// are told apart.
	writingRust := rustImplWriting(t, root, true)
	writingGo := newServer(t, root, serve.Options{Admin: true, Write: true}).Handler()
	writingRustProxy := newServer(t, root, serve.Options{
		Admin: true, Write: true, APIUpstream: writingRust,
	}).Handler()
	sameAnswer(t, writingGo, writingRustProxy, "/api/v1/account")
	if body := call(t, writingGo, http.MethodGet, "/api/v1/account", nil).Body.String(); !strings.Contains(
		body, `"editable":true,"removable":false,"profile_editable":true`) {
		t.Fatalf("a writable studio offers nothing: %s", body)
	}

	// Then an account, a name and a picture, all stored while the server is up,
	// which is what setup and the profile form do. Both sides read the account
	// once at startup, so both servers are made again.
	account, err := auth.SetPassword(root, "admin", "correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := auth.SaveProfile(root, auth.Profile{Name: "Ada", Email: "ada@example.com"}); err != nil {
		t.Fatal(err)
	}
	picture := aPNG()
	if _, err := auth.SaveAvatar(root, picture); err != nil {
		t.Fatal(err)
	}

	rust = rustImplWriting(t, root, true)
	fromGo = newServer(t, root, serve.Options{
		Admin: true, Write: true, Auth: auth.New(account),
	}).Handler()
	fromRust = newServer(t, root, serve.Options{
		Admin: true, Write: true, Auth: auth.New(account), APIUpstream: rust,
	}).Handler()

	// A studio with an account asks for a session before it describes itself at
	// all, and an anonymous caller is told nothing about who the account is: the
	// name is half of a credential and this caller has not supplied the other
	// half.
	sameAnswer(t, fromGo, fromRust, "/api/v1/account")
	refused := call(t, fromRust, http.MethodGet, "/api/v1/account", nil)
	if refused.Code != http.StatusUnauthorized {
		t.Fatalf("an anonymous caller was answered %d %s", refused.Code, refused.Body)
	}
	if body := refused.Body.String(); body !=
		`{"error":{"code":"unauthorized","message":"sign in to continue"}}`+"\n" {
		t.Fatalf("an anonymous caller was told %s", body)
	}

	// Asked directly as well, because the front server owns the guard while it
	// is in front: a request it refuses never reaches the port behind it, so a
	// port with no guard of its own would look finished here and be open the day
	// it is put in front.
	direct := askRust(t, rust, "/api/v1/account", "")
	if direct.Status != http.StatusUnauthorized {
		t.Fatalf("the port behind the front answered an anonymous caller %d %s",
			direct.Status, direct.Body)
	}

	// A session that remembers its browser says so, which is the only place the
	// `r` claim of a token shows up outside the cookie itself. It is minted by a
	// real sign-in rather than by Issue, because remembering is a decision of
	// the form that asked for it.
	remembered := rememberer(t, account)
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/account", remembered)
	if body := callAs(t, fromRust, http.MethodGet, "/api/v1/account", remembered).Body.String(); !strings.Contains(body, `"remembered":true`) {
		t.Fatalf("a remembered session is described as %s", body)
	}

	// Signed in, which is the answer that carries the session: one token minted
	// by the Go side, since that is the half of signing in this implementation
	// cannot do yet, and read by both.
	token, expires, err := account.Issue(time.Now(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	cookie := "kite_session=" + token
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/account", cookie)

	signed := callAs(t, fromRust, http.MethodGet, "/api/v1/account", cookie)
	var info struct {
		Protected       bool   `json:"protected"`
		User            string `json:"user"`
		Source          string `json:"source"`
		Editable        bool   `json:"editable"`
		Removable       bool   `json:"removable"`
		Avatar          string `json:"avatar"`
		ProfileEditable bool   `json:"profile_editable"`
		MinLength       int    `json:"min_password_length"`
		Profile         struct{ Name, Email string }
		Session         struct {
			ExpiresAt  string `json:"expires_at"`
			Remembered bool   `json:"remembered"`
		} `json:"session"`
	}
	if err := json.Unmarshal(signed.Body.Bytes(), &info); err != nil {
		t.Fatalf("read the account: %v", err)
	}
	if !info.Protected || info.User != "admin" || info.Source != "file" {
		t.Fatalf("a signed-in caller was told %s", signed.Body)
	}
	// `--write` and a loopback address: the password can be changed and taken
	// away, which is the pair that decides whether the studio draws those forms
	// at all.
	if !info.ProfileEditable || !info.Editable || !info.Removable {
		t.Fatalf("a writable studio on this machine cannot change its account: %s", signed.Body)
	}
	if info.Profile.Name != "Ada" || info.Profile.Email != "ada@example.com" {
		t.Fatalf("the stored name is not the one shown: %s", signed.Body)
	}
	if info.MinLength != auth.MinPasswordLength {
		t.Fatalf("the shortest password is %d, want %d", info.MinLength, auth.MinPasswordLength)
	}
	if info.Session.ExpiresAt != expires.Format(time.RFC3339) || info.Session.Remembered {
		t.Fatalf("the session is described as %+v", info.Session)
	}
	// The picture is named by its content, so that a browser holding an old one
	// under an address that never changes would be holding the wrong one.
	if !strings.HasPrefix(info.Avatar, "/api/v1/account/avatar?v=") || len(info.Avatar) !=
		len("/api/v1/account/avatar?v=")+12 {
		t.Fatalf("the picture is at %q", info.Avatar)
	}

	// And the picture itself: the type it is stored as, the address that names
	// it, and the bytes.
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/account/avatar", cookie)
	served := callAs(t, fromRust, http.MethodGet, "/api/v1/account/avatar", cookie)
	if got := served.Header().Get("Content-Type"); got != "image/png" {
		t.Fatalf("the picture is served as %q", got)
	}
	if got := served.Header().Get("Cache-Control"); got != "private, max-age=31536000, immutable" {
		t.Fatalf("the picture is cached as %q", got)
	}
	if served.Body.Len() != len(picture) {
		t.Fatalf("the picture is %d bytes, want %d", served.Body.Len(), len(picture))
	}

	// The same picture, and the same bytes, from the port behind the front: a
	// port that only answered a picture while somebody was in front of it would
	// be serving a menu it cannot fill.
	behind := askRust(t, rust, "/api/v1/account/avatar", cookie)
	if behind.Status != http.StatusOK || len(behind.Body) != len(picture) {
		t.Fatalf("the port behind the front served the picture as %d in %d bytes",
			behind.Status, len(behind.Body))
	}

	// After the picture is taken away the address stops working, and the menu
	// stops offering one. Both sides read it per request, unlike the account.
	if err := auth.RemoveAvatar(root); err != nil {
		t.Fatal(err)
	}
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/account", cookie)
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/account/avatar", cookie)
	if body := callAs(t, fromRust, http.MethodGet, "/api/v1/account/avatar", cookie); body.Code != http.StatusNotFound {
		t.Fatalf("a taken-away picture answered %d %s", body.Code, body.Body)
	}
}

// A deployment that supplies its account in the environment can have no name or
// picture stored in the project's own file, and says where the account came from
// so the studio does not offer to change what only the deployment can.
func TestTheRustApiDescribesAnEnvironmentAccountAsTheGoSideDoes(t *testing.T) {
	hash, err := auth.Hash("correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("KITE_ADMIN_USER", "deployed")
	t.Setenv("KITE_ADMIN_PASSWORD_HASH", hash)

	root := newProject(t, 1)
	account, err := auth.Open(root)
	if err != nil {
		t.Fatalf("the environment account: %v", err)
	}
	rust := rustImplWriting(t, root, true)
	fromGo := newServer(t, root, serve.Options{
		Admin: true, Write: true, Auth: auth.New(account),
	}).Handler()
	fromRust := newServer(t, root, serve.Options{
		Admin: true, Write: true, Auth: auth.New(account), APIUpstream: rust,
	}).Handler()

	// The account is only described to somebody who is signed in to it, and the
	// token has to be one this account issued, so the environment account is the
	// one asked.
	token, _, err := account.Issue(time.Now(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	cookie := "kite_session=" + token
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/account", cookie)
	body := callAs(t, fromRust, http.MethodGet, "/api/v1/account", cookie).Body.String()
	if !strings.Contains(body, `"user":"deployed"`) ||
		!strings.Contains(body, `"source":"environment"`) {
		t.Fatalf("an environment account says it came from %s", body)
	}
	// A profile can still be edited -- it is stored in the project, not in the
	// environment -- but the password cannot be changed from here.
	if !strings.Contains(body, `"editable":false,"removable":false,"profile_editable":true`) {
		t.Fatalf("an environment account offers %s", body)
	}
}

// askRust is a request sent straight to the port behind the front server, which
// is the only way to see what that port does on its own. It answers with what a
// comparison needs: a status, a header map and the bytes.
type directAnswer struct {
	Status int
	Header http.Header
	Body   []byte
}

func askRust(t *testing.T, base *url.URL, path, cookie string) directAnswer {
	t.Helper()
	target := strings.TrimSuffix(base.String(), "/") + strings.TrimPrefix(path, "/api/v1")
	req, err := http.NewRequest(http.MethodGet, target, nil)
	if err != nil {
		t.Fatal(err)
	}
	if cookie != "" {
		req.Header.Set("Cookie", cookie)
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatalf("ask the implementation at %s: %v", target, err)
	}
	defer res.Body.Close()
	body, err := io.ReadAll(res.Body)
	if err != nil {
		t.Fatal(err)
	}
	return directAnswer{Status: res.StatusCode, Header: res.Header, Body: body}
}

// rememberer signs in for real, which is what a token that remembers its browser
// is: the cookie of a person who asked not to be signed out every morning.
func rememberer(t *testing.T, account *auth.Account) string {
	t.Helper()
	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/auth/login", nil)
	if _, err := auth.New(account).SignIn(rec, req, "admin", "correct horse battery", true); err != nil {
		t.Fatalf("sign in: %v", err)
	}
	cookies := rec.Result().Cookies()
	if len(cookies) != 1 {
		t.Fatalf("signing in set %d cookies", len(cookies))
	}
	return cookies[0].Name + "=" + cookies[0].Value
}

// aPNG is the smallest valid PNG: the studio's own picture is a shrunk one, and
// this is what a sniffer has to recognize as one.
func aPNG() []byte {
	return []byte{
		0x89, 'P', 'N', 'G', 0x0d, 0x0a, 0x1a, 0x0a,
		0x00, 0x00, 0x00, 0x0d, 'I', 'H', 'D', 'R',
		0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
		0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
		0xde, 0x00, 0x00, 0x00, 0x0c, 'I', 'D', 'A', 'T',
		0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00,
		0x00, 0x01, 0x00, 0x01, 0x05, 0x18, 0xd8, 0x4e,
		0x00, 0x00, 0x00, 0x00, 'I', 'E', 'N', 'D', 0xae,
		0x42, 0x60, 0x82,
	}
}
