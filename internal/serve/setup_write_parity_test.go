package serve_test

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// A studio that other machines can reach and that nobody owns has to be
// answered by something. The Go side answers it by coming up in setup: the form
// that claims it answers, and nothing else does, until somebody has an account.
// The Rust side is held to the same window, because the window is what makes a
// container installable from a browser at all -- and because a window that is
// wider on one side is content handed to whoever reaches it first.

// waiting starts both servers the way such a deployment is started: an address
// other machines can reach, no account, and --write. The Rust implementation is
// told to listen on the same address, and says where to connect instead.
func waiting(t *testing.T, root string, write bool) (goHandler http.Handler, rustBase *url.URL, rustHandler http.Handler) {
	t.Helper()
	rust := rustImplOn(t, root, "0.0.0.0", write)
	addr := "0.0.0.0:1717"
	fromGo := newServer(t, root, serve.Options{Admin: true, Write: write, Addr: addr})
	fromRust := newServer(t, root, serve.Options{
		Admin: true, Write: write, Addr: addr, APIUpstream: rust,
	})
	return fromGo.Handler(), rust, fromRust.Handler()
}

// tellRust asks the implementation on its own port, which while it is waiting is
// the only way to hear it: the front refuses every other path itself, before
// it forwards anything, so an answer that arrives through the front is the
// front's either way. It is also the only way to see the studio after it has
// been claimed, because a front that is still waiting never forwards that far.
func tellRust(t *testing.T, base *url.URL, method, path string, body any, cookie string) *httptest.ResponseRecorder {
	t.Helper()
	var data []byte
	if body != nil {
		var err error
		if data, err = json.Marshal(body); err != nil {
			t.Fatal(err)
		}
	}
	target := strings.TrimSuffix(base.String(), "/") + strings.TrimPrefix(path, "/api/v1")
	req, err := http.NewRequest(method, target, bytes.NewReader(data))
	if err != nil {
		t.Fatal(err)
	}
	req.Header.Set("Content-Type", "application/json")
	if cookie != "" {
		req.Header.Set("Cookie", cookie)
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatalf("ask the implementation at %s: %v", target, err)
	}
	defer res.Body.Close()
	read, err := io.ReadAll(res.Body)
	if err != nil {
		t.Fatal(err)
	}
	rec := httptest.NewRecorder()
	rec.Code = res.StatusCode
	for name, values := range res.Header {
		rec.Header()[name] = values
	}
	_, _ = rec.Body.Write(read)
	return rec
}

// The first half of the window: what the form is filled in from, and what every
// other path is told in the meantime. Both are compared as bytes, because both
// are read by a studio that decides from them what to draw.
func TestTheRustApiWaitsToBeSetUpAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	fromGo, rust, fromRust := waiting(t, root, true)

	// The form, filled in from the project as it stands.
	sameAnswer(t, fromGo, fromRust, "/api/v1/setup")
	form := call(t, fromRust, http.MethodGet, "/api/v1/setup", nil).Body.String()
	for _, want := range []string{
		`"required":true`,
		`"title":"Parity"`,
		`"base_url":"https://example.com"`,
		`"language":"en"`,
		`"user":"admin"`,
		`"min_password_length":8`,
	} {
		if !strings.Contains(form, want) {
			t.Fatalf("the form does not offer %s: %s", want, form)
		}
	}
	// What it does not offer: a site that already exists is not one the form
	// creates, so the client draws no "new site" heading.
	if strings.Contains(form, "new_site") {
		t.Fatalf("a project with a site in it offers to create one: %s", form)
	}

	// Everything else, reads included. The drafts of an unclaimed studio are not
	// a welcome message, and the two sides have to refuse the same set.
	for _, path := range []string{"/api/v1/contents", "/api/v1/settings", "/api/v1/site", "/api/v1/account"} {
		t.Run(path, func(t *testing.T) {
			want := call(t, fromGo, http.MethodGet, path, nil)
			got := tellRust(t, rust, http.MethodGet, path, nil, "")
			sameRecorded(t, "a read while waiting", want, got)
			if !strings.Contains(want.Body.String(), "setup_required") {
				t.Fatalf("the go side did not refuse %s: %s", path, want.Body)
			}
		})
	}

	// And the three that do answer while waiting answer on both sides: the form,
	// the session the studio asks first, and the description of the API.
	for _, path := range []string{"/api/v1/setup", "/api/v1/auth/session"} {
		want := call(t, fromGo, http.MethodGet, path, nil)
		got := tellRust(t, rust, http.MethodGet, path, nil, "")
		sameRecorded(t, path+" while waiting", want, got)
	}
}

// The second half: the form is answered, and the same two projects come out of
// it. What is compared is what a person would notice -- the answer, the site
// that is described, the account that is created, and the fact that the studio
// is a studio afterwards.
func TestTheRustApiIsClaimedThroughFirstRunAsTheGoSideIs(t *testing.T) {
	goRoot, rustRoot := newProject(t, 2), newProject(t, 2)
	rust := rustImplOn(t, rustRoot, "0.0.0.0", true)
	fromGo := newServer(t, goRoot, serve.Options{
		Admin: true, Write: true, Addr: "0.0.0.0:1717",
	}).Handler()

	// A field the settings endpoint would refuse is refused the same way, and
	// nothing is written on either side: setup describes a site, and a site with
	// no title is not one.
	bad := map[string]any{
		"user":     "admin",
		"password": "correct horse battery",
		"site": map[string]any{
			"title":    "",
			"base_url": "https://example.com",
			"language": "en",
		},
	}
	wantRefused := send(t, fromGo, http.MethodPost, "/api/v1/setup", bad, "")
	gotRefused := tellRust(t, rust, http.MethodPost, "/api/v1/setup", bad, "")
	sameRecorded(t, "a form the settings endpoint would refuse", wantRefused, gotRefused)
	if wantRefused.Code != http.StatusBadRequest {
		t.Fatalf("the go side accepted a site with no title: %d %s", wantRefused.Code, wantRefused.Body)
	}
	for _, root := range []string{goRoot, rustRoot} {
		if _, err := os.Stat(filepath.Join(root, ".kite/secrets/account.json")); !os.IsNotExist(err) {
			t.Fatalf("%s: a refused form created an account", root)
		}
	}

	// The same form, answered. Everything but the instant the session ends is
	// the same bytes; the instant is not, because the two servers were not
	// started at the same moment, and a cookie is signed with a key only the
	// account it was minted from holds.
	good := map[string]any{
		"user":     "ada",
		"password": "correct horse battery",
		"site": map[string]any{
			"title":       "Ada's notes",
			"description": "Notes on engines",
			"base_url":    "https://ada.example",
			"language":    "en",
			"author":      "Ada Lovelace",
		},
	}
	wantClaimed := send(t, fromGo, http.MethodPost, "/api/v1/setup", good, "")
	gotClaimed := tellRust(t, rust, http.MethodPost, "/api/v1/setup", good, "")
	if wantClaimed.Code != http.StatusOK || gotClaimed.Code != http.StatusOK {
		t.Fatalf("claiming the server: go %d %s, rust %d %s",
			wantClaimed.Code, wantClaimed.Body, gotClaimed.Code, gotClaimed.Body)
	}
	if want, got := claimedAnswer(t, wantClaimed), claimedAnswer(t, gotClaimed); want != got {
		t.Fatalf("the answer to the form\n  go:   %s\n  rust: %s", want, got)
	}
	// Signed in on the spot: one cookie, and the same attributes on it.
	if want, got := cookieShape(t, wantClaimed), cookieShape(t, gotClaimed); want != got {
		t.Fatalf("the cookie\n  go:   %s\n  rust: %s", want, got)
	}

	// The site the answers described, byte for byte -- and the answers, not the
	// template both projects started from.
	if want, got := configOf(t, goRoot), configOf(t, rustRoot); want != got {
		t.Fatalf("the described site\n%s", differ(want, got))
	}
	for _, root := range []string{goRoot, rustRoot} {
		if !strings.Contains(configOf(t, root), "Ada's notes") {
			t.Fatalf("%s: the form did not describe the site", root)
		}
	}
	// And the account both sides now guard with: the same file in the same shape,
	// with a password hash and a session secret that no two runs can share.
	wantAccount, gotAccount := accountShape(t, goRoot), accountShape(t, rustRoot)
	if wantAccount != gotAccount {
		t.Fatalf("the account\n  go:   %s\n  rust: %s", wantAccount, gotAccount)
	}

	// The window is shut. A browser that comes back is told to sign in, and a
	// second tab that posts the form late is told the server has been claimed.
	if form := tellRust(t, rust, http.MethodGet, "/api/v1/setup", nil, "").Body.String(); form != "{\"required\":false}\n" {
		t.Fatalf("a claimed server still offers the form: %s", form)
	}
	sameRecorded(t, "a claimed server",
		call(t, fromGo, http.MethodGet, "/api/v1/setup", nil),
		tellRust(t, rust, http.MethodGet, "/api/v1/setup", nil, ""))
	late := send(t, fromGo, http.MethodPost, "/api/v1/setup", good, "")
	gotLate := tellRust(t, rust, http.MethodPost, "/api/v1/setup", good, "")
	sameRecorded(t, "a second tab", late, gotLate)
	if late.Code != http.StatusConflict {
		t.Fatalf("a second tab got %d %s", late.Code, late.Body)
	}

	// The session it handed out works on the side that minted it, which is the
	// only side it can work on: each server signs with its own account's key.
	cookie := sessionOf(t, wantClaimed)
	if who := send(t, fromGo, http.MethodGet, "/api/v1/account", nil, cookie); who.Code != http.StatusOK {
		t.Fatalf("go: the session the form handed out does not sign in: %d %s", who.Code, who.Body)
	}
	cookie = sessionOf(t, gotClaimed)
	if who := tellRust(t, rust, http.MethodGet, "/api/v1/account", nil, cookie); who.Code != http.StatusOK {
		t.Fatalf("rust: the session the form handed out does not sign in: %d %s", who.Code, who.Body)
	}
}

// claimedAnswer is the form's answer with the one instant nothing can share
// taken out.
func claimedAnswer(t *testing.T, rec *httptest.ResponseRecorder) string {
	t.Helper()
	var answer map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &answer); err != nil {
		t.Fatalf("read the answer: %v (%s)", err, rec.Body)
	}
	delete(answer, "expires_at")
	encoded, err := json.Marshal(answer)
	if err != nil {
		t.Fatal(err)
	}
	return string(encoded)
}

// cookieShape is the cookie an answer set, with the attributes every session
// shares and without the token itself.
func cookieShape(t *testing.T, rec *httptest.ResponseRecorder) string {
	t.Helper()
	cookies := rec.Result().Cookies()
	if len(cookies) != 1 {
		t.Fatalf("an answer of %d set %d cookies", rec.Code, len(cookies))
	}
	attributes := make([]string, 0, 2)
	for _, attribute := range strings.Split(cookies[0].String(), "; ")[1:] {
		name, _, _ := strings.Cut(attribute, "=")
		attributes = append(attributes, name)
	}
	return strings.Join(attributes, ",")
}

// accountShape is the stored account with the two values no two runs can share
// left out: the hash is salted and the secret is drawn fresh.
func accountShape(t *testing.T, root string) string {
	t.Helper()
	data := readFile(t, filepath.Join(root, ".kite/secrets/account.json"))
	var stored map[string]any
	if err := json.Unmarshal(data, &stored); err != nil {
		t.Fatalf("read the account: %v (%s)", err, data)
	}
	delete(stored, "password")
	delete(stored, "secret")
	delete(stored, "updated_at")
	encoded, err := json.Marshal(stored)
	if err != nil {
		t.Fatal(err)
	}
	return string(encoded)
}
