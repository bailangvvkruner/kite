package serve_test

import (
	"net/http"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The fourth API route to move to Rust is GET /api/v1/setup, and it is the one
// that decides which studio a browser is shown at all: the form that claims a
// server nobody has claimed, or the sign-in screen.
//
// It is a whole answer of one boolean, which is exactly why it is worth
// comparing: the studio reads `required` and nothing else before it decides,
// so a wrong answer here is every screen, not one field on one screen.
func TestTheRustApiSaysWhetherSetupIsNeededAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	rust := rustImpl(t, root)

	// A studio on this machine with no account is not waiting to be set up: the
	// Go side only opens a first-run flow on an address other machines can
	// reach. Both deployments are compared because both are studio states a
	// reader can be in.
	for _, writable := range []bool{false, true} {
		fromGo := newServer(t, root, serve.Options{Admin: true, Write: writable}).Handler()
		fromRust := newServer(t, root, serve.Options{Admin: true, Write: writable, APIUpstream: rust}).Handler()

		sameAnswer(t, fromGo, fromRust, "/api/v1/setup")
	}

	// And the answer is the one the studio acts on, rather than two empty
	// objects agreeing: nothing to set up here.
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	answer := call(t, fromGo, http.MethodGet, "/api/v1/setup", nil)
	if got := answer.Body.String(); got != "{\"required\":false}\n" {
		t.Fatalf("the go side says %q, so this test compares the wrong state", got)
	}
}
