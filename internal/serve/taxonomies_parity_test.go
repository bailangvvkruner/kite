package serve_test

import (
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The fifth API route to move is GET /api/v1/taxonomies: the names the site
// declares and how many terms each holds. It is the first route that answers
// from the registry and the index at once -- the names are declared in
// kite.yaml, the numbers are rows -- which is why it is the first of the five
// reads the list screen makes.
func TestTheRustApiListsTaxonomiesAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 4)

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/taxonomies", "")

	// Both sides answering nothing would compare equal and prove nothing, so
	// the answer itself is checked: two taxonomies, and the numbers are terms
	// rather than items.
	body := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies", nil).Body.String()
	for _, want := range []string{
		`{"items":[`,
		`{"name":"categories","terms":1,"url":"/categories/"}`,
		`{"name":"tags","terms":2,"url":"/tags/"}`,
		`"has_more":false`,
	} {
		if !strings.Contains(body, want) {
			t.Fatalf("the taxonomy list does not hold %s: %s", want, body)
		}
	}
}

// A taxonomy is a thing the site declares, not a thing its content happens to
// use: one nobody has written yet is still listed, with no terms, because a
// sidebar that appeared only after the first tag was written would be missing
// the place to look for one.
func TestTheRustApiListsADeclaredTaxonomyWithNoTermsAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	declared := `content:
  types:
    - kind: note
      dir: notes
      route: /notes/:slug
      taxonomies: [stack, tags]
`
	path := filepath.Join(root, "kite.yaml")
	existing, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, append(existing, declared...), 0o644); err != nil {
		t.Fatal(err)
	}

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/taxonomies", "")

	body := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies", nil).Body.String()
	// Sorted, and the declared one sits between them: the order is the answer's,
	// not the registry's.
	if !strings.Contains(body, `{"items":[{"name":"categories"`) {
		t.Fatalf("the declared taxonomy did not sort into the list: %s", body)
	}
	if !strings.Contains(body, `{"name":"stack","terms":0,"url":"/stack/"}`) {
		t.Fatalf("a declared taxonomy with no terms is missing: %s", body)
	}
}

// A taxonomy's page is addressed the way its terms' pages are, so the answer
// carries a URL a browser will follow -- under the site's base path, and in the
// extension style when the site asks for one.
func TestTheRustApiAddressesTaxonomiesAsTheGoSideDoes(t *testing.T) {
	for _, site := range []struct{ name, baseURL, style string }{
		{"a site under a path", "https://example.com/blog", "directory"},
		{"a site with extension links", "https://example.com", "extension"},
	} {
		t.Run(site.name, func(t *testing.T) {
			root := newProjectAt(t, 2, site.baseURL)
			path := filepath.Join(root, "kite.yaml")
			existing, err := os.ReadFile(path)
			if err != nil {
				t.Fatal(err)
			}
			more := "  urlStyle: " + site.style + "\n"
			if err := os.WriteFile(path, append(existing, more...), 0o644); err != nil {
				t.Fatal(err)
			}

			rust := rustImpl(t, root)
			fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
			fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

			sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/taxonomies", "")
		})
	}
}
