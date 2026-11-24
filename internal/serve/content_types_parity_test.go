package serve_test

import (
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	kconfig "github.com/kite-plus/kite/internal/config"
	"github.com/kite-plus/kite/internal/serve"
)

// The sixth API route to move is GET /api/v1/content-types: the registry, with
// each kind's field schema, and the layouts the site's theme offers it.
//
// It is the answer the studio is generated from -- the client knows about no
// kinds of its own -- so it is also the largest: a schema, a sortable list, a
// default term, and a theme's offerings all travel in one document. It is the
// last of the five reads the studio's first screen makes.
func TestTheRustApiDescribesContentTypesAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 4)

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/content-types", "")

	// Both sides answering nothing would compare equal and prove nothing, so
	// the whole of the built-in post is spelled out: its schema, the keys it may
	// be sorted by, the category a new one is filed under, and no layouts
	// (the default theme offers its one layout to pages).
	body := call(t, fromGo, http.MethodGet, "/api/v1/content-types", nil).Body.String()
	for _, want := range []string{
		`{"kind":"post","label":"Post","dir":"posts","route":"/posts/:slug","layout":"bundle",` +
			`"taxonomies":["tags","categories"],"sortable":["published_at","updated_at","title"],` +
			`"fields":[{"key":"description","type":"text","label":"Description"},` +
			`{"key":"cover","type":"image","label":"Cover image"},` +
			`{"key":"pinned","type":"boolean","label":"Pinned","default":false}],` +
			`"new_terms":{"categories":["Uncategorized"]}}`,
		// A page holds no taxonomies, so it carries no default terms, and the
		// default theme's layout is offered to it by name.
		`{"kind":"page","label":"Page","dir":"pages","route":"/:slug","layout":"single",` +
			`"sortable":["updated_at","title"],` +
			`"fields":[{"key":"description","type":"text","label":"Description"},` +
			`{"key":"menu_weight","type":"number","label":"Menu weight"}],` +
			`"layouts":[{"name":"links","label":"Links",` +
			`"description":"Draws the page's lists of links as cards, for a friends page or a blogroll.",` +
			`"types":["page"]}]}`,
		`"has_more":false`,
	} {
		if !strings.Contains(body, want) {
			t.Fatalf("the content types do not hold\n%s\nin: %s", want, body)
		}
	}
}

// A kind a site declares arrives with the form that writes it: a schema is an
// ordered list, and the order is what the studio draws, so a nested group or a
// section has to survive the trip as written rather than collapse into a map.
func TestTheRustApiDescribesADeclaredKindsSchemaAsTheGoSideDoes(t *testing.T) {
	root := appendToConfig(t, newProject(t, 2), `content:
  types:
    - kind: project
      label: Projects
      dir: projects
      route: /work/:slug
      taxonomies: [stack, categories]
      fields:
        - key: summary
          type: text
          label: Summary
          help: One line, in the listing.
          placeholder: What is it?
          required: true
        - key: stars
          type: number
          min: 1
          max: 5
        - key: level
          type: select
          options:
            - {value: low, label: Low}
            - {value: high, label: High}
        - key: meta
          type: group
          fields:
            - key: note
              type: string
              showIf:
                level: low
        - key: look
          type: section
          label: Look
          preview: post
          fields:
            - key: accent
              type: color
              default: "#7d5c3c"
`)

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/content-types", "")

	body := call(t, fromGo, http.MethodGet, "/api/v1/content-types", nil).Body.String()
	for _, want := range []string{
		`{"kind":"project","label":"Projects","dir":"projects","route":"/work/:slug","layout":"bundle",` +
			`"taxonomies":["stack","categories"],"sortable":["published_at","updated_at","title"],` +
			`"fields":[` +
			`{"key":"summary","type":"text","label":"Summary","help":"One line, in the listing.",` +
			`"required":true,"placeholder":"What is it?"},` +
			`{"key":"stars","type":"number","min":1,"max":5},` +
			`{"key":"level","type":"select","options":[{"value":"low","label":"Low"},` +
			`{"value":"high","label":"High"}]},` +
			`{"key":"meta","type":"group","fields":[{"key":"note","type":"string",` +
			`"showIf":{"level":"low"}}]},` +
			`{"key":"look","type":"section","label":"Look","fields":` +
			`[{"key":"accent","type":"color","default":"#7d5c3c"}],"preview":"post"}],` +
			// A declared kind that holds categories is filed under one too.
			`"new_terms":{"categories":["Uncategorized"]}}`,
		// Declaration order, not name order: projects, then books, after the two
		// built-in kinds.
		`{"kind":"page"`,
	} {
		if !strings.Contains(body, want) {
			t.Fatalf("the declared kind does not hold\n%s\nin: %s", want, body)
		}
	}
}

// The layouts are the theme's, not the registry's: a site that names a theme of
// its own gets that theme's list, and a layout that names no kinds is offered to
// every one of them. A layout with no label is offered under its name.
func TestTheRustApiOffersTheThemesLayoutsAsTheGoSideDoes(t *testing.T) {
	root := appendToConfig(t, newProject(t, 2), "theme:\n  name: paper\n")
	dir := filepath.Join(root, "themes", "paper")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	manifest := `name: paper
title: Paper
version: 0.1.0
apiVersion: kite/v1
layouts:
  - name: wide
  - name: links
    label: Links
    description: A page of links.
    types: [page]
`
	if err := os.WriteFile(filepath.Join(dir, "theme.yaml"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}
	// A theme offers a layout by name, and the Go side insists the template is
	// there: a layout that quietly fell back to another would be a broken
	// promise in a menu.
	if err := os.MkdirAll(filepath.Join(dir, "layouts"), 0o755); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"wide", "links"} {
		file := filepath.Join(dir, "layouts", name+".html")
		if err := os.WriteFile(file, []byte("{{.Title}}\n"), 0o644); err != nil {
			t.Fatal(err)
		}
	}

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/content-types", "")

	body := call(t, fromGo, http.MethodGet, "/api/v1/content-types", nil).Body.String()
	for _, want := range []string{
		// The post is offered the layout that names no kinds, under its name.
		`{"kind":"post"`,
		`"layouts":[{"name":"wide","label":"wide"}]}`,
		// The page is offered both, in the theme's order.
		`"layouts":[{"name":"wide","label":"wide"},{"name":"links","label":"Links",` +
			`"description":"A page of links.","types":["page"]}]}`,
	} {
		if !strings.Contains(body, want) {
			t.Fatalf("the theme's layouts do not hold\n%s\nin: %s", want, body)
		}
	}
}

// The category a new item is filed under is the site's, and its language is the
// site's too: a site that writes in Chinese files a new post under the word its
// author would use, not the English one.
func TestTheRustApiFilesNewItemsUnderTheSitesOwnWord(t *testing.T) {
	root := newProject(t, 2)
	path := filepath.Join(root, "kite.yaml")
	existing, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	chinese := strings.Replace(string(existing), "language: en", "language: zh-CN", 1)
	if err := os.WriteFile(path, []byte(chinese), 0o644); err != nil {
		t.Fatal(err)
	}

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/content-types", "")

	word := kconfig.Uncategorized("zh-CN")
	if word == "Uncategorized" {
		t.Fatal("the fixture is meant to be a site that is not written in English")
	}
	body := call(t, fromGo, http.MethodGet, "/api/v1/content-types", nil).Body.String()
	if !strings.Contains(body, `"new_terms":{"categories":["`+word+`"]}`) {
		t.Fatalf("a new post is not filed under %q: %s", word, body)
	}
}

// appendToConfig writes more of kite.yaml, which the fixture leaves without the
// sections these tests add.
func appendToConfig(t *testing.T, root, more string) string {
	t.Helper()
	path := filepath.Join(root, "kite.yaml")
	existing, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, append(existing, more...), 0o644); err != nil {
		t.Fatal(err)
	}
	return root
}
