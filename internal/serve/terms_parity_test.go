package serve_test

import (
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// postFiled writes one post whose front matter files it the way terms says, so
// that a fixture can spell one term several ways and see what the API makes of
// it. Everything else about the post is what `post` writes.
func postFiled(t *testing.T, root string, i int, status, terms string) {
	t.Helper()
	body := fmt.Sprintf(`---
id: 01J8KQ2P3R4S5T6V7W8X9YZ%03d
title: Post %02d
slug: post-%02d
status: %s
published_at: 2026-01-%02dT00:00:00Z
%s---

# Heading %02d
`, i, i, i, status, i+1, terms, i)
	dir := filepath.Join(root, "content", "posts", fmt.Sprintf("post-%02d", i))
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "index.md"), []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
}

// aProjectFiledLikes writes a project whose posts are filed as the caller says.
func aProjectFiledLikes(t *testing.T, filings ...[2]string) string {
	t.Helper()
	root := t.TempDir()
	if err := os.WriteFile(filepath.Join(root, "kite.yaml"), []byte(config), 0o644); err != nil {
		t.Fatal(err)
	}
	for i, filing := range filings {
		postFiled(t, root, i, filing[0], filing[1])
	}
	return root
}

// The sixth API route to move is GET /api/v1/taxonomies/{taxonomy}/terms: the
// words a taxonomy holds, with how many items carry each.
//
// It is the other half of `/contents`: the same filters, the same refusals and
// the same List shape, so an author who filters a listing by a term and a
// sidebar that offers that term have to be reading the same index. A term list
// that counted rows instead of items, or listed `go` and `Go` as two terms,
// would send an author to a page that is half of what the tag means.
func TestTheRustApiListsTheTermsOfATaxonomyAsTheGoSideDoes(t *testing.T) {
	root := aProjectFiledLikes(t,
		[2]string{"published", "tags: [go]\n"},
		[2]string{"published", "tags: [Go, GO]\n"},
		[2]string{"published", "tags: [Go]\n"},
		[2]string{"published", "tags: [Web Dev]\n"},
		[2]string{"published", "tags: [web-dev, \"/\"]\n"},
	)

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/taxonomies/tags/terms", "")

	body := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies/tags/terms", nil).Body.String()
	for _, want := range []string{
		// One term, named the way most items write it, addressed by its slug,
		// counting items rather than spellings, and carrying the other ways it
		// was written.
		`{"term":"Go","count":3,"url":"/tags/go/","variants":["GO","go"]}`,
		`{"term":"Web Dev","count":2,"url":"/tags/web-dev/","variants":["web-dev"]}`,
		`"has_more":false`,
	} {
		if !strings.Contains(body, want) {
			t.Fatalf("the term list does not hold %s: %s", want, body)
		}
	}
	// Most used first: a tag cloud whose order moved with the map underneath it
	// would look like a different site on every reload.
	if strings.Index(body, "Go") > strings.Index(body, "Web Dev") {
		t.Fatalf("the terms are not ordered by use: %s", body)
	}
	// A term written as "/" has an empty slug, so it has no page and is not a
	// term; it is neither listed nor named in the variants of another one.
	if strings.Contains(body, `"term":""`) || strings.Contains(body, `"/",`) {
		t.Fatalf("a term with no address was listed: %s", body)
	}
}

// The list is over the items a filter selects, not over the whole index: the
// same eighteen parameters a listing accepts narrow the words a form offers,
// which is how an author picks a tag from the posts they are looking at.
func TestTheRustApiFiltersTheTermsAsTheGoSideDoes(t *testing.T) {
	root := aProjectFiledLikes(t,
		[2]string{"published", "tags: [Go]\n"},
		[2]string{"draft", "tags: [Go, Draft Notes]\n"},
		[2]string{"draft", "tags: [Draft Notes]\n"},
	)

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, path := range []string{
		"/api/v1/taxonomies/tags/terms",
		"/api/v1/taxonomies/tags/terms?status=draft",
		"/api/v1/taxonomies/tags/terms?status=draft&status=published",
		"/api/v1/taxonomies/tags/terms?term=tags:Go",
		// A cursor is a valid parameter here and is ignored: an aggregate is
		// over the whole set rather than one page of it.
		"/api/v1/taxonomies/tags/terms?cursor=eyJ2IjpbIngiXX0&limit=1",
	} {
		t.Run(path, func(t *testing.T) {
			sameAnswerWith(t, fromGo, fromRust, http.MethodGet, path, "")
		})
	}

	// And the filter is not a no-op: a draft's own tag is in one answer and not
	// in the other, so the comparison above cannot pass by both sides being
	// equally wrong about what a filter does.
	body := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies/tags/terms?status=draft", nil).Body.String()
	if !strings.Contains(body, `{"term":"Draft Notes","count":2`) {
		t.Fatalf("a draft's tag is missing from the drafts: %s", body)
	}
	published := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies/tags/terms?status=published", nil).Body.String()
	if strings.Contains(published, "Draft Notes") {
		t.Fatalf("a draft's tag leaked into published terms: %s", published)
	}
}

// A taxonomy the site does not declare is not an empty list: it is a name that
// means nothing here. And a parameter the endpoint cannot understand is refused
// with the same shape a listing refuses it with.
func TestTheRustApiRefusesTermsItCannotAnswerAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, path := range []string{
		"/api/v1/taxonomies/nonsense/terms",
		"/api/v1/taxonomies/tags/terms?stat=draft",
		"/api/v1/taxonomies/tags/terms?status=drafting",
		"/api/v1/taxonomies/tags/terms?sort=body",
		"/api/v1/taxonomies/tags/terms?term=notataxonomy",
	} {
		t.Run(path, func(t *testing.T) {
			sameAnswerWith(t, fromGo, fromRust, http.MethodGet, path, "")
		})
	}

	// The refusals say what went wrong rather than only being refusals.
	missing := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies/nonsense/terms", nil)
	if missing.Code != http.StatusNotFound || !strings.Contains(missing.Body.String(), "no such taxonomy: nonsense") {
		t.Fatalf("a taxonomy the site does not declare = %d %s", missing.Code, missing.Body)
	}
	misspelled := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies/tags/terms?stat=draft", nil)
	if misspelled.Code != http.StatusBadRequest || !strings.Contains(misspelled.Body.String(), `"field":"stat"`) {
		t.Fatalf("a misspelled parameter = %d %s", misspelled.Code, misspelled.Body)
	}
}

// A term's page is addressed like the site's own pages: under its base path,
// and in the extension style when the site asks for one.
func TestTheRustApiAddressesTermsAsTheGoSideDoes(t *testing.T) {
	for _, site := range []struct{ name, baseURL, style string }{
		{"a site under a path", "https://example.com/blog", "directory"},
		{"a site with extension links", "https://example.com", "extension"},
	} {
		t.Run(site.name, func(t *testing.T) {
			root := aProjectFiledLikes(t, [2]string{"published", "tags: [Web Dev]\n"})
			path := filepath.Join(root, "kite.yaml")
			written := strings.Replace(config, "https://example.com", site.baseURL, 1)
			written += "  urlStyle: " + site.style + "\n"
			if err := os.WriteFile(path, []byte(written), 0o644); err != nil {
				t.Fatal(err)
			}

			rust := rustImpl(t, root)
			fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
			fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

			sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/taxonomies/tags/terms", "")

			body := call(t, fromGo, http.MethodGet, "/api/v1/taxonomies/tags/terms", nil).Body.String()
			want := `"url":"/blog/tags/web-dev/"`
			if site.style == "extension" {
				want = `"url":"/tags/web-dev.html"`
			}
			if !strings.Contains(body, want) {
				t.Fatalf("the term's address is not %s: %s", want, body)
			}
		})
	}
}
