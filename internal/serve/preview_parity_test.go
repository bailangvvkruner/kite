package serve_test

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"regexp"
	"strconv"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// A preview is the studio's promise that what an author is looking at is the
// page the build would write. Both implementations render it from the project
// itself -- the same theme, the same words, the same resolver -- applied to a
// draft that is not on disk, so the answer is comparable byte for byte, which
// is what this file does.
//
// Three things decide what a preview looks like, and all three are here: the
// markdown body (through the renderer a build uses), the kind and layout that
// choose a template, and the neighbours a saved item keeps. The clock is the
// fourth, and the only one the two sides cannot share -- each dates an undated
// draft with its own now -- so bodies drawn from now are compared with the date
// set aside.

// previewOf posts a draft and hands back the answer.
func previewOf(t *testing.T, h http.Handler, url, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, url, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// samePage compares an answer that is a whole page.
//
// A page is compared with its line endings set aside: the Go theme is read from
// files whose line endings are whatever the checkout gave them, so a rendered
// page carries CRLF on one machine and LF on another, and neither is something
// a reader can see. Everything else -- the headers, the bytes -- has to match.
func samePage(t *testing.T, what string, want, got *httptest.ResponseRecorder) {
	t.Helper()
	samePageWith(t, what, want, got, func(page string) string { return page })
}

// samePageWith is samePage with a rewrite applied to each page before it is
// compared, for the parts of a page no two servers can agree on.
func samePageWith(t *testing.T, what string, want, got *httptest.ResponseRecorder, rewrite func(string) string) {
	t.Helper()
	if want.Code != got.Code {
		t.Fatalf("%s: status: go %d, rust %d\n  go:   %s\n  rust: %s", what, want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: %s: go %q, rust %q", what, header, a, b)
		}
	}
	// Each side says how long its own page is, which is a fact about that side
	// even where the two disagree about line endings.
	for name, rec := range map[string]*httptest.ResponseRecorder{"go": want, "rust": got} {
		if declared, actual := rec.Header().Get("Content-Length"), len(rec.Body.String()); declared != strconv.Itoa(actual) {
			t.Fatalf("%s: %s says %q for a page of %d bytes", what, name, declared, actual)
		}
	}
	ended := func(page string) string {
		return strings.ReplaceAll(rewrite(page), "\r\n", "\n")
	}
	if a, b := ended(want.Body.String()), ended(got.Body.String()); a != b {
		t.Fatalf("%s: body differs: %s", what, firstLineApart(a, b))
	}
}

// firstLineApart names the first line two pages disagree on. A diff of two
// twelve kilobyte pages is not readable in a test's output.
func firstLineApart(a, b string) string {
	left, right := strings.Split(a, "\n"), strings.Split(b, "\n")
	for at := 0; at < len(left) && at < len(right); at++ {
		if left[at] != right[at] {
			return fmt.Sprintf("line %d: go %q, rust %q", at+1, clip(left[at]), clip(right[at]))
		}
	}
	return fmt.Sprintf("go draws %d lines, rust %d", len(left), len(right))
}

// clip shortens a line for a failure message.
func clip(line string) string {
	if len(line) > 200 {
		return line[:200] + "..."
	}
	return line
}

// samePreview posts the same draft to both and compares the whole answer.
func samePreview(t *testing.T, fromGo, fromRust http.Handler, url, body string) {
	t.Helper()
	samePage(t, "POST /api/v1/preview "+url+" "+body,
		previewOf(t, fromGo, url, body), previewOf(t, fromRust, url, body))
}

// drawn keeps the date out of a comparison: the page an undated draft is drawn
// as is dated with the moment it is drawn, and two servers drawn a moment apart
// are two different dates.
var drawn = regexp.MustCompile(`<time datetime="[^"]*">[^<]*</time>`)

func sameUndated(t *testing.T, fromGo, fromRust http.Handler, body string) {
	t.Helper()
	want := previewOf(t, fromGo, "/api/v1/preview", body)
	got := previewOf(t, fromRust, "/api/v1/preview", body)
	// Both drew a date, or the comparison would pass on two pages that have
	// none.
	for name, rec := range map[string]*httptest.ResponseRecorder{"go": want, "rust": got} {
		if n := len(drawn.FindAllString(rec.Body.String(), -1)); n != 1 {
			t.Fatalf("%s: %d dates in %s", name, n, rec.Body)
		}
	}
	samePageWith(t, "POST /api/v1/preview (undated) "+body, want, got, func(page string) string {
		return drawn.ReplaceAllString(page, `<time datetime="">`)
	})
}

// firstPost is one item of the project, by id, which is what an editor sends
// along with a draft it is editing.
func firstPost(t *testing.T, h http.Handler) string {
	t.Helper()
	listed := call(t, h, http.MethodGet, "/api/v1/contents", nil)
	if listed.Code != http.StatusOK {
		t.Fatalf("list the project: %d %s", listed.Code, listed.Body)
	}
	var page struct {
		Items []struct {
			ID   string `json:"id"`
			Kind string `json:"kind"`
		} `json:"items"`
	}
	if err := json.Unmarshal(listed.Body.Bytes(), &page); err != nil {
		t.Fatalf("read the listing: %v %s", err, listed.Body)
	}
	for _, item := range page.Items {
		if item.Kind == "post" {
			return item.ID
		}
	}
	t.Fatal("the project has no post")
	return ""
}

func TestTheRustApiDrawsAPreviewAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 4)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	// The body is the corpus the renderer was already pinned on: headings, a
	// table, a footnote, a task list, raw html, and a fence for a language
	// nobody highlights.
	//
	// A fence in a language that is highlighted is not here, and not because a
	// preview draws it differently: the two highlighters disagree about which
	// span a few characters belong to, which is the one difference the site
	// itself is allowed (see `RETRO.md` on S36 and D173).
	bodies := []string{
		"One plain paragraph.\n",
		"# A heading\n\nSome *text* with a [link](/x).\n\n## And another\n",
		"| a | b |\n| - | - |\n| 1 | 2 |\n",
		"- [ ] unsaid\n- [x] said\n",
		"A note[^1] and more.\n\n[^1]: The note.\n",
		"<b>raw html</b>\n",
		"```\nnot highlighted\n```\n",
		"```xyzzy\nno such language\n```\n",
		"Before.\n\n<!--more-->\n\nAfter the cut.\n",
	}

	for _, body := range bodies {
		encoded, err := json.Marshal(map[string]any{
			"kind":         "post",
			"title":        "A draft",
			"slug":         "a-draft",
			"status":       "draft",
			"published_at": "2026-01-02T03:04:05Z",
			"body":         body,
			"taxonomies":   map[string][]string{"tags": []string{"Go", "Notes"}},
		})
		if err != nil {
			t.Fatal(err)
		}
		samePreview(t, fromGo, fromRust, "/api/v1/preview", string(encoded))
	}
}

// The kind chooses the template, and the layout an item names chooses another
// one: a page is not drawn as a post, and a page that asks for `links` is drawn
// with that shape.
func TestTheRustApiDrawsEveryTemplateAPreviewCanAskFor(t *testing.T) {
	root := newProject(t, 3)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, body := range []string{
		`{"kind":"post","title":"A post","slug":"a-post","status":"published","published_at":"2026-01-02T03:04:05Z","body":"One.\n"}`,
		`{"kind":"page","title":"About","slug":"about","status":"published","published_at":"2026-01-02T03:04:05Z","body":"About this site.\n"}`,
		`{"kind":"page","title":"Links","slug":"links","status":"published","published_at":"2026-01-02T03:04:05Z","body":"Friends.\n","meta":{"layout":"links"}}`,
		// A layout nobody has a template for falls back to the kind's own.
		`{"kind":"page","title":"Odd","slug":"odd","status":"published","published_at":"2026-01-02T03:04:05Z","body":"Odd.\n","meta":{"layout":"nonesuch"}}`,
		// A layout name that is a path is not a layout name at all.
		`{"kind":"page","title":"Sneaky","slug":"sneaky","status":"published","published_at":"2026-01-02T03:04:05Z","body":"Sneaky.\n","meta":{"layout":"../base"}}`,
		// An item with no slug of its own still gets an address.
		`{"kind":"post","title":"Nameless","status":"published","published_at":"2026-01-02T03:04:05Z","body":"Nameless.\n"}`,
	} {
		samePreview(t, fromGo, fromRust, "/api/v1/preview", body)
	}
}

// A saved item keeps the neighbours its place among the others gave it, which
// is the half of a preview that depends on the project and not on the draft.
func TestTheRustApiKeepsASavedItemsNeighboursInAPreview(t *testing.T) {
	root := newProject(t, 4)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	id := firstPost(t, fromGo)
	samePreview(t, fromGo, fromRust, "/api/v1/preview?id="+id,
		`{"kind":"post","title":"Edited","slug":"edited","status":"published","published_at":"2026-01-02T03:04:05Z","body":"Changed.\n"}`)

	// An id nobody has is a draft like any other: the project has nothing to
	// say about where it sits.
	samePreview(t, fromGo, fromRust, "/api/v1/preview?id=01J8KQ2P3R4S5T6V7W8X9YZ0ZZ",
		`{"kind":"post","title":"Edited","slug":"edited","status":"published","published_at":"2026-01-02T03:04:05Z","body":"Changed.\n"}`)
}

// An undated draft is drawn as it will be published: the studio dates one when
// it publishes it, so a preview that showed no date would be showing a page
// nobody ever gets.
func TestTheRustApiDatesAnUndatedDraftAsAPreview(t *testing.T) {
	root := newProject(t, 2)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	sameUndated(t, fromGo, fromRust,
		`{"kind":"post","title":"Undated","slug":"undated","status":"draft","body":"One.\n"}`)
	// A saved draft is dated as published too, and a published one keeps the
	// date it was given.
	sameUndated(t, fromGo, fromRust,
		`{"kind":"post","title":"Undated","slug":"undated","status":"draft","published_at":null,"body":"One.\n"}`)
	samePreview(t, fromGo, fromRust, "/api/v1/preview",
		`{"kind":"post","title":"Dated","slug":"dated","status":"draft","published_at":"2020-05-05T00:00:00Z","body":"One.\n"}`)
}

// What neither side will draw. The refusals are compared as closely as the
// pages: a client that is told why is told the same thing by either side.
func TestTheRustApiRefusesABadPreviewAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, body := range []string{
		// No kind, and a kind the project does not have: a template cannot be
		// chosen without one.
		`{}`,
		`null`,
		`{"title":"x"}`,
		`{"kind":"nonesuch","title":"x","body":"One.\n"}`,
		``,
		`   `,
		`[]`,
		`5`,
		`{"kind":"post"}{"kind":"post"}`,
		`{"kind":1}`,
		`{"body":{}}`,
		`{"nope":1}`,
		`{"published_at":"2026-02-30T00:00:00Z"}`,
	} {
		samePreview(t, fromGo, fromRust, "/api/v1/preview", body)
	}
}
