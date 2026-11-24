package serve_test

import (
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The seventh API route to move is GET /api/v1/settings: what a project can be
// configured with, and what it is set to.
//
// It is the first read whose answer is mostly the theme's. Three of its four
// blocks are the file's own, but the fourth is a settings form for a theme this
// side has never heard of: `theme.yaml` declares the fields, the values a page
// is drawn with are resolved from what the site stored, and both travel as data.
// A port that hard-coded its own idea of a settings form would pass a test that
// only compared the site's own keys and lose every installed theme.
//
// It is also the first answer that carries the configuration's revision in its
// ETag -- the value a form sends back as If-Match when it saves -- so a form
// drawn from one revision and saved against another is a case the studio has to
// be able to tell apart. The header is compared here for the same reason the
// body is.
func TestTheRustApiDescribesSettingsAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 3)

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/settings", "")

	// Two sides that both answered nothing would compare equal, so the answer is
	// read for what it holds: the site's own keys, the built-in theme's declared
	// settings, the values those defaults resolve to, and every path a save may
	// name.
	body := call(t, fromGo, http.MethodGet, "/api/v1/settings", nil).Body.String()
	for _, want := range []string{
		`"site":{"title":"Parity","description":"Build and serve must agree.",` +
			`"base_url":"https://example.com","language":"en"}`,
		`"content":{"default_category":"Uncategorized"}`,
		"\"build\":{\"page_size\":3,\"feed_limit\":20}",
		`"theme":{"name":"default","schema":[`,
		`{"key":"look","type":"section","label":"Look","fields":[`,
		`{"key":"accent","type":"color","label":"Accent color",`,
		`"default":"#7d5c3c","options":[{"value":"#7d5c3c","label":"Umber"}`,
		// A section is a heading in the form, not a value: the fields of every
		// section are stored on the level the section sits on, which is why the
		// values are flat.
		`"values":{"accent":"#7d5c3c","nav":[],"show_summary":true,` +
			`"show_toc":true,"show_word_count":true}`,
		`"menus":[{"name":"main","label":"Header","description":`,
		`"writable":["site.title","site.description","site.baseURL","site.language",` +
			`"site.author","site.keywords","site.timezone","site.noindex","site.headHTML",` +
			`"site.footerHTML","content.defaultCategory","theme.name","build.pageSize",` +
			`"build.feedLimit","plugins.enabled","theme.settings.*","menus.*"]`,
	} {
		if !strings.Contains(body, want) {
			t.Fatalf("the settings do not hold\n%s\nin: %s", want, body)
		}
	}
}

// A theme of the site's own declares its own form, and a site that has stored
// values for it gets them back read through that form: a value it can read is
// answered as the field's type, a value it cannot read falls back to the
// declared default rather than being passed through, and a key the schema does
// not declare is left as it was written.
func TestTheRustApiResolvesAThemesOwnSettingsAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	path := filepath.Join(root, "kite.yaml")
	existing, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	written := strings.Replace(string(existing), "  pageSize: 3",
		"  pageSize: 3\n  pagination:\n    list: 5", 1)
	written += `theme:
  name: paper
  settings:
    accent: "#a3473b"
    show_summary: "false"
    show_toc: "not a yes or a no"
    extra: 7
    nav: "About | /about/"
`
	if err := os.WriteFile(path, []byte(written), 0o644); err != nil {
		t.Fatal(err)
	}

	dir := filepath.Join(root, "themes", "paper")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	manifest := `name: paper
title: Paper
version: 0.1.0
apiVersion: kite/v1
menus:
  - name: main
    label: Header
    description: The links across the top.
    depth: 2
pagination:
  home: 3
  list: 20
settings:
  - key: look
    type: section
    label: Look
    fields:
      - key: accent
        type: color
        label: Accent
        default: "#7d5c3c"
        options:
          - {value: "#7d5c3c", label: Umber}
          - {value: "#a3473b", label: Vermilion}
      - key: wide
        type: boolean
        label: Wide
        default: true
  - key: home
    type: section
    label: Home page
    preview: home
    fields:
      - key: show_summary
        type: boolean
        label: Show a summary
        default: true
  - key: posts
    type: section
    label: Posts
    fields:
      - key: show_toc
        type: boolean
        label: Show a table of contents
        default: true
  - key: navigation
    type: section
    label: Navigation
    fields:
      - key: nav
        type: repeat
        label: Extra links
        fields:
          - {key: label, type: string, label: Label}
          - {key: url, type: url, label: Address}
`
	if err := os.WriteFile(filepath.Join(dir, "theme.yaml"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/settings", "")

	body := call(t, fromGo, http.MethodGet, "/api/v1/settings", nil).Body.String()
	for _, want := range []string{
		// The theme's own page sizes, with the site's answer over the theme's
		// for the one listing it has an opinion about.
		`"build":{"page_size":3,"feed_limit":20,"pagination":{"home":3,"list":5}}`,
		// A stored colour is read as the colour it is, a stored "false" is read
		// as the boolean it means, a boolean that cannot be read falls back to
		// its default, a number the schema never declared survives, and a list
		// written as one "About | /about/" line reads as the list it describes.
		`"values":{"accent":"#a3473b","extra":7,"nav":[{"label":"About","url":"/about/"}],` +
			`"show_summary":false,"show_toc":true,"wide":true}`,
		`"menus":[{"name":"main","label":"Header",` +
			`"description":"The links across the top.","depth":2}]`,
	} {
		if !strings.Contains(body, want) {
			t.Fatalf("the theme's settings do not hold\n%s\nin: %s", want, body)
		}
	}
}

// A site is edited while it is served: the studio itself writes `kite.yaml`,
// and so does an editor beside it. The answer about the site's settings is drawn
// from that file, so a server that read it once at startup would keep handing
// out a revision it has already replaced -- and the form's next save would be
// checked against an edit nobody can see any more.
func TestTheRustApiReadsKiteYamlAgainWhenItChanges(t *testing.T) {
	root := newProject(t, 2)
	rust := rustImpl(t, root)
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	before := call(t, fromRust, http.MethodGet, "/api/v1/settings", nil)
	if before.Code != http.StatusOK || !strings.Contains(before.Body.String(), `"title":"Parity"`) {
		t.Fatalf("the settings before the edit = %d %s", before.Code, before.Body.String())
	}

	path := filepath.Join(root, "kite.yaml")
	edited, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	changed := strings.Replace(string(edited), "title: Parity", "title: Parity, revised", 1)
	if err := os.WriteFile(path, []byte(changed), 0o644); err != nil {
		t.Fatal(err)
	}

	after := call(t, fromRust, http.MethodGet, "/api/v1/settings", nil)
	if after.Code != http.StatusOK {
		t.Fatalf("the settings after the edit = %d %s", after.Code, after.Body.String())
	}
	if !strings.Contains(after.Body.String(), `"title":"Parity, revised"`) {
		t.Fatalf("the edit did not reach the answer: %s", after.Body.String())
	}
	// The revision is the digest of the bytes as they stand now, quoted the way
	// the Go side quotes an entity tag.
	sum := sha256.Sum256([]byte(changed))
	want := `"sha256:` + hex.EncodeToString(sum[:]) + `"`
	if got := after.Header().Get("ETag"); got != want {
		t.Fatalf("ETag = %s, want %s", got, want)
	}
	if after.Header().Get("ETag") == before.Header().Get("ETag") {
		t.Fatal("the revision did not move with the file")
	}
}

// A site's menus travel as `kite.yaml` holds them, children and all: a link
// carries the parameters the theme gave it, and one that heads a submenu
// arrives with its children rather than flattened into a list.
func TestTheRustApiSendsTheSitesMenusAsTheGoSideDoes(t *testing.T) {
	root := appendToConfig(t, newProject(t, 2), `menus:
  main:
    - name: About
      url: /about/
      params:
        weight: 2
        new_tab: true
    - name: Writing
      url: /posts/
      children:
        - name: Drafts
          url: /posts/?status=draft
`)
	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, "/api/v1/settings", "")

	body := call(t, fromGo, http.MethodGet, "/api/v1/settings", nil).Body.String()
	want := `"menus":{"main":[{"name":"About","url":"/about/",` +
		`"params":{"new_tab":true,"weight":2}},` +
		`{"name":"Writing","url":"/posts/","children":[{"name":"Drafts",` +
		`"url":"/posts/?status=draft"}]}]}`
	if !strings.Contains(body, want) {
		t.Fatalf("the menus do not hold\n%s\nin: %s", want, body)
	}
}
