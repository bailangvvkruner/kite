package serve_test

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The first write to move is PUT /api/v1/settings.
//
// A write is a different thing to compare than a read. A read can be asked of
// one project twice; a write changes the file it is answered from, so the two
// implementations cannot be asked about one project one after the other -- the
// second would be answering about the first one's save. Every case therefore
// runs on two projects that started as the same bytes, and what is compared is
// both the answer and the file each save left behind: an implementation that
// answered the same document out of a differently written file would pass a
// comparison of the answer alone, and then disagree with the other one at the
// next edit.
//
// The values a save may carry are checked before anything is written, against
// the same rules the loader applies, so that a refused value never reaches the
// disk and leaves the project unable to open. That is the half of this endpoint
// with the most cases, and the half a browser never sees: the admin's form
// offers choices rather than a text box.

// pair is one project in two copies, one per implementation, each with a
// handler in front of it.
type pair struct {
	goRoot, rustRoot string
	fromGo, fromRust http.Handler
}

// newPair starts both implementations over the same project, twice.
func newPair(t *testing.T, posts int) *pair {
	t.Helper()
	p := &pair{goRoot: newProject(t, posts), rustRoot: newProject(t, posts)}
	if got, want := revisionOfFile(t, p.rustRoot), revisionOfFile(t, p.goRoot); got != want {
		t.Fatalf("the two projects did not start the same: %s, %s", want, got)
	}
	p.fromGo = newServer(t, p.goRoot, serve.Options{Admin: true, Write: true}).Handler()
	rust := rustImplWriting(t, p.rustRoot, true)
	p.fromRust = newServer(t, p.rustRoot, serve.Options{
		Admin: true, Write: true, APIUpstream: rust,
	}).Handler()
	return p
}

// revisionOfFile is the revision a save is drawn from: the digest of the file as
// it stands.
func revisionOfFile(t *testing.T, root string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(data)
	return "sha256:" + hex.EncodeToString(sum[:])
}

// configOf reads the file a save writes.
func configOf(t *testing.T, root string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

// save sends a settings save the way the studio does: the body is the values,
// and the revision the form was drawn from travels as If-Match. The header goes
// on unless the case is about its absence.
func save(t *testing.T, h http.Handler, ifMatch string, values any, header bool) *httptest.ResponseRecorder {
	t.Helper()
	data, err := json.Marshal(values)
	if err != nil {
		t.Fatal(err)
	}
	req := httptest.NewRequest(http.MethodPut, "/api/v1/settings", bytes.NewReader(data))
	req.Header.Set("Content-Type", "application/json")
	if header {
		req.Header.Set("If-Match", ifMatch)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// sameSave runs one save on both sides, compares what came back and what it left
// on disk, and hands back what the Go side answered.
func sameSave(t *testing.T, p *pair, ifMatch string, values any) *httptest.ResponseRecorder {
	t.Helper()
	return sameSaveExpecting(t, p, ifMatch, values, "")
}

// sameSaveExpecting is sameSave, with a sentence the refusal has to hold.
func sameSaveExpecting(t *testing.T, p *pair, ifMatch string, values any, wantProblem string) *httptest.ResponseRecorder {
	t.Helper()
	want := save(t, p.fromGo, ifMatch, values, true)
	got := save(t, p.fromRust, ifMatch, values, true)

	if want.Code != got.Code {
		t.Fatalf("%v: status: go %d, rust %d\n  go:   %s\n  rust: %s",
			values, want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control", "ETag"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%v: %s: go %q, rust %q", values, header, a, b)
		}
	}
	if a, b := want.Body.String(), got.Body.String(); a != b {
		t.Fatalf("%v: body differs\n  go:   %s\n  rust: %s", values, a, b)
	}
	if wantProblem != "" && !strings.Contains(want.Body.String(), wantProblem) {
		t.Fatalf("%v: the refusal does not say %q: %s", values, wantProblem, want.Body)
	}
	// The files are the contract: an answer both sides agreed on, drawn from
	// files they wrote differently, is a difference waiting for the next edit.
	fromGo, fromRust := configOf(t, p.goRoot), configOf(t, p.rustRoot)
	if fromGo != fromRust {
		t.Fatalf("%v: the files differ\n  go:\n%s\n  rust:\n%s", values, fromGo, fromRust)
	}
	return want
}

// revisionOf is the revision both projects stand at, which they share as long as
// every save is made to both.
func revisionOf(t *testing.T, p *pair) string {
	t.Helper()
	if got, want := revisionOfFile(t, p.rustRoot), revisionOfFile(t, p.goRoot); got != want {
		t.Fatalf("the projects drifted apart: %s, %s", want, got)
	}
	return revisionOfFile(t, p.goRoot)
}

// TestTheRustApiSavesSettingsAsTheGoSideDoes is the plain case: a form changes
// three values and asks for the settings back.
func TestTheRustApiSavesSettingsAsTheGoSideDoes(t *testing.T) {
	p := newPair(t, 3)

	sameSave(t, p, revisionOf(t, p), map[string]any{
		"site.title":     "Parity, saved",
		"site.noindex":   true,
		"build.pageSize": 5,
	})

	saved := configOf(t, p.rustRoot)
	for _, want := range []string{"Parity, saved", "noindex: true", "pageSize: 5"} {
		if !strings.Contains(saved, want) {
			t.Fatalf("the file does not hold %q:\n%s", want, saved)
		}
	}
	// A value the save did not touch is still there, and still where the file
	// had it.
	if !strings.Contains(saved, "description: Build and serve must agree.") {
		t.Fatalf("the save lost a value it did not touch:\n%s", saved)
	}

	// The answer to a save is the settings as the file now stands, and the
	// revision the next save has to name.
	sameAnswerWith(t, p.fromGo, p.fromRust, http.MethodGet, "/api/v1/settings", "")
	after := call(t, p.fromGo, http.MethodGet, "/api/v1/settings", nil)
	if after.Code != http.StatusOK {
		t.Fatalf("the settings after the save = %d %s", after.Code, after.Body.String())
	}
	for _, want := range []string{
		`"title":"Parity, saved"`,
		`"noindex":true`,
		`"page_size":5`,
	} {
		if !strings.Contains(after.Body.String(), want) {
			t.Fatalf("the settings do not hold %s: %s", want, after.Body.String())
		}
	}
	if got, want := after.Header().Get("ETag"), `"`+revisionOfFile(t, p.goRoot)+`"`; got != want {
		t.Fatalf("ETag = %s, want %s", got, want)
	}
}

// TestTheRustApiRefusesASaveItWasNotDrawnFrom covers the header that keeps one
// edit from overwriting another.
func TestTheRustApiRefusesASaveItWasNotDrawnFrom(t *testing.T) {
	p := newPair(t, 2)

	t.Run("no header", func(t *testing.T) {
		before := configOf(t, p.rustRoot)
		want := save(t, p.fromGo, "", map[string]any{"site.title": "Parity"}, false)
		got := save(t, p.fromRust, "", map[string]any{"site.title": "Parity"}, false)
		if want.Code != got.Code || want.Body.String() != got.Body.String() {
			t.Fatalf("go %d %s, rust %d %s", want.Code, want.Body, got.Code, got.Body)
		}
		if want.Code != http.StatusPreconditionRequired {
			t.Fatalf("status = %d, want %d", want.Code, http.StatusPreconditionRequired)
		}
		if !strings.Contains(want.Body.String(), `"field":"If-Match"`) {
			t.Fatalf("the refusal does not name the header: %s", want.Body)
		}
		if after := configOf(t, p.rustRoot); after != before {
			t.Fatalf("a save with no revision wrote anyway:\n%s", after)
		}
	})

	t.Run("an empty header", func(t *testing.T) {
		sameSaveExpecting(t, p, "", map[string]any{"site.title": "Parity"}, "send the revision")
	})

	t.Run("a star", func(t *testing.T) {
		sameSaveExpecting(t, p, "*", map[string]any{"site.title": "Parity"}, "send a revision")
	})

	t.Run("a revision that has been replaced", func(t *testing.T) {
		stale := revisionOf(t, p)
		sameSave(t, p, stale, map[string]any{"site.title": "Parity, edited elsewhere"})

		before := configOf(t, p.rustRoot)
		want := save(t, p.fromGo, stale, map[string]any{"site.title": "Parity, again"}, true)
		got := save(t, p.fromRust, stale, map[string]any{"site.title": "Parity, again"}, true)
		if want.Code != got.Code || want.Body.String() != got.Body.String() {
			t.Fatalf("go %d %s, rust %d %s", want.Code, want.Body, got.Code, got.Body)
		}
		if want.Code != http.StatusConflict {
			t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusConflict, want.Body)
		}
		// The revision on disk now, so a client can draw the form again
		// without a second request to find out what it missed.
		quoted := `"` + revisionOfFile(t, p.goRoot) + `"`
		if got, want := want.Header().Get("ETag"), quoted; got != want {
			t.Fatalf("go ETag = %s, want %s", got, want)
		}
		if got, want := got.Header().Get("ETag"), quoted; got != want {
			t.Fatalf("rust ETag = %s, want %s", got, want)
		}
		if after := configOf(t, p.rustRoot); after != before {
			t.Fatalf("a save that lost the race wrote anyway:\n%s", after)
		}
	})
}

// TestTheRustApiRefusesASettingItCannotStore is every rule a form's values are
// held to, each compared in the sentence a client is shown.
func TestTheRustApiRefusesASettingItCannotStore(t *testing.T) {
	p := newPair(t, 2)
	before := configOf(t, p.rustRoot)
	revision := revisionOf(t, p)

	tooMany := make([]any, 51)
	for i := range tooMany {
		tooMany[i] = "tag"
	}

	for _, c := range []struct {
		why    string
		values map[string]any
	}{
		{"a path the API does not carry", map[string]any{"site.colour": "red"}},
		{"no address", map[string]any{"site.baseURL": ""}},
		{"an address within the site", map[string]any{"site.baseURL": "/blog/"}},
		{"an address with no host", map[string]any{"site.baseURL": "https://"}},
		{"no name", map[string]any{"site.title": "   "}},
		{"a language that is not a tag", map[string]any{"site.language": "english!"}},
		{"the zone of the machine", map[string]any{"site.timezone": "Local"}},
		{"a zone that is not one", map[string]any{"site.timezone": "Shanghai/"}},
		{"keywords that are not a list", map[string]any{"site.keywords": "kite, static"}},
		{"a keyword that is not a word", map[string]any{"site.keywords": []any{1}}},
		{"too many keywords", map[string]any{"site.keywords": tooMany}},
		{"a keyword the length of a line", map[string]any{"site.keywords": []any{
			strings.Repeat("y", 51),
		}}},
		{"a yes that is not true", map[string]any{"site.noindex": "yes"}},
		{"head html past the limit", map[string]any{"site.headHTML": strings.Repeat("x", 64<<10+1)}},
		{"a category in two lines", map[string]any{"content.defaultCategory": "a\nb"}},
		{"a category of slashes", map[string]any{"content.defaultCategory": "///"}},
		{"a page of nothing", map[string]any{"build.pageSize": 0}},
		{"a page of two hundred", map[string]any{"build.pageSize": 200}},
		{"half an item", map[string]any{"build.pageSize": 2.5}},
		{"a feed of a million", map[string]any{"build.feedLimit": 1e6}},
		{"a theme that is not installed", map[string]any{"theme.name": "nope"}},
		{"a theme setting it does not declare", map[string]any{"theme.settings.nope": 1}},
		{"a plugin setting with no plugin", map[string]any{"plugins.settings.nope.x": 1}},
		{"a plugin setting with no key", map[string]any{"plugins.settings.nope": 1}},
		{"one plugin twice", map[string]any{"plugins.enabled": []any{"a", "a"}}},
		{"a plugin that is not installed", map[string]any{"plugins.enabled": []any{"a"}}},
		{"a menu named in capitals", map[string]any{"menus.Main": []any{
			map[string]any{"name": "About", "url": "/about/"},
		}}},
		{"a menu that is not a list", map[string]any{"menus.main": "About"}},
		{"a link of an unknown field", map[string]any{"menus.main": []any{
			map[string]any{"name": "About", "href": "/about/"},
		}}},
		{"a link with no name", map[string]any{"menus.main": []any{
			map[string]any{"url": "/about/"},
		}}},
		{"a link with nothing to link to", map[string]any{"menus.main": []any{
			map[string]any{"name": "About"},
		}}},
		{"a menu four deep", map[string]any{"menus.main": []any{
			map[string]any{"name": "One", "children": []any{
				map[string]any{"name": "Two", "children": []any{
					map[string]any{"name": "Three", "children": []any{
						map[string]any{"name": "Four", "url": "/four/"},
					}},
				}},
			}},
		}}},
		{"a menu of too many links", map[string]any{"menus.main": manyLinks(201)}},
	} {
		t.Run(c.why, func(t *testing.T) {
			answer := sameSave(t, p, revision, c.values)
			if answer.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusBadRequest, answer.Body)
			}
			if !strings.Contains(answer.Body.String(), `"code":"invalid_request"`) {
				t.Fatalf("the refusal is not an invalid request: %s", answer.Body)
			}
		})
	}

	// Every one of them was refused before the file was touched.
	if after := configOf(t, p.rustRoot); after != before {
		t.Fatalf("a refused value reached the file:\n%s", after)
	}
}

// TestTheRustApiAnswersASaveWithNothingInIt is the body a form sends when it has
// nothing to change. It is answered before the file is even opened -- a save that
// will not write is not a save that can lose an edit -- so a stale revision is
// answered with the settings, not with a conflict. The Go side put that early
// return above its revision check, and a client that asked twice would notice the
// difference.
func TestTheRustApiAnswersASaveWithNothingInIt(t *testing.T) {
	p := newPair(t, 2)
	before := configOf(t, p.goRoot)

	sameSave(t, p, revisionOf(t, p), map[string]any{})
	if after := configOf(t, p.rustRoot); after != before {
		t.Fatalf("a save with nothing in it rewrote the file:\n%s", after)
	}

	stale := revisionOf(t, p)
	sameSave(t, p, stale, map[string]any{"site.title": "Parity, saved"})
	answer := sameSave(t, p, stale, map[string]any{})
	if answer.Code != http.StatusOK {
		t.Fatalf("an empty save = %d, want %d: %s", answer.Code, http.StatusOK, answer.Body)
	}
}

// manyLinks is a menu of count links, each with a name and an address.
func manyLinks(count int) []any {
	out := make([]any, count)
	for i := range out {
		out[i] = map[string]any{"name": "Link", "url": "/link/"}
	}
	return out
}

// TestTheRustApiWritesMenusAsKiteYamlHoldsThem is the case the file's layout
// depends on most: a menu is a list of mappings, and a link keeps its fields in
// the order the loader reads them.
func TestTheRustApiWritesMenusAsKiteYamlHoldsThem(t *testing.T) {
	p := newPair(t, 2)

	sameSave(t, p, revisionOf(t, p), map[string]any{
		"menus.main": []any{
			map[string]any{"name": "About", "url": "/about/", "params": map[string]any{
				"weight": 2, "new_tab": true,
			}},
			map[string]any{"name": "Writing", "url": "/posts/", "children": []any{
				map[string]any{"name": "Drafts", "url": "/posts/?status=draft"},
			}},
		},
	})

	written := configOf(t, p.rustRoot)
	for _, want := range []string{"menus:", "main:", "name: About", "url: /about/"} {
		if !strings.Contains(written, want) {
			t.Fatalf("the file does not hold %q:\n%s", want, written)
		}
	}
	// What was written is what the loader reads back: the same menus, children
	// and parameters, in the answer both sides give.
	sameAnswerWith(t, p.fromGo, p.fromRust, http.MethodGet, "/api/v1/settings", "")
	body := call(t, p.fromGo, http.MethodGet, "/api/v1/settings", nil).Body.String()
	want := `"menus":{"main":[{"name":"About","url":"/about/",` +
		`"params":{"new_tab":true,"weight":2}},` +
		`{"name":"Writing","url":"/posts/","children":[{"name":"Drafts",` +
		`"url":"/posts/?status=draft"}]}]}`
	if !strings.Contains(body, want) {
		t.Fatalf("the menus do not hold\n%s\nin: %s", want, body)
	}

	// A second menu and a theme setting the file did not have: a section a save
	// creates is written into the file it was missing from.
	sameSave(t, p, revisionOf(t, p), map[string]any{
		"menus.footer": []any{
			map[string]any{"name": "Top", "url": "#top"},
		},
		"theme.settings.accent": "#a3473b",
	})
	// And a null takes one away again, which is the delete.
	sameSave(t, p, revisionOf(t, p), map[string]any{"menus.footer": nil})
	if gone := configOf(t, p.rustRoot); strings.Contains(gone, "footer") {
		t.Fatalf("the deleted menu is still in the file:\n%s", gone)
	}
}

// TestTheRustApiLeavesTheFileAloneWhenASaveChangesNothing is the other half of
// the revision: pressing save twice is not an edit, and a page that saves what is
// already there must not make the file look newer than it is.
func TestTheRustApiLeavesTheFileAloneWhenASaveChangesNothing(t *testing.T) {
	p := newPair(t, 2)
	before := configOf(t, p.goRoot)
	// Quoted, the way a form hands back the ETag it was given.
	quoted := `"` + revisionOf(t, p) + `"`

	want := save(t, p.fromGo, quoted, map[string]any{"site.title": "Parity"}, true)
	got := save(t, p.fromRust, quoted, map[string]any{"site.title": "Parity"}, true)
	if want.Code != got.Code || want.Body.String() != got.Body.String() {
		t.Fatalf("go %d %s, rust %d %s", want.Code, want.Body, got.Code, got.Body)
	}
	if want.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusOK, want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if after := configOf(t, root); after != before {
			t.Fatalf("a save that changed nothing rewrote the file:\n%s", after)
		}
	}
	if after, want := got.Header().Get("ETag"), want.Header().Get("ETag"); after != want {
		t.Fatalf("the revision moved without an edit: %s, %s", after, want)
	}
}

// TestTheRustApiStoresASettingItWasGiven covers the shapes a form sends that are
// not plain text: a list of words, a number, a boolean, and a text that has to be
// quoted on the way into the file so that it reads back as itself.
func TestTheRustApiStoresASettingItWasGiven(t *testing.T) {
	p := newPair(t, 2)

	sameSave(t, p, revisionOf(t, p), map[string]any{
		"site.keywords":    []any{"kite", "static site"},
		"site.description": "true: a description, written as text",
		"build.feedLimit":  50,
		"site.noindex":     false,
		"site.timezone":    "Asia/Shanghai",
	})
	written := configOf(t, p.rustRoot)
	for _, want := range []string{"kite", "Asia/Shanghai", "feedLimit: 50"} {
		if !strings.Contains(written, want) {
			t.Fatalf("the file does not hold %q:\n%s", want, written)
		}
	}
	// The description begins with a word a YAML reader would take for a
	// boolean, so it has to be quoted: read back, it is still the text that was
	// saved rather than the flag it looks like.
	body := call(t, p.fromGo, http.MethodGet, "/api/v1/settings", nil).Body.String()
	if !strings.Contains(body, `"description":"true: a description, written as text"`) {
		t.Fatalf("the description did not read back as itself: %s", body)
	}
	if !strings.Contains(body, `"keywords":["kite","static site"]`) {
		t.Fatalf("the keywords did not read back as words: %s", body)
	}
}
