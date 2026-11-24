package serve_test

import (
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The third API route to move to Rust is GET /api/v1/site, and it is the one
// that decides whether any screen can be drawn at all: the studio asks it
// first, on every page, for the title to put in the tab, the kinds to put in
// the sidebar, and whether it may offer an editor.
//
// Two halves of the answer are worth separating. The first is the project as
// configured -- title, store, theme, the counts per kind -- and comparing it
// proves the config reader and the read model agree. The second is the release
// bookkeeping: which Kite this is, which one the project pins, whether the
// wrapper is there, and how the deploy workflow gets its Kite. That half is
// answered from files that appear and change while the server runs, so it is
// compared by putting each of them in front of a running server rather than by
// starting a project per case: a fact read once at startup would pass this test
// on the first case and fail the rest.
func TestTheRustApiDescribesTheSiteAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 3)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	// What the answer is about, not just that both sides agree: two empty
	// objects would compare equal and prove nothing.
	sameAnswer(t, fromGo, fromRust, "/api/v1/site")
	answer := call(t, fromGo, http.MethodGet, "/api/v1/site", nil)
	var site struct {
		Title    string         `json:"title"`
		Store    string         `json:"store"`
		Runtime  string         `json:"runtime"`
		Writable bool           `json:"writable"`
		Counts   map[string]int `json:"counts"`
	}
	if err := json.Unmarshal(answer.Body.Bytes(), &site); err != nil {
		t.Fatalf("read the site: %v", err)
	}
	if site.Title == "" || site.Store == "" || site.Runtime == "" {
		t.Fatalf("the fixture answered nothing worth comparing: %s", answer.Body)
	}
	if site.Counts["post"] != 3 || site.Counts["page"] != 1 {
		t.Fatalf("the counts do not describe the project: %v", site.Counts)
	}
	if site.Writable {
		t.Fatal("a server started without --write says it takes writes")
	}

	// The same answer, asked of a project that pins a release and carries the
	// wrapper, then of one whose deploy workflow installs its own Kite.
	writeFile(t, root, "kite.lock",
		"lockfileVersion: 1\nkite:\n  version: 0.1.12\n  checksums: sha256:abc\n")
	sameAnswer(t, fromGo, fromRust, "/api/v1/site")

	// A pin made before the release's checksums could be fetched: the version
	// is recorded, the digest is not.
	writeFile(t, root, "kite.lock", "lockfileVersion: 1\nkite:\n  version: 0.1.11\n")
	sameAnswer(t, fromGo, fromRust, "/api/v1/site")

	// A lock file of a format this Kite does not read pins nothing, rather than
	// being guessed at.
	writeFile(t, root, "kite.lock", "lockfileVersion: 99\nkite:\n  version: 9.9.9\n")
	sameAnswer(t, fromGo, fromRust, "/api/v1/site")

	writeFile(t, root, "kitew", "#!/bin/sh\n")
	writeFile(t, root, "kitew.ps1", "#\n")
	sameAnswer(t, fromGo, fromRust, "/api/v1/site")

	writeFile(t, root, ".github/workflows/deploy.yml", "run: curl -LsSf https://kite.dev/install | sh\n")
	sameAnswer(t, fromGo, fromRust, "/api/v1/site")

	writeFile(t, root, ".github/workflows/deploy.yml", "run: ./kitew build\n")
	sameAnswer(t, fromGo, fromRust, "/api/v1/site")
}

// A writable deployment stays writable when a route moves: the studio draws its
// editor from this flag, so a child that answered from its own default would
// take the editor away from an author who is allowed to use it.
func TestTheRustApiSaysTheSiteIsWritableWhenItIs(t *testing.T) {
	root := newProject(t, 1)
	rust := rustImplWriting(t, root, true)

	fromGo := newServer(t, root, serve.Options{Admin: true, Write: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, Write: true, APIUpstream: rust}).Handler()

	sameAnswer(t, fromGo, fromRust, "/api/v1/site")

	answer := call(t, fromRust, http.MethodGet, "/api/v1/site", nil)
	var site struct {
		Writable bool `json:"writable"`
	}
	if err := json.Unmarshal(answer.Body.Bytes(), &site); err != nil {
		t.Fatalf("read the site: %v", err)
	}
	if !site.Writable {
		t.Fatalf("a server started with --write says it does not take writes: %s", answer.Body)
	}
}

func writeFile(t *testing.T, root, name, content string) {
	t.Helper()
	path := filepath.Join(root, filepath.FromSlash(name))
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}
