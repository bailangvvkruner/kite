package serve_test

// The first write of an item to move is POST /api/v1/contents.
//
// A create is a write, and so it is compared the way the settings save was: the
// same draft is posted to two projects that started as the same bytes, and what
// is compared is both the answer and the file it left behind. Three things a
// create is *supposed* to differ in are drained before the comparison -- the
// identity it minted, the instant it happened at, and the digest of the bytes
// those two end up in -- and everything else has to match to the byte.
//
// What is left is the part that took the work: the slug the title turns into,
// the folder that slug becomes, whether a taken name is suffixed or refused,
// the order of the keys in the file, and the timestamps a fresh file does *not*
// record.

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/serve"
)

// created is the part of an item a create's answer is checked by.
type created struct {
	ID        string `json:"id"`
	Kind      string `json:"kind"`
	Slug      string `json:"slug"`
	Title     string `json:"title"`
	Locator   string `json:"locator"`
	URL       string `json:"url"`
	Revision  string `json:"revision"`
	CreatedAt string `json:"created_at"`
	UpdatedAt string `json:"updated_at"`
	Published string `json:"published_at"`
	Deleted   string `json:"deleted_at"`
}

// The three things two runs of a create cannot share, each drained into text of
// the same length so that a body which still differs in length, or in anything
// else, still reads as the difference it is.
var (
	identityText = regexp.MustCompile(`[0-9A-HJKMNP-TV-Z]{26}`)
	instantText  = regexp.MustCompile(`\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ`)
	digestText   = regexp.MustCompile(`sha256:[0-9a-f]{64}`)
)

func drained(text string) string {
	text = digestText.ReplaceAllString(text, "sha256:"+strings.Repeat("0", 64))
	text = instantText.ReplaceAllString(text, "0000-00-00T00:00:00Z")
	return identityText.ReplaceAllString(text, strings.Repeat("0", 26))
}

// postCreate sends one create the way the studio does.
func postCreate(t *testing.T, h http.Handler, body, ifMatch string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/contents", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	if ifMatch != "" {
		req.Header.Set("If-Match", ifMatch)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// fileOf is the file a locator addresses: a bundle is a directory named for its
// index, and a single file is its own address.
func fileOf(root, locator string) string {
	rel := filepath.FromSlash(locator)
	if strings.HasSuffix(locator, ".md") {
		return filepath.Join(root, rel)
	}
	return filepath.Join(root, rel, "index.md")
}

// sameCreate posts one draft to both sides, compares the answers and the file
// each one wrote, and hands back what the Go side answered.
func sameCreate(t *testing.T, p *pair, body string) *httptest.ResponseRecorder {
	t.Helper()
	want := postCreate(t, p.fromGo, body, "")
	got := postCreate(t, p.fromRust, body, "")

	if want.Code != got.Code {
		t.Fatalf("%s: status: go %d, rust %d\n  go:   %s\n  rust: %s",
			body, want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: %s: go %q, rust %q", body, header, a, b)
		}
	}
	if a, b := want.Body.Len(), got.Body.Len(); a != b {
		t.Fatalf("%s: the answers are %d and %d bytes long\n  go:   %s\n  rust: %s",
			body, a, b, want.Body, got.Body)
	}
	if a, b := want.Body.String(), got.Body.String(); drained(a) != drained(b) {
		t.Fatalf("%s: body differs\n%s", body, differ(drained(a), drained(b)))
	}
	if want.Code != http.StatusCreated {
		// A refusal has no entity tag to draw from a file that was not made.
		for _, header := range []string{"ETag", "Location"} {
			if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
				t.Fatalf("%s: %s: go %q, rust %q", body, header, a, b)
			}
		}
		return want
	}

	// Each side is held to its own file first: the identity it answered with is
	// the one it loaded, the revision is the digest of the bytes it wrote, and
	// the time is the moment it wrote them. Only then is one side compared with
	// the other, which is the part that would pass while both were wrong.
	fromGo := checkCreated(t, "go", want, p.goRoot)
	fromRust := checkCreated(t, "rust", got, p.rustRoot)
	if fromGo.Locator != fromRust.Locator || fromGo.Slug != fromRust.Slug || fromGo.Kind != fromRust.Kind {
		t.Fatalf("%s: the item was not placed the same way: %+v, %+v", body, fromGo, fromRust)
	}

	goFile := drained(string(readFile(t, fileOf(p.goRoot, fromGo.Locator))))
	rustFile := drained(string(readFile(t, fileOf(p.rustRoot, fromRust.Locator))))
	if goFile != rustFile {
		t.Fatalf("%s: the files differ\n%s", body, differ(goFile, rustFile))
	}
	return want
}

// differ describes where two texts stop agreeing, quoting the bytes around the
// difference: a line ending is invisible in a printed file, and a file that
// differs only in its line endings is exactly the difference a write test is
// for.
func differ(want, got string) string {
	at := 0
	for at < len(want) && at < len(got) && want[at] == got[at] {
		at++
	}
	window := func(s string) string {
		lo, hi := at-40, at+40
		if lo < 0 {
			lo = 0
		}
		if hi > len(s) {
			hi = len(s)
		}
		return fmt.Sprintf("%q (from byte %d)", s[lo:hi], lo)
	}
	return fmt.Sprintf("the first difference is at byte %d of %d and %d\n  go:   %s\n  rust: %s",
		at, len(want), len(got), window(want), window(got))
}

// checkCreated holds one side's answer to the file that side wrote.
func checkCreated(t *testing.T, side string, rec *httptest.ResponseRecorder, root string) created {
	t.Helper()
	var out created
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("%s: the answer is not an item: %v\n%s", side, err, rec.Body)
	}
	if !identityText.MatchString(out.ID) || len(out.ID) != 26 {
		t.Fatalf("%s: id = %q, want a ULID", side, out.ID)
	}
	if got, want := rec.Header().Get("Location"), "/api/v1/contents/"+out.ID; got != want {
		t.Fatalf("%s: Location = %q, want %q", side, got, want)
	}
	data := readFile(t, fileOf(root, out.Locator))
	sum := sha256.Sum256(data)
	if want := "sha256:" + hex.EncodeToString(sum[:]); out.Revision != want {
		t.Fatalf("%s: revision = %s, but the file it wrote is %s", side, out.Revision, want)
	}
	if got, want := rec.Header().Get("ETag"), `"`+out.Revision+`"`; got != want {
		t.Fatalf("%s: ETag = %s, want %s", side, got, want)
	}
	if got, want := rec.Header().Get("Content-Length"), strconv.Itoa(rec.Body.Len()); got != want {
		t.Fatalf("%s: Content-Length = %q, but the answer is %d bytes", side, got, rec.Body.Len())
	}
	// A new file records when it was made, and the read model answers with that
	// moment for the update time too, because the file keeps none of its own.
	if out.CreatedAt == "" || out.CreatedAt != out.UpdatedAt {
		t.Fatalf("%s: created %q, updated %q", side, out.CreatedAt, out.UpdatedAt)
	}
	at, err := time.Parse(time.RFC3339, out.CreatedAt)
	if err != nil {
		t.Fatalf("%s: created_at is not a time: %v", side, err)
	}
	if since := time.Since(at); since < 0 || since > 2*time.Minute {
		t.Fatalf("%s: created_at = %s, which is %v from now", side, out.CreatedAt, since)
	}
	return out
}

func readFile(t *testing.T, path string) []byte {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("%v", err)
	}
	return data
}

// TestTheRustApiCreatesAsTheGoSideDoes is every shape a draft arrives in, posted
// to one project in one order, because a create answers about the project it
// lands in: the second draft of a title takes the next name only because the
// first one took this one.
func TestTheRustApiCreatesAsTheGoSideDoes(t *testing.T) {
	p := newPair(t, 2)

	for _, c := range []struct {
		why  string
		body string
		slug string
	}{
		{"a draft", `{"kind":"post","title":"A new post","status":"draft","body":"Hello."}`, "a-new-post"},
		{"a slug the author typed", `{"kind":"post","title":"A new post","slug":"typed-slug","status":"published","body":"Hello."}`, "typed-slug"},
		{"a scheduled post", `{"kind":"post","title":"A new post","status":"scheduled","body":"x","published_at":"2026-01-02T03:04:05Z"}`, "a-new-post-2"},
		{"a title that needs quoting", `{"kind":"post","title":"A very: odd #title","status":"published","body":"Body with\ntwo lines.\n"}`, "a-very-odd-title"},
		{"no title", `{"kind":"post","title":"","status":"published"}`, "untitled"},
		{"metadata of every shape", `{"kind":"post","title":"Meta","status":"published","meta":{"description":"A summary","weight":3,"draft_extra":true,"list":["a","b"],"deep":{"x":1}}}`, "meta"},
		{"taxonomies, aliases and a locale", `{"kind":"post","title":"Tags","status":"published","taxonomies":{"tags":["Go","Notes"],"categories":["Tech"]},"aliases":["/old/","/older/"],"locale":"zh-CN"}`, "tags"},
		{"a page rather than a post", `{"kind":"page","title":"A page","status":"published","body":"Page body."}`, "a-page"},
		{"letters that are not latin", `{"kind":"post","title":"中文标题","status":"published","body":"中文内容。"}`, "中文标题"},
		{"a title taken once", `{"kind":"post","title":"Same title","status":"published"}`, "same-title"},
		{"a title taken twice", `{"kind":"post","title":"Same title","status":"published"}`, "same-title-2"},
		{"a slug of letters that are not latin", `{"kind":"post","title":"Quotes","slug":"类别","status":"published"}`, "类别"},
		{"an empty body", `{"kind":"post","title":"Empty body","status":"published","body":""}`, "empty-body"},
		{"a body with windows line endings", `{"kind":"post","title":"CRLF","status":"published","body":"one\r\ntwo\r\n"}`, "crlf"},
		{"metadata a form cleared", `{"kind":"post","title":"Extra","status":"published","meta":{"description":null,"keep":"yes"}}`, "extra"},
		{"a slug that is then taken", `{"kind":"post","title":"Taken","slug":"taken","status":"published"}`, "taken"},
	} {
		t.Run(c.why, func(t *testing.T) {
			answer := sameCreate(t, p, c.body)
			if answer.Code != http.StatusCreated {
				t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusCreated, answer.Body)
			}
			var out created
			if err := json.Unmarshal(answer.Body.Bytes(), &out); err != nil {
				t.Fatal(err)
			}
			if out.Slug != c.slug {
				t.Fatalf("slug = %q, want %q", out.Slug, c.slug)
			}
		})
	}

	// The whole tree at the end, not just the files the answers named: a create
	// that left a stray file behind would be a difference the answers never
	// mention. Both projects started as the same bytes, so the same creates
	// have to leave the same names as well as the same contents.
	goPaths, rustPaths := treeOf(t, p.goRoot), treeOf(t, p.rustRoot)
	if len(goPaths) != len(rustPaths) {
		t.Fatalf("the projects hold %d and %d files\n  go:   %v\n  rust: %v",
			len(goPaths), len(rustPaths), goPaths, rustPaths)
	}
	for i := range goPaths {
		if goPaths[i] != rustPaths[i] {
			t.Fatalf("the projects do not hold the same files\n  go:   %v\n  rust: %v", goPaths, rustPaths)
		}
		goFile := drained(string(readFile(t, filepath.Join(p.goRoot, filepath.FromSlash(goPaths[i])))))
		rustFile := drained(string(readFile(t, filepath.Join(p.rustRoot, filepath.FromSlash(rustPaths[i])))))
		if goFile != rustFile {
			t.Fatalf("%s differs\n%s", goPaths[i], differ(goFile, rustFile))
		}
	}
}

// treeOf is every file under the project's content, in path order.
func treeOf(t *testing.T, root string) []string {
	t.Helper()
	var paths []string
	err := filepath.Walk(filepath.Join(root, "content"), func(path string, info os.FileInfo, err error) error {
		if err != nil || info.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return err
		}
		paths = append(paths, filepath.ToSlash(rel))
		return nil
	})
	if err != nil {
		t.Fatalf("%v", err)
	}
	return paths
}

// refusalOf is what a client is told, once the JSON is read back.
func refusalOf(t *testing.T, rec *httptest.ResponseRecorder) struct {
	Code    string `json:"code"`
	Message string `json:"message"`
	Field   string `json:"field"`
} {
	t.Helper()
	var out struct {
		Error struct {
			Code    string `json:"code"`
			Message string `json:"message"`
			Field   string `json:"field"`
		} `json:"error"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("the refusal is not JSON: %v\n%s", err, rec.Body)
	}
	return out.Error
}

// TestTheRustApiRefusesACreateItCannotMake is every reason a create is turned
// down, each compared in the sentence a client is shown. A refusal that happens
// after the file is written is not a refusal, so the project is checked to be
// untouched at the end.
func TestTheRustApiRefusesACreateItCannotMake(t *testing.T) {
	p := newPair(t, 2)

	// A slug the author typed is somebody's address already, and is refused
	// rather than quietly renamed: it is the URL they asked for.
	sameCreate(t, p, `{"kind":"post","title":"Taken","slug":"taken","status":"published"}`)
	before := treeOf(t, p.rustRoot)

	for _, c := range []struct {
		why     string
		body    string
		ifMatch string
		problem string
	}{
		{"nothing at all", `{}`, "", "kind is required"},
		{"no kind", `{"title":"x","status":"published"}`, "", "kind is required"},
		{"a kind the site does not have", `{"kind":"nope","title":"x","status":"published"}`, "", `unknown kind: nope`},
		{"a status that is not one", `{"kind":"post","title":"x","status":"bogus"}`, "", `unknown status "bogus"`},
		{"a post scheduled for no date", `{"kind":"post","title":"x","status":"scheduled"}`, "", "scheduled status requires published_at"},
		{"a slug somebody else has", `{"kind":"post","title":"Other","slug":"taken","status":"published"}`, "", `slug "taken" is already used by content/posts/taken`},
		{"a header a create cannot honor", `{"kind":"post","title":"With match","status":"published"}`, `"sha256:x"`, "a create has nothing to match"},
	} {
		t.Run(c.why, func(t *testing.T) {
			want := postCreate(t, p.fromGo, c.body, c.ifMatch)
			got := postCreate(t, p.fromRust, c.body, c.ifMatch)
			if want.Code != got.Code {
				t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s", want.Code, got.Code, want.Body, got.Body)
			}
			if want.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
			}
			// The refusal names the identity it minted, so the sentences are
			// compared with the identity and the moment taken out.
			if a, b := want.Body.String(), got.Body.String(); drained(a) != drained(b) {
				t.Fatalf("body differs\n  go:   %s\n  rust: %s", a, b)
			}
			if m := refusalOf(t, want); !strings.Contains(m.Message, c.problem) {
				t.Fatalf("the refusal does not say %q: %s", c.problem, want.Body)
			} else if m.Code != "invalid_request" {
				t.Fatalf("the refusal is %q, want an invalid request: %s", m.Code, want.Body)
			}
		})
	}

	if after := treeOf(t, p.rustRoot); len(after) != len(before) {
		t.Fatalf("a refused create wrote a file:\n  before: %v\n  after:  %v", before, after)
	}
}

// TestTheRustApiRefusesToCreateInAReadOnlyProject is the deployment started
// without --write: the studio offers no editor, and a create is answered as the
// thing the server is not.
func TestTheRustApiRefusesToCreateInAReadOnlyProject(t *testing.T) {
	root := newProject(t, 1)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{
		Admin: true, APIUpstream: rustImpl(t, root),
	}).Handler()

	body := `{"kind":"post","title":"A new post","status":"draft"}`
	want := postCreate(t, fromGo, body, "")
	got := postCreate(t, fromRust, body, "")
	sameRecorded(t, "POST /api/v1/contents", want, got)
	if want.Code != http.StatusMethodNotAllowed {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusMethodNotAllowed, want.Body)
	}
	if !strings.Contains(want.Body.String(), `"code":"read_only"`) {
		t.Fatalf("the refusal does not say the server is read only: %s", want.Body)
	}
	if _, err := os.Stat(filepath.Join(root, "content", "posts", "a-new-post")); !os.IsNotExist(err) {
		t.Fatalf("a read-only server wrote to the project: %v", err)
	}
}
