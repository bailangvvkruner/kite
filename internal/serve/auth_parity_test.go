package serve_test

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/auth"
	"github.com/kite-plus/kite/internal/serve"
)

// The fourth API route to move is GET /api/v1/auth/session, and it is the door
// the rest of the studio stands behind: a screen asks who it is talking to
// before it draws anything, so a 501 here is not a screen with a hole in it but
// a 500 screen.
//
// Two things make it different from the three routes that came before. It is the
// first whose answer is about the caller rather than about the project, so the
// same URL has to be asked twice -- with a cookie and without -- and a port that
// only compared the anonymous answer would look finished while signing nobody
// in. And it is the first to read a file the studio itself writes: the account
// is created during setup, at runtime, while the server is already up.
func TestTheRustApiSaysWhoIsSignedInAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)

	// A project nobody has claimed. There is no account, so there is nothing to
	// sign in to and the studio is simply open.
	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/auth/session", "")
	// And the answer says something: two sides that both answered nothing would
	// compare equal and prove nothing.
	const open = `{"required":false,"authenticated":false}` + "\n"
	if body := call(t, fromGo, http.MethodGet, "/api/v1/auth/session", nil).Body.String(); body != open {
		t.Fatalf("a project with no account answered %s, want %s", body, open)
	}

	// The account appears while the server is up, which is what setup does. Both
	// sides read it once, at startup, so both servers are made again.
	account, err := auth.SetPassword(root, "admin", "correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	rust = rustImpl(t, root)
	fromGo = newServer(t, root, serve.Options{Admin: true, Auth: auth.New(account)}).Handler()
	fromRust = newServer(t, root, serve.Options{
		Admin: true, Auth: auth.New(account), APIUpstream: rust,
	}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/auth/session", "")
	if body := call(t, fromGo, http.MethodGet, "/api/v1/auth/session", nil).Body.String(); body !=
		`{"required":true,"authenticated":false}`+"\n" {
		t.Fatalf("an unsigned caller was told %s", body)
	}

	// A session minted by the Go side is a session the Rust side can read. That
	// is the whole contract: one of them issues the cookie today, and the other
	// has to answer for it tomorrow, or every screen behind the door signs its
	// author out.
	token, expires, err := account.Issue(time.Now(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	cookie := "kite_session=" + token
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/auth/session", cookie)

	signed := callAs(t, fromRust, http.MethodGet, "/api/v1/auth/session", cookie)
	var info struct {
		Required      bool   `json:"required"`
		Authenticated bool   `json:"authenticated"`
		User          string `json:"user"`
		ExpiresAt     string `json:"expires_at"`
	}
	if err := json.Unmarshal(signed.Body.Bytes(), &info); err != nil {
		t.Fatalf("read the session: %v", err)
	}
	if !info.Authenticated || info.User != "admin" {
		t.Fatalf("a signed-in caller was told %s", signed.Body)
	}
	// The expiry is the one the token carries, to the second, in the caller's
	// own time zone -- not "an hour from now" recomputed on each request, which
	// would be a new answer every second and a session that never ends.
	if want := expires.Format(time.RFC3339); info.ExpiresAt != want {
		t.Fatalf("the session ends at %s, the token says %s", info.ExpiresAt, want)
	}

	// Everything that is not a session this account signed. Each is compared
	// rather than merely refused: a session is a door, and the shape of its
	// refusal is what a client acts on.
	expired, _, err := account.Issue(time.Now().Add(-2*time.Hour), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	// A password change rotates the secret the sessions are signed with, so a
	// token minted before it is no longer a session -- for a server that has
	// already read the new account.
	rotated, err := auth.SetPassword(root, "admin", "another correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	stale, _, err := rotated.Issue(time.Now(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	for _, rejected := range []struct{ name, token string }{
		{"a signature broken in its last byte", oneByteDifferent(token)},
		{"a token that has run out", expired},
		{"a token with no signature", strings.Split(token, ".")[0] + "." + strings.Split(token, ".")[1]},
		{"a token signed after the secret was rotated", stale},
		{"not a token at all", "hello"},
	} {
		t.Run(rejected.name, func(t *testing.T) {
			sameAnswerWith(t, fromGo, fromRust, http.MethodGet,
				"/api/v1/auth/session", "kite_session="+rejected.token)
		})
	}

	// A cookie sent next to others is still found, and a name it does not carry
	// is not a session. Both servers read the account once, when they started,
	// which is why the token from before the password change still works here:
	// a password change is a new sign-in, not a different server.
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/auth/session",
		"theme=dark; kite_session="+token+"; other=1")
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/auth/session",
		"not_kite_session="+token)
}

// A deployment can supply its account in the environment instead of storing one,
// and this has to agree in both spellings: a hash that is verified in one and not
// the other is a studio that works until the day it is deployed.
func TestTheRustApiReadsAnAccountFromTheEnvironmentAsTheGoSideDoes(t *testing.T) {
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
	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true, Auth: auth.New(account)}).Handler()
	fromRust := newServer(t, root, serve.Options{
		Admin: true, Auth: auth.New(account), APIUpstream: rust,
	}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/auth/session", "")

	// A stored hash is the same hash on both sides, so a session signed from it
	// is too -- which is what makes a deployment that would rather not keep a
	// password in a process listing able to keep its sessions.
	token, _, err := account.Issue(time.Now(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet,
		"/api/v1/auth/session", "kite_session="+token)

	signed := callAs(t, fromRust, http.MethodGet, "/api/v1/auth/session", "kite_session="+token)
	if !strings.Contains(signed.Body.String(), `"user":"deployed"`) {
		t.Fatalf("the environment account signed in as nobody: %s", signed.Body)
	}
}

// A password in the environment, rather than its hash, is hashed at startup with
// a fresh salt -- Go's rule, and now this one's. Two servers therefore sign with
// two different keys even when they were started from the same password, and a
// token minted by one is not a session for the other. That is a real limit of
// the migration and it is recorded as one: while the Go side is in front, a
// deployment in this shape would sign its author out at every request.
//
// What can be compared is everything that does not depend on the key, which is
// where a mistyped environment variable would otherwise show up.
func TestTheRustApiHashesAPasswordFromTheEnvironmentLikeTheGoSide(t *testing.T) {
	t.Setenv("KITE_ADMIN_USER", "deployed")
	t.Setenv("KITE_ADMIN_PASSWORD", "correct horse battery")

	root := newProject(t, 1)
	account, err := auth.Open(root)
	if err != nil {
		t.Fatalf("the environment account: %v", err)
	}
	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true, Auth: auth.New(account)}).Handler()
	fromRust := newServer(t, root, serve.Options{
		Admin: true, Auth: auth.New(account), APIUpstream: rust,
	}).Handler()

	// The account is there, which is the half of the answer that does not depend
	// on which key signed a token.
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/auth/session", "")

	signed := callAs(t, fromRust, http.MethodGet, "/api/v1/auth/session", "")
	if !strings.Contains(signed.Body.String(), `"required":true`) ||
		strings.Contains(signed.Body.String(), `"authenticated":true`) {
		t.Fatalf("a server started from the environment said %s", signed.Body)
	}
}

// oneByteDifferent is a token with its last byte replaced, so that a signature
// is wrong in a way that cannot accidentally be right.
func oneByteDifferent(token string) string {
	if token[len(token)-1] == 'A' {
		return token[:len(token)-1] + "B"
	}
	return token[:len(token)-1] + "A"
}

// callAs is call for a request that carries a cookie, which is how a route that
// answers about its caller is asked.
func callAs(t *testing.T, h http.Handler, method, path, cookie string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(method, path, nil)
	// The same header call sets, so that the two requests differ in nothing but
	// what this is here to vary.
	req.Header.Set("Content-Type", "application/json")
	if cookie != "" {
		req.Header.Set("Cookie", cookie)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}
