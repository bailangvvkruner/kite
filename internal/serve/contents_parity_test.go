package serve_test

import (
	"fmt"
	"net/http"
	"testing"

	"github.com/kite-plus/kite/internal/content"
	"github.com/kite-plus/kite/internal/serve"
)

// The first API route to move to Rust was GET /api/v1/contents/{id}, and the
// reason it went first is that the studio asks it before it does anything else.
// What has to be true for the move to be worth anything is that a browser
// cannot tell which implementation answered: same status, same headers, same
// bytes.
//
// The comparison is run over a real project with real content, because the
// interesting parts of the answer -- the URL a route resolves to, the revision
// the index recorded, a taxonomy's file order, the shape of a time -- are
// exactly the parts a fixture would flatten.

// A path segment arrives escaped and is decoded before anything is looked up,
// so the same id spelled with an escape is the same id. It is its own test
// because it is the part of the contract a client never sees while it is right:
// every id in the index happens to be plain, so no comparison over real content
// would ever ask the question.
func TestTheRustApiReadsAnEscapedIdAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	s := openSite(t, root)
	page, err := s.Reader.Query(t.Context(), content.Query{Limit: 1})
	if err != nil || len(page.Items) == 0 {
		t.Fatalf("read the index: %v", err)
	}

	// A real id with its first character escaped: it still names that item, so
	// a decoder that is missing shows up as a 404 rather than as a difference
	// in a sentence.
	id := string(page.Items[0].ID)
	escaped := fmt.Sprintf("%%%02X%s", id[0], id[1:])
	if got := call(t, fromGo, http.MethodGet, "/api/v1/contents/"+escaped, nil); got.Code != http.StatusOK {
		t.Fatalf("an escaped id is not found by the go side either: %d %s", got.Code, got.Body)
	}
	sameAnswer(t, fromGo, fromRust, "/api/v1/contents/"+escaped)

	// And ids nobody has, spelled in the ways a URL can spell one: an escaped
	// space, an ampersand and angle brackets the JSON writer escapes on the
	// way out, and a slash that is part of the id rather than a path.
	for _, miss := range []string{"a%20b", "a%26b", "a%3Cb%3E", "a%2Fb"} {
		sameAnswer(t, fromGo, fromRust, "/api/v1/contents/"+miss)
	}
}

func TestTheRustApiAnswersAnItemAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 3)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	// Ids come out of the index the Go side built, so the comparison covers
	// what the indexer actually wrote rather than what the test assumed.
	s := openSite(t, root)
	page, err := s.Reader.Query(t.Context(), content.Query{})
	if err != nil {
		t.Fatalf("read the index: %v", err)
	}
	if len(page.Items) == 0 {
		t.Fatal("the project indexed nothing, so this test would compare two 404s")
	}

	ids := make([]string, 0, len(page.Items)+1)
	for _, item := range page.Items {
		ids = append(ids, string(item.ID))
	}
	// And an id nobody has, because "no such item" is a page the studio shows
	// too, and its sentence names the id it looked for.
	ids = append(ids, "01M86MVE045AYSKVGWNQ0TTW8X")

	for _, id := range ids {
		t.Run(id, func(t *testing.T) {
			path := "/api/v1/contents/" + id
			want := call(t, fromGo, http.MethodGet, path, nil)
			got := call(t, fromRust, http.MethodGet, path, nil)

			if want.Code != got.Code {
				t.Fatalf("status: go %d, rust %d", want.Code, got.Code)
			}
			for _, header := range []string{"Content-Type", "Cache-Control", "ETag"} {
				if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
					t.Fatalf("%s: go %q, rust %q", header, a, b)
				}
			}
			if a, b := want.Body.String(), got.Body.String(); a != b {
				t.Fatalf("body differs\n  go:   %s\n  rust: %s", a, b)
			}
			if a, b := want.Header().Get("Content-Length"), got.Header().Get("Content-Length"); a != b {
				t.Fatalf("Content-Length: go %q, rust %q", a, b)
			}
			// A 200 that is the same because both are empty would pass
			// everything above and prove nothing.
			if want.Code == http.StatusOK && want.Body.Len() < 2 {
				t.Fatalf("go answered %d with an empty body", want.Code)
			}
		})
	}
}
