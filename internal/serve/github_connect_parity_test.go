package serve_test

import (
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// A connect is the one write on the API that reaches a network, and the part of
// it worth comparing is the part that never does: what a server says to a
// connect it will not make. Every one of those answers is decided before the
// first request to GitHub, which is exactly why they can be compared at all --
// two servers refusing for different reasons would still look alike.
//
// What a *successful* connect does is compared in the Rust crate's own tests,
// against a fake GitHub and a real bare repository: there is no way to point
// both servers at one from here, because the Go side's address for the API is
// not something a serve process is given.

// connected is a project that publishes with git, which is where a connect
// starts from.
func connectable(t *testing.T, root string) {
	t.Helper()
	committed(t, root)
}

// putConnect asks both servers to link a repository and compares the answer.
func putConnect(t *testing.T, p *pair, body string) string {
	t.Helper()
	return sameBody(t, p, http.MethodPut, "/api/v1/github", body)
}

// sameBody sends one raw body to both servers and compares status, the headers
// a browser acts on, and the bytes.
func sameBody(t *testing.T, p *pair, method, path, body string) string {
	t.Helper()
	fromGo := callWith(t, p.fromGo, method, path, body)
	fromRust := callWith(t, p.fromRust, method, path, body)
	sameRecorded(t, method+" "+path, fromGo, fromRust)
	return fromGo.Body.String()
}

// callWith is call for a body that is the bytes of a test rather than a value
// it marshals: an empty body and a body of spaces are two different refusals,
// and neither is what `null` marshals to.
func callWith(t *testing.T, h http.Handler, method, path, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// TestTheRustApiRefusesAConnectTheSameWay is the whole surface of a connect
// that cannot be made: a repository that is not one, a token that is not there,
// and a body that is not a request. Each is refused by both, in the same bytes.
func TestTheRustApiRefusesAConnectTheSameWay(t *testing.T) {
	p := newPairLike(t, 2, connectable)

	for _, c := range []struct {
		name string
		body string
		want string
	}{
		// The order the questions are asked in is the answer: a repository
		// that could not exist is refused before a token is looked for, and a
		// body of nothing before either.
		{"no body at all", "", `"code":"invalid_request"`},
		{"a body of nothing", "  ", `"malformed body: EOF"`},
		{"a field the API does not have", `{"nope":1}`, `json: unknown field \"nope\"`},
		{"nothing named", `{"token":"t"}`, `"field":"repo"`},
		{"a name that is not a repository", `{"repo":"just-a-name"}`,
			`"code":"github_repo"`},
		{"a repository with a path in it", `{"repo":"octocat/site/extra"}`,
			`"code":"github_repo"`},
		// No token anywhere is the last thing a connect can be refused for
		// without asking GitHub, and it says so rather than waiting on a
		// network nobody offered it.
		{"a token that is not there", `{"repo":"octocat/site"}`,
			`"code":"github_token"`},
	} {
		t.Run(c.name, func(t *testing.T) {
			body := putConnect(t, p, c.body)
			if want := c.want; !strings.Contains(body, want) {
				t.Fatalf("body = %s, want it to carry %s", body, want)
			}
		})
	}
}

// TestTheRustApiWillNotConnectOnAReadOnlyServer is the other refusal: a server
// started to look at a project has no publisher at all, so it has no link to
// make and no door for a token to be written through. Both say the same thing,
// and it is the more specific one: not "read only", but "this project does not
// publish with git here".
func TestTheRustApiWillNotConnectOnAReadOnlyServer(t *testing.T) {
	root := newProject(t, 2)
	connectable(t, root)

	rust := rustImplWriting(t, root, false)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, body := range []string{`{"repo":"octocat/site"}`, ""} {
		want := callWith(t, fromGo, http.MethodPut, "/api/v1/github", body)
		got := callWith(t, fromRust, http.MethodPut, "/api/v1/github", body)
		sameRecorded(t, "PUT /api/v1/github", want, got)
		if want.Code != http.StatusNotImplemented {
			t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusNotImplemented, want.Body)
		}
	}
}

// TestTheRustApiSaysAConnectHasNoPublisherHere is a site configured to publish
// some other way: there is nothing to connect, which is a more specific answer
// than that the server cannot write.
func TestTheRustApiSaysAConnectHasNoPublisherHere(t *testing.T) {
	p := newPairLike(t, 2, func(t *testing.T, root string) {
		t.Helper()
		connectable(t, root)
		config := string(readFile(t, filepath.Join(root, "kite.yaml")))
		writeFile(t, root, "kite.yaml", config+"publish:\n  publisher: none\n")
	})

	body := putConnect(t, p, `{"repo":"octocat/site"}`)
	if !strings.Contains(body, "this project does not publish with git") {
		t.Fatalf("body = %s", body)
	}
}
