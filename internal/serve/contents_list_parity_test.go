package serve_test

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The second API route to move to Rust is GET /api/v1/contents, the listing the
// studio opens with. It went second because it is the other half of the same
// read model: one query that filters, sorts, pages and joins taxonomies, and
// the answers it gives are the ones the whole first screen is drawn from.
//
// The comparison runs over a real project, because every interesting part of a
// listing is something a fixture would smooth over: which order items without a
// publication date fall into, whether a term matches the way its items spell
// it, whether the last page says there is another one.
func TestTheRustApiListsAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 3)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	queries := map[string]string{
		// Nothing asked for: the default ordering, the default limit, and
		// every published item on one page.
		"every item": "",
		// One page of two, which makes the answer carry a cursor and say
		// there is more.
		"a page":        "?limit=2",
		"one at a time": "?limit=1",
		// An item with no publication date of its own, which sorts as the
		// oldest rather than as nothing.
		"by title":   "?sort=title",
		"by updated": "?sort=-updated_at&limit=3",
		"two keys":   "?sort=kind,-slug",
		"counting":   "?count=true",
		"a kind":     "?kind=page",
		"a status":   "?status=published&limit=10",
		"both":       "?kind=post&status=published&count=true",
		"searching":  "?q=Heading",
		"no match":   "?q=nothing+in+here",
		"a term":     "?term=categories:Tech",
		"a term all": "?term_all=tags:Go",
		// A term is found by its slug, so the way an item spells it does not
		// decide whether it is found.
		"a term folded":     "?term=tags:go",
		"a term all folded": "?term_all=tags:GO",
		"a term creased":    "?term=tags:go-notes",
		"both terms":        "?term=categories:Tech&term=tags:Notes",
		"no terms":          "?term=tags:Missing",
		"a locale":          "?locale=en&limit=5",
		"an id":             "?id=01J8KQ2P3R4S5T6V7W8X9YZ000",
		"published in":      "?published_from=2026-01-02T00:00:00Z",
		"updated in":        "?updated_from=2026-01-01T00:00:00Z&updated_to=2030-01-01T00:00:00Z",
		"trash":             "?deleted_only=true",
		"with trash":        "?include_deleted=true",
		"everything":        "?limit=500&count=true&sort=slug",
		// Refusals, which are answers too: a parameter that is not known, a
		// sort field that is not sortable, a status that is not one, a
		// cursor that is not one of ours.
		"a misspelling":  "?stat=published",
		"a bad sort":     "?sort=body",
		"a bad status":   "?status=drafty",
		"a bad limit":    "?limit=0",
		"a bad cursor":   "?cursor=not-a-cursor",
		"a bad term":     "?term=rust",
		"a bad instant":  "?published_from=yesterday",
		"a short cursor": "?cursor=eyJ2IjpbIjEiXX0",
		"a counted page": "?count=true&limit=2",
		"a bad boolean":  "?include_deleted=yes",
		// A boolean that is not one is not a request to do anything, and the
		// studio reads it as no answer rather than an error.
		"a quiet count": "?count=yes",
	}

	for name, query := range queries {
		t.Run(name, func(t *testing.T) {
			sameAnswer(t, fromGo, fromRust, "/api/v1/contents"+query)
		})
	}
}

// A cursor is a promise to the client that it can hand the string back to
// whichever process answers next, so one written by Go has to continue a
// listing the Rust side is serving, and the other way round. Comparing two
// first pages would never show that: the strings could be equal and mean
// different rows.
func TestTheRustApiContinuesAGoCursor(t *testing.T) {
	root := newProject(t, 3)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	goFirst := call(t, fromGo, http.MethodGet, "/api/v1/contents?limit=1", nil)
	rustFirst := call(t, fromRust, http.MethodGet, "/api/v1/contents?limit=1", nil)
	if want, got := goFirst.Body.String(), rustFirst.Body.String(); want != got {
		t.Fatalf("first page differs\n  go:   %s\n  rust: %s", want, got)
	}

	cursor := cursorOf(t, goFirst)
	if cursor == "" {
		t.Fatal("the first page named no cursor, so there is no second page to compare")
	}

	goNext := call(t, fromGo, http.MethodGet, "/api/v1/contents?limit=1&cursor="+cursor, nil)
	rustNext := call(t, fromRust, http.MethodGet, "/api/v1/contents?limit=1&cursor="+cursor, nil)
	if want, got := goNext.Body.String(), rustNext.Body.String(); want != got {
		t.Fatalf("second page differs\n  go:   %s\n  rust: %s", want, got)
	}

	// And the page after that, which only exists if the cursor continued the
	// ordering rather than restarted it. The project has four items and one to
	// a page, so the third request is not the last page there is.
	second := cursorOf(t, goNext)
	if second == "" {
		t.Fatal("the second page named no cursor, so the third was never asked for")
	}
	sameAnswer(t, fromGo, fromRust, "/api/v1/contents?limit=1&cursor="+second)

	// A cursor taken from one ordering and offered to another cannot continue
	// it, and saying so is the contract rather than returning a first page
	// that looks like a next one.
	sameAnswer(t, fromGo, fromRust, "/api/v1/contents?sort=title&cursor="+cursor)
}

// sameAnswer asks both servers the same question and compares the whole answer:
// status, the headers a browser acts on, and the bytes.
func sameAnswer(t *testing.T, fromGo, fromRust http.Handler, path string) {
	t.Helper()
	sameAnswerWith(t, fromGo, fromRust, http.MethodGet, path, "")
}

// sameAnswerWith is sameAnswer for a request that carries something of its own:
// the method, and the cookie a signed-in browser would send. A route that
// answers about its caller can only be compared this way, and a comparison that
// left the cookie out would pass while signing nobody in.
func sameAnswerWith(t *testing.T, fromGo, fromRust http.Handler, method, path, cookie string) {
	t.Helper()
	sameRecorded(t, method+" "+path, callAs(t, fromGo, method, path, cookie), callAs(t, fromRust, method, path, cookie))
}

// sameRecorded compares two answers to one question: the status, the headers a
// browser acts on, and the bytes.
func sameRecorded(t *testing.T, what string, want, got *httptest.ResponseRecorder) {
	t.Helper()

	if want.Code != got.Code {
		t.Fatalf("%s: status: go %d, rust %d\n  go:   %s\n  rust: %s",
			what, want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control", "ETag"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: %s: go %q, rust %q", what, header, a, b)
		}
	}
	if a, b := want.Body.String(), got.Body.String(); a != b {
		t.Fatalf("%s: body differs\n  go:   %s\n  rust: %s", what, a, b)
	}
	if a, b := want.Header().Get("Content-Length"), got.Header().Get("Content-Length"); a != b {
		t.Fatalf("%s: Content-Length: go %q, rust %q", what, a, b)
	}
	// A refusal is only half compared by its status: the field it names is
	// what a client corrects, and a 400 that names nothing would pass.
	if want.Code >= 400 && want.Body.Len() < 10 {
		t.Fatalf("%s: go answered %d with a body it did not explain: %q", what, want.Code, want.Body)
	}
}

func cursorOf(t *testing.T, res *httptest.ResponseRecorder) string {
	t.Helper()
	var page struct {
		NextCursor string `json:"next_cursor"`
	}
	if err := json.Unmarshal(res.Body.Bytes(), &page); err != nil {
		t.Fatalf("read the page: %v", err)
	}
	if page.NextCursor == "" {
		return ""
	}
	// The cursor is base64 in the URL alphabet, so it goes into a query string
	// as it came out: a client hands it back unescaped for the same reason.
	return page.NextCursor
}
