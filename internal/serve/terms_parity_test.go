package serve_test

import (
	"encoding/json"
	"fmt"
	"io/fs"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// modifiedText matches the one field two copies of a project cannot share: the
// modification time of a file. The two copies are written a moment apart, so
// their mtimes differ by however long the fixture took -- which is the only
// difference a term's page carries between two identical projects.
var modifiedText = regexp.MustCompile(`"modified_at":"[^"]*"`)

// termDigest matches the way a term's entity tag fingerprints its items. The
// digest is over each item's own revision, so two copies of a project whose
// files were written in different seconds -- which is what one delete on each
// side is -- have different digests while agreeing about everything the digest
// is drawn from. The recipe itself is compared exactly wherever the files are
// the same: a read of a term, and the tag a change sends back before it is made.
var termDigest = regexp.MustCompile(`term:[0-9a-f]{32}`)

// termTag is the whole header a term's page carries: a quoted tag whose value
// is one of those digests.
var termTag = regexp.MustCompile(`^"term:[0-9a-f]{32}"$`)

// sameTermAnswer compares two answers about a term: the status, the headers a
// browser acts on, and the bodies once the two files' own mtimes are set aside.
func sameTermAnswer(t *testing.T, what string, want, got *httptest.ResponseRecorder) {
	t.Helper()
	settle := func(res *httptest.ResponseRecorder) string {
		return drained(modifiedText.ReplaceAllString(res.Body.String(), `"modified_at":"at"`))
	}
	if want.Code != got.Code {
		t.Fatalf("%s: status: go %d, rust %d\n  go:   %s\n  rust: %s",
			what, want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: %s: go %q, rust %q\n  go:   %s\n  rust: %s",
				what, header, a, b, want.Body, got.Body)
		}
	}
	// A term's tag is drawn from the items' own revisions, which two copies of a
	// project can disagree about only where the copies themselves do -- a file
	// written by each side at its own moment. What has to agree either way is
	// that it is a term's tag and not something else.
	if a, b := want.Header().Get("ETag"), got.Header().Get("ETag"); a != b &&
		termDigest.ReplaceAllString(a, "term:ed") != termDigest.ReplaceAllString(b, "term:ed") {
		t.Fatalf("%s: ETag: go %q, rust %q", what, a, b)
	}
	if a, b := settle(want), settle(got); a != b {
		t.Fatalf("%s: body differs\n%s", what, differ(a, b))
	}
}

// contentFiles is every file under a project's content directory, by relative
// path.
func contentFiles(t *testing.T, root string) map[string]string {
	t.Helper()
	dir := filepath.Join(root, "content")
	out := map[string]string{}
	err := filepath.WalkDir(dir, func(path string, entry fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if entry.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(dir, path)
		if err != nil {
			return err
		}
		out[filepath.ToSlash(rel)] = string(readFile(t, path))
		return nil
	})
	if err != nil {
		t.Fatalf("%s: %v", root, err)
	}
	return out
}

// sameFiles compares every file of both projects' content: the same set of
// files, holding the same bytes. A term change that answered alike from files
// written differently would pass a comparison of the answer alone and disagree
// with the other side at the next edit.
func sameFiles(t *testing.T, what, goRoot, rustRoot string) {
	t.Helper()
	fromGo, fromRust := contentFiles(t, goRoot), contentFiles(t, rustRoot)
	for path, want := range fromGo {
		got, ok := fromRust[path]
		if !ok {
			t.Fatalf("%s: %s is on the go side only", what, path)
		}
		if a, b := drained(want), drained(got); a != b {
			t.Fatalf("%s: %s differs\n%s", what, path, differ(a, b))
		}
	}
	for path := range fromRust {
		if _, ok := fromGo[path]; !ok {
			t.Fatalf("%s: %s is on the rust side only", what, path)
		}
	}
}

// termSend sends one request about a term with the revision a change carries.
func termSend(t *testing.T, h http.Handler, method, path, body, ifMatch string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	if body != "" {
		req.Header.Set("Content-Type", "application/json")
	}
	if ifMatch != "" {
		req.Header.Set("If-Match", ifMatch)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// termPathOf is where a term lives, with the term escaped into one segment: a
// term is free text and may hold a slash.
func termPathOf(taxonomy, term string) string {
	return "/api/v1/taxonomies/" + url.PathEscape(taxonomy) + "/terms/" + url.PathEscape(term)
}

// readTermTag reads a term on one side and hands back the tag a change to it
// sends back.
func readTermTag(t *testing.T, h http.Handler, taxonomy, term string) string {
	t.Helper()
	rec := termSend(t, h, http.MethodGet, termPathOf(taxonomy, term), "", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("GET %s/%s: %d\n%s", taxonomy, term, rec.Code, rec.Body)
	}
	tag := rec.Header().Get("ETag")
	if tag == "" {
		t.Fatal("a term was read without an ETag, so a change to it has nothing to send back")
	}
	return tag
}

// changeTerm sends the same change to both sides with the tag each side's own
// read handed out, compares the two answers and the files each side left.
func changeTerm(t *testing.T, p *pair, what, method, taxonomy, term, body string) *httptest.ResponseRecorder {
	t.Helper()
	goTag := readTermTag(t, p.fromGo, taxonomy, term)
	rustTag := readTermTag(t, p.fromRust, taxonomy, term)
	// Each side sends back the tag its own read handed out, which is what a
	// client does. The two tags are the same string wherever the two projects
	// hold the same files (which `sameTermRead` asserts); where a change has
	// already been made on each side, the bytes differ by its second and so do
	// the tags. What both must be, either way, is a term's fingerprint rather
	// than an item's revision.
	for _, tag := range []string{goTag, rustTag} {
		if !termTag.MatchString(tag) {
			t.Fatalf("%s: %q is not a term's tag", what, tag)
		}
	}
	want := termSend(t, p.fromGo, method, termPathOf(taxonomy, term), body, goTag)
	got := termSend(t, p.fromRust, method, termPathOf(taxonomy, term), body, rustTag)
	sameTermAnswer(t, what, want, got)
	sameFiles(t, what, p.goRoot, p.rustRoot)
	return want
}

// sameTermRead compares one read of a term on both sides.
//
// The tag is compared exactly, which only holds where no write has stamped its
// own moment into the files: a deletion records when it happened, and two
// copies deleted a second apart have two revisions to fingerprint. A read that
// follows such a write is compared by `sameTermAnswer` instead, which checks
// that the tag is a term's without demanding the digits.
func sameTermRead(t *testing.T, p *pair, taxonomy, term string) *httptest.ResponseRecorder {
	t.Helper()
	want, got := termReadOnEachSide(t, p, taxonomy, term)
	if a, b := want.Header().Get("ETag"), got.Header().Get("ETag"); a != b {
		t.Fatalf("GET %s/%s: ETag: go %q, rust %q\n  go:   %s\n  rust: %s",
			taxonomy, term, a, b, want.Body, got.Body)
	}
	sameTermAnswer(t, "GET "+taxonomy+"/"+term, want, got)
	return want
}

// termReadOnEachSide asks both sides for one term and hands back what each
// answered, without deciding how their tags are to be compared.
func termReadOnEachSide(t *testing.T, p *pair, taxonomy, term string) (want, got *httptest.ResponseRecorder) {
	t.Helper()
	want = termSend(t, p.fromGo, http.MethodGet, termPathOf(taxonomy, term), "", "")
	got = termSend(t, p.fromRust, http.MethodGet, termPathOf(taxonomy, term), "", "")
	return want, got
}

// aPairFiledLikes is a pair of projects whose posts are filed as the caller
// says: the same fixture on both sides, so a term change starts from the same
// bytes.
func aPairFiledLikes(t *testing.T, filings ...[2]string) *pair {
	t.Helper()
	return newPairLike(t, 0, func(t *testing.T, root string) {
		for i, filing := range filings {
			postFiled(t, root, i, filing[0], filing[1])
		}
	})
}

// itemTag is the revision one item stands at, as its own read hands it out.
func itemTag(t *testing.T, h http.Handler, id string) string {
	t.Helper()
	rec := call(t, h, http.MethodGet, "/api/v1/contents/"+id, nil)
	if rec.Code != http.StatusOK {
		t.Fatalf("GET %s: %d\n%s", id, rec.Code, rec.Body)
	}
	tag := rec.Header().Get("ETag")
	if tag == "" {
		t.Fatal("a read returned no ETag, so an edit has no revision to send back")
	}
	return tag
}

// retitle edits one item's title the way the studio does: read it, change one
// field, send it back against the revision it was read at.
func retitle(t *testing.T, h http.Handler, id, title string) {
	t.Helper()
	read := call(t, h, http.MethodGet, "/api/v1/contents/"+id, nil)
	if read.Code != http.StatusOK {
		t.Fatalf("GET %s: %d\n%s", id, read.Code, read.Body)
	}
	var item map[string]any
	if err := json.Unmarshal(read.Body.Bytes(), &item); err != nil {
		t.Fatalf("read %s: %v", id, err)
	}
	// The draft is the item's own fields and only those: the rest is what the
	// server derives, and a body carrying it would be refused.
	draft := map[string]any{
		"kind": item["kind"], "title": title, "status": item["status"], "body": item["body"],
	}
	for _, key := range []string{"slug", "meta", "taxonomies", "aliases", "locale", "published_at"} {
		if value, ok := item[key]; ok {
			draft[key] = value
		}
	}
	encoded, err := json.Marshal(draft)
	if err != nil {
		t.Fatal(err)
	}
	if rec := putItem(t, h, id, read.Header().Get("ETag"), string(encoded)); rec.Code != http.StatusOK {
		t.Fatalf("edit %s: %d\n%s", id, rec.Code, rec.Body)
	}
}

// spelledPair is the four-post fixture whose tags write Go three ways: 0 and 2
// carry Go and Notes, 1 carries go, and 3 GO and Go.
func spelledPair(t *testing.T) *pair {
	t.Helper()
	return aPairFiledLikes(t,
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [go]\n"},
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [GO, Go]\n"},
	)
}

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

// The seventh API route to move is GET /api/v1/taxonomies/{taxonomy}/terms/{term}:
// one term and every item that carries it -- the page that opens a term before
// renaming or removing it.
//
// It is a read of the same index the term list is drawn from, and what it adds
// is the items themselves: their revisions are what a change sends back, and
// the set of them is what the ETag fingerprints. A page that listed the items
// without saying which version each one is at would leave a client unable to
// make the change it opened the page to make.

// TestTheRustApiReadsATermAsTheGoSideDoes is the page itself, over a term written
// more than one way and over the trash.
func TestTheRustApiReadsATermAsTheGoSideDoes(t *testing.T) {
	p := spelledPair(t)

	sameTermRead(t, p, "tags", "Go")
	// The same term, asked for by another spelling: one slug is one term.
	sameTermRead(t, p, "tags", "go")
	sameTermRead(t, p, "tags", "GO")
	sameTermRead(t, p, "tags", "Notes")

	// The answer says what the term is, how many live items carry it, where its
	// page is, and which of its items are in the trash -- read from the Go side,
	// where the two were just shown to agree.
	body := sameTermRead(t, p, "tags", "Go").Body.String()
	if !strings.Contains(body, `"term":"Go"`) || !strings.Contains(body, `"count":4`) {
		t.Fatalf("Go is not the term on four items: %s", body)
	}
	if !strings.Contains(body, `"variants":["GO","go"]`) {
		t.Fatalf("the ways Go is written are not GO and go: %s", body)
	}
	// Every item is listed with what a change to the term would send back.
	var detail struct {
		Items []struct {
			ID       string `json:"id"`
			Revision string `json:"revision"`
			Locator  string `json:"locator"`
		} `json:"items"`
	}
	if err := json.Unmarshal([]byte(body), &detail); err != nil {
		t.Fatalf("the term is not a term: %v\n%s", err, body)
	}
	if len(detail.Items) != 4 {
		t.Fatalf("Go lists %d items, want 4", len(detail.Items))
	}
	for _, item := range detail.Items {
		if item.ID == "" || item.Revision == "" || item.Locator == "" {
			t.Fatalf("an item does not say which file a change would touch: %+v", item)
		}
	}

	// A term no item carries, and a taxonomy the site does not declare.
	for _, path := range []string{
		termPathOf("tags", "Nowhere"),
		termPathOf("nonsense", "Go"),
		// A term with no address is not a term: its slug is empty.
		termPathOf("tags", "/"),
	} {
		want := termSend(t, p.fromGo, http.MethodGet, path, "", "")
		got := termSend(t, p.fromRust, http.MethodGet, path, "", "")
		sameTermAnswer(t, "GET "+path, want, got)
	}
}

// A trashed item keeps its terms, so a term's page lists it and says so: a
// change that skipped it would come back the moment it is restored.
func TestTheRustApiReadsATermsTrashAsTheGoSideDoes(t *testing.T) {
	p := spelledPair(t)
	// One delete on each side, each against its own revision of the same file.
	const id = "01J8KQ2P3R4S5T6V7W8X9YZ000"
	if rec := deleteItem(t, p.fromGo, id, itemTag(t, p.fromGo, id)); rec.Code != http.StatusNoContent {
		t.Fatalf("delete on the go side: %d %s", rec.Code, rec.Body)
	}
	if rec := deleteItem(t, p.fromRust, id, itemTag(t, p.fromRust, id)); rec.Code != http.StatusNoContent {
		t.Fatalf("delete on the rust side: %d %s", rec.Code, rec.Body)
	}
	sameFiles(t, "the same item trashed", p.goRoot, p.rustRoot)

	// Each side deleted the same item at its own moment, so the two files may
	// carry two deletion times and therefore two revisions -- the one thing two
	// copies of a project cannot share. Both sides must fingerprint the set
	// they actually wrote, which is what `sameTermAnswer` checks: the tag is a
	// term's tag (not an item's revision), and everything else about the answer
	// agrees.
	want, got := termReadOnEachSide(t, p, "tags", "Notes")
	sameTermAnswer(t, "GET tags/Notes", want, got)
	var detail struct {
		Term  string `json:"term"`
		Count int    `json:"count"`
		Items []struct {
			ID      string `json:"id"`
			Trashed bool   `json:"trashed"`
		} `json:"items"`
	}
	if err := json.Unmarshal(want.Body.Bytes(), &detail); err != nil {
		t.Fatalf("the term is not a term: %v\n%s", err, want.Body)
	}
	if detail.Count != 1 || len(detail.Items) != 2 {
		t.Fatalf("Notes = %d live of %d items, want 1 of 2: %s", detail.Count, len(detail.Items), want.Body)
	}
	for _, item := range detail.Items {
		if item.Trashed != (item.ID == id) {
			t.Fatalf("%s trashed = %v: %s", item.ID, item.Trashed, want.Body)
		}
	}
	// And the tag the page hands back reaches the trashed item too: it is drawn
	// from every carrier, not from the live ones.
	if tag := want.Header().Get("ETag"); !strings.HasPrefix(tag, `"term:`) {
		t.Fatalf("a term's ETag is not a term's: %q", tag)
	}
}

// The eighth API route to move is PUT /api/v1/taxonomies/{taxonomy}/terms/{term}:
// a term renamed on every item that carries it, merging it into another term
// when the new name is already in use.
//
// What makes this one worth its own test rather than a case of a write test is
// that it is the first change that reaches a *set*: the same answer has to come
// from the same files, and the refusal a stale read earns has to happen before
// any of them is written.

// TestTheRustApiRenamesATermAsTheGoSideDoes is the plain case: one spelling
// becomes another on every item carrying it, and nothing else changes.
func TestTheRustApiRenamesATermAsTheGoSideDoes(t *testing.T) {
	p := aPairFiledLikes(t,
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Go]\n"},
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Go]\n"},
	)

	want := changeTerm(t, p, "rename", http.MethodPut, "tags", "Notes", `{"name":" Journal "}`)
	if want.Code != http.StatusOK {
		t.Fatalf("rename: %d\n%s", want.Code, want.Body)
	}
	// The answer is the term at its new name, and it has to be one: the name is
	// trimmed before it is written, so the page that opened is the page that
	// comes back.
	if !strings.Contains(want.Body.String(), `"term":"Journal"`) {
		t.Fatalf("the rename did not answer with Journal: %s", want.Body)
	}
	if !strings.Contains(want.Body.String(), `"count":2`) {
		t.Fatalf("Journal is not on two items: %s", want.Body)
	}
	// The files hold the new name and only the name: the line it was on is the
	// line that changed.
	for i := 0; i < 4; i++ {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if i%2 == 0 {
			if !strings.Contains(file, "tags: [Go, Journal]\n") {
				t.Fatalf("post %d does not carry Journal:\n%s", i, file)
			}
			continue
		}
		if strings.Contains(file, "Journal") {
			t.Fatalf("post %d does not carry Notes but was renamed:\n%s", i, file)
		}
	}
	// And the term is gone: the page that opened it is a 404 now, on both sides.
	want = termSend(t, p.fromGo, http.MethodGet, termPathOf("tags", "Notes"), "", "")
	got := termSend(t, p.fromRust, http.MethodGet, termPathOf("tags", "Notes"), "", "")
	sameTermAnswer(t, "GET a term that was renamed away", want, got)
}

// Renaming into a term that exists is how two terms become one, and an item that
// carried both must not end up with the survivor twice.
func TestTheRustApiMergesTwoTermsAsTheGoSideDoes(t *testing.T) {
	p := aPairFiledLikes(t,
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Notes]\n"},
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Go]\n"},
	)

	want := changeTerm(t, p, "merge", http.MethodPut, "tags", "Notes", `{"name":"Go"}`)
	if want.Code != http.StatusOK {
		t.Fatalf("merge: %d\n%s", want.Code, want.Body)
	}
	if !strings.Contains(want.Body.String(), `"count":4`) {
		t.Fatalf("Go is not on four items after the merge: %s", want.Body)
	}
	for i := 0; i < 4; i++ {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if !strings.Contains(file, "tags: [Go]\n") {
			t.Fatalf("post %d does not carry Go exactly once:\n%s", i, file)
		}
	}
}

// The ninth API route to move is DELETE /api/v1/taxonomies/{taxonomy}/terms/{term}:
// a term taken off every item that carries it, with the items themselves left
// behind.
func TestTheRustApiRemovesATermAsTheGoSideDoes(t *testing.T) {
	p := newPair(t, 4)

	want := changeTerm(t, p, "remove", http.MethodDelete, "categories", "Tech", "")
	if want.Code != http.StatusNoContent {
		t.Fatalf("remove: %d\n%s", want.Code, want.Body)
	}
	if want.Body.Len() != 0 {
		t.Fatalf("a removal answered with a body: %q", want.Body)
	}
	for i := 0; i < 4; i++ {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if strings.Contains(file, "categories") {
			t.Fatalf("post %d kept an empty categories key:\n%s", i, file)
		}
		if !strings.Contains(file, "title: Post") {
			t.Fatalf("post %d lost more than its term:\n%s", i, file)
		}
	}
	// The items are still there: the same files hold the same bytes, and the term
	// that shared them is still the term it was.
	sameFiles(t, "the items kept", p.goRoot, p.rustRoot)
	sameTermRead(t, p, "tags", "Go")

	// A term that shares its items with another one goes alone.
	changeTerm(t, p, "remove one of two", http.MethodDelete, "tags", "Notes", "")
	file := string(readFile(t, fileOf(p.rustRoot, "content/posts/post-00")))
	if !strings.Contains(file, "tags: [Go]\n") {
		t.Fatalf("post 0 should keep Go alone:\n%s", file)
	}
}

// A term change is confirmed against a list of items, so it must not go on to
// change a list that is no longer the one that was shown.
func TestTheRustApiRefusesATermChangeAgainstAStaleRead(t *testing.T) {
	p := aPairFiledLikes(t,
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Notes]\n"},
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Go]\n"},
	)
	const edited = "01J8KQ2P3R4S5T6V7W8X9YZ002"

	// One item carrying the term is edited between the read and the change, so
	// the set the client was shown is no longer the set on disk.
	stale := readTermTag(t, p.fromGo, "tags", "Notes")
	retitle(t, p.fromGo, edited, "Edited meanwhile")
	retitle(t, p.fromRust, edited, "Edited meanwhile")
	sameFiles(t, "the same item edited", p.goRoot, p.rustRoot)
	before := contentFiles(t, p.rustRoot)

	want := termSend(t, p.fromGo, http.MethodPut, termPathOf("tags", "Notes"), `{"name":"Journal"}`, stale)
	got := termSend(t, p.fromRust, http.MethodPut, termPathOf("tags", "Notes"), `{"name":"Journal"}`, stale)
	sameTermAnswer(t, "a rename against a stale read", want, got)
	if want.Code != http.StatusConflict {
		t.Fatalf("a rename against a stale read = %d, want 409: %s", want.Code, want.Body)
	}
	if code := errorCode(t, want); code != "conflict" {
		t.Fatalf("code = %q, want conflict", code)
	}
	// The refusal carries the version the files now stand at, so a client can
	// send it back instead of reading the term again to find out what it is.
	if tag := want.Header().Get("ETag"); tag == "" || tag == stale {
		t.Fatalf("a stale refusal's ETag = %q, stale tag = %q", tag, stale)
	}
	// And nothing was written by the refusal, on either side.
	want = termSend(t, p.fromGo, http.MethodDelete, termPathOf("tags", "Notes"), "", stale)
	got = termSend(t, p.fromRust, http.MethodDelete, termPathOf("tags", "Notes"), "", stale)
	sameTermAnswer(t, "a removal against a stale read", want, got)
	if after := contentFiles(t, p.rustRoot); !mapsEqual(before, after) {
		t.Fatal("a refused term change still changed files")
	}

	// A change with no revision at all is told which header it forgot.
	for _, method := range []string{http.MethodPut, http.MethodDelete} {
		want = termSend(t, p.fromGo, method, termPathOf("tags", "Notes"), `{"name":"Journal"}`, "")
		got = termSend(t, p.fromRust, method, termPathOf("tags", "Notes"), `{"name":"Journal"}`, "")
		sameTermAnswer(t, method+" with no If-Match", want, got)
		if want.Code != http.StatusPreconditionRequired {
			t.Fatalf("%s with no If-Match = %d, want 428: %s", method, want.Code, want.Body)
		}
	}
}

// mapsEqual reports whether two sets of files hold the same bytes, so that a
// refusal can be shown to have changed nothing.
func mapsEqual(a, b map[string]string) bool {
	if len(a) != len(b) {
		return false
	}
	for key, want := range a {
		if got, ok := b[key]; !ok || got != want {
			return false
		}
	}
	return true
}

// errorCode is the code of a refusal, which is the part a client switches on.
func errorCode(t *testing.T, res *httptest.ResponseRecorder) string {
	t.Helper()
	var body struct {
		Error struct {
			Code string `json:"code"`
		} `json:"error"`
	}
	if err := json.Unmarshal(res.Body.Bytes(), &body); err != nil {
		t.Fatalf("the refusal is not an error body: %v\n%s", err, res.Body)
	}
	return body.Error.Code
}

// A term name has to be one the site can address, and a name that cannot be is
// refused rather than written: a file rewritten under a name with no page is a
// file the next read cannot open the term of.
func TestTheRustApiRefusesTermNamesAsTheGoSideDoes(t *testing.T) {
	p := aPairFiledLikes(t,
		[2]string{"published", "tags: [Go]\n"},
		[2]string{"published", "tags: [Go]\n"},
	)

	before := contentFiles(t, p.rustRoot)
	names := []string{
		// Nothing, and nothing but spaces.
		`{"name":""}`,
		`{"name":"   "}`,
		// The name it already has, however it is spelled: renaming a term to
		// the way it is already written is not a change.
		`{"name":"Go"}`,
		// A line break is a control character, and a name cannot hold one.
		"{\"name\":\"two\\nlines\"}",
		"{\"name\":\"two\\rlines\"}",
		// A dash and a slash: a name of punctuation has no address.
		`{"name":"-"}`,
		`{"name":" / -"}`,
	}
	for _, body := range names {
		goTag := readTermTag(t, p.fromGo, "tags", "Go")
		rustTag := readTermTag(t, p.fromRust, "tags", "Go")
		want := termSend(t, p.fromGo, http.MethodPut, termPathOf("tags", "Go"), body, goTag)
		got := termSend(t, p.fromRust, http.MethodPut, termPathOf("tags", "Go"), body, rustTag)
		sameTermAnswer(t, "rename to "+body, want, got)
		if want.Code != http.StatusBadRequest {
			t.Fatalf("renaming with %s = %d, want 400: %s", body, want.Code, want.Body)
		}
		// The refusal names the field a client corrects, and every one of them
		// is the same field.
		if code := errorCode(t, want); code != "invalid_request" {
			t.Fatalf("%s: code = %q", body, code)
		}
	}
	// The no-op rename is the one with its own sentence: the term list has it
	// under both spellings already, so writing it again would change nothing.
	noop := termSend(t, p.fromGo, http.MethodPut, termPathOf("tags", "Go"), `{"name":"Go"}`, readTermTag(t, p.fromGo, "tags", "Go"))
	if !strings.Contains(noop.Body.String(), `"field":"name"`) ||
		!strings.Contains(noop.Body.String(), "the term already has this name") {
		t.Fatalf("a no-op rename does not say why: %s", noop.Body)
	}
	if after := contentFiles(t, p.rustRoot); !mapsEqual(before, after) {
		t.Fatal("a refused rename still changed files")
	}

	// A different spelling of the same slug *is* a change: `go` is another way
	// of writing Go, and asking for it rewrites the files. What makes the case
	// above a refusal is that nothing would be different, not that the names
	// share a slug.
	changeTerm(t, p, "rename to another spelling", http.MethodPut, "tags", "Go", `{"name":"go"}`)
	for i := 0; i < 2; i++ {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if !strings.Contains(file, "tags: [go]\n") {
			t.Fatalf("post %d does not carry go:\n%s", i, file)
		}
	}

	// A body that is not a rename at all is refused in Go's words, because the
	// two implementations answer one API and a client reads the sentence.
	for _, body := range []string{
		`{"name":5}`,
		`{"name":true}`,
		`{"name":"a","href":"b"}`,
		`[]`,
		`"a"`,
		``,
	} {
		goTag := readTermTag(t, p.fromGo, "tags", "Go")
		rustTag := readTermTag(t, p.fromRust, "tags", "Go")
		want := termSend(t, p.fromGo, http.MethodPut, termPathOf("tags", "Go"), body, goTag)
		got := termSend(t, p.fromRust, http.MethodPut, termPathOf("tags", "Go"), body, rustTag)
		sameTermAnswer(t, "a rename body of "+body, want, got)
		if want.Code != http.StatusBadRequest {
			t.Fatalf("a body of %q = %d, want 400: %s", body, want.Code, want.Body)
		}
	}
}

// A term is free text, so it can hold a slash; the path has to keep it in one
// segment, and the term that comes back has to be the one that was written.
func TestTheRustApiKeepsATermWithASlashOneTerm(t *testing.T) {
	p := aPairFiledLikes(t,
		[2]string{"published", "tags: [Go]\n"},
		[2]string{"published", "tags: [go]\n"},
	)

	want := changeTerm(t, p, "rename to C/C++", http.MethodPut, "tags", "Go", `{"name":"C/C++"}`)
	if want.Code != http.StatusOK {
		t.Fatalf("rename: %d\n%s", want.Code, want.Body)
	}
	// The page it comes back at is the one it can be read at: a term is one
	// segment of a path however it is spelled.
	sameTermRead(t, p, "tags", "C/C++")
	// And it is not two terms: the site addresses it by its slug, which folds
	// the upper case and turns the slash into a dash.
	if !strings.Contains(want.Body.String(), `"url":"/tags/c-c++/"`) {
		t.Fatalf("C/C++ has no address of its own: %s", want.Body)
	}
	for i := 0; i < 2; i++ {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if !strings.Contains(file, "tags: [C/C++]\n") {
			t.Fatalf("post %d does not carry C/C++:\n%s", i, file)
		}
	}
}

// Go, go and GO share one page on the site, so the studio shows them as the one
// term the site does -- and renaming it writes that one name everywhere it was
// written.
func TestTheRustApiRenamesEverySpellingOfATerm(t *testing.T) {
	p := spelledPair(t)

	want := changeTerm(t, p, "rename to Golang", http.MethodPut, "tags", "go", `{"name":"Golang"}`)
	if want.Code != http.StatusOK {
		t.Fatalf("rename: %d\n%s", want.Code, want.Body)
	}
	if !strings.Contains(want.Body.String(), `"term":"Golang"`) ||
		!strings.Contains(want.Body.String(), `"count":4`) {
		t.Fatalf("Golang is not on four items: %s", want.Body)
	}
	for i, wanted := range []string{
		"tags: [Golang, Notes]",
		"tags: [Golang]",
		"tags: [Golang, Notes]",
		"tags: [Golang]",
	} {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if !strings.Contains(file, wanted+"\n") {
			t.Fatalf("post %d does not carry %s:\n%s", i, wanted, file)
		}
	}
	// The old spellings are no term now: every way of writing it was renamed.
	for _, spelling := range []string{"GO", "go"} {
		want = termSend(t, p.fromGo, http.MethodGet, termPathOf("tags", spelling), "", "")
		got := termSend(t, p.fromRust, http.MethodGet, termPathOf("tags", spelling), "", "")
		sameTermAnswer(t, "GET a spelling that was renamed away: "+spelling, want, got)
		if want.Code != http.StatusNotFound {
			t.Fatalf("%s is still a term: %d %s", spelling, want.Code, want.Body)
		}
	}
}

// Renaming a term to its own name writes it one way, and leaves the items that
// already write it so as they are -- which is how a tag written three ways
// becomes one.
func TestTheRustApiWritesATermOneWayAsTheGoSideDoes(t *testing.T) {
	p := spelledPair(t)

	want := changeTerm(t, p, "rename to its own name", http.MethodPut, "tags", "Go", `{"name":"Go"}`)
	if want.Code != http.StatusOK {
		t.Fatalf("rename: %d\n%s", want.Code, want.Body)
	}
	for i, wanted := range []string{
		"tags: [Go, Notes]",
		"tags: [Go]",
		"tags: [Go, Notes]",
		"tags: [Go]",
	} {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if !strings.Contains(file, wanted+"\n") {
			t.Fatalf("post %d does not carry %s:\n%s", i, wanted, file)
		}
	}
	// The two posts that already wrote Go were not rewritten: a rename that
	// touches every file would be a build for a change nobody made. Their
	// revisions are the ones they had.
	if tag := itemTag(t, p.fromRust, "01J8KQ2P3R4S5T6V7W8X9YZ003"); tag != itemTag(t, p.fromGo, "01J8KQ2P3R4S5T6V7W8X9YZ003") {
		t.Fatalf("the two sides disagree about an untouched item: %s", tag)
	}

	// And asking again, when every item writes it one way, is a refusal: there
	// is nothing left to change.
	want = changeTerm(t, p, "rename one way to that way", http.MethodPut, "tags", "go", `{"name":"Go"}`)
	if want.Code != http.StatusBadRequest {
		t.Fatalf("a no-op rename = %d, want 400: %s", want.Code, want.Body)
	}
	if !strings.Contains(want.Body.String(), "the term already has this name") {
		t.Fatalf("a no-op rename does not say why: %s", want.Body)
	}
}

// Merging writes the term merged into as it was asked for on every item the
// merge changes, however each item wrote it.
func TestTheRustApiMergesIntoASpellingAsTheGoSideDoes(t *testing.T) {
	p := spelledPair(t)

	want := changeTerm(t, p, "merge into another spelling", http.MethodPut, "tags", "Notes", `{"name":"go"}`)
	if want.Code != http.StatusOK {
		t.Fatalf("merge: %d\n%s", want.Code, want.Body)
	}
	// The merged term is named by the way most items now write it, which is the
	// name it was merged as: one item writes GO and Go and stays as it was.
	if !strings.Contains(want.Body.String(), `"term":"go"`) ||
		!strings.Contains(want.Body.String(), `"count":4`) {
		t.Fatalf("the merged term = %s", want.Body)
	}
	for i, wanted := range []string{
		"tags: [go]",
		"tags: [go]",
		"tags: [go]",
		"tags: [GO, Go]",
	} {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if !strings.Contains(file, wanted+"\n") {
			t.Fatalf("post %d does not carry %s:\n%s", i, wanted, file)
		}
	}
}

// A removal takes every way of writing the term, and leaves the items.
func TestTheRustApiRemovesEveryWayATermIsWritten(t *testing.T) {
	p := spelledPair(t)

	// Removing while the term is written three ways: the tag is gone from every
	// item, including the one that wrote it as GO on its own line.
	changeTerm(t, p, "remove every spelling", http.MethodDelete, "tags", "GO", "")
	for i := 0; i < 4; i++ {
		file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
		if strings.Contains(strings.ToLower(file), "go]") {
			t.Fatalf("post %d kept a way of writing Go:\n%s", i, file)
		}
	}
	for i := 0; i < 4; i++ {
		if i%2 == 0 {
			file := string(readFile(t, fileOf(p.rustRoot, fmt.Sprintf("content/posts/post-%02d", i))))
			if !strings.Contains(file, "tags: [Notes]\n") {
				t.Fatalf("post %d lost Notes:\n%s", i, file)
			}
		}
	}
	sameTermRead(t, p, "tags", "Notes")
}

// A change reaches the trash: a trashed item keeps its terms, so a term change
// that skipped it would come back the moment the item is restored.
func TestTheRustApiChangesATermInTheTrashAsTheGoSideDoes(t *testing.T) {
	p := aPairFiledLikes(t,
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Notes]\n"},
		[2]string{"published", "tags: [Go, Notes]\n"},
		[2]string{"published", "tags: [Go]\n"},
	)
	const id = "01J8KQ2P3R4S5T6V7W8X9YZ002"

	if rec := deleteItem(t, p.fromGo, id, itemTag(t, p.fromGo, id)); rec.Code != http.StatusNoContent {
		t.Fatalf("delete on the go side: %d %s", rec.Code, rec.Body)
	}
	if rec := deleteItem(t, p.fromRust, id, itemTag(t, p.fromRust, id)); rec.Code != http.StatusNoContent {
		t.Fatalf("delete on the rust side: %d %s", rec.Code, rec.Body)
	}
	sameFiles(t, "the same item trashed", p.goRoot, p.rustRoot)

	want := changeTerm(t, p, "rename a term in the trash", http.MethodPut, "tags", "Notes", `{"name":"Journal"}`)
	if want.Code != http.StatusOK {
		t.Fatalf("rename: %d\n%s", want.Code, want.Body)
	}
	// The trashed item carries the new name and stays trashed: the change wrote
	// it, and nothing brought it back.
	file := string(readFile(t, fileOf(p.rustRoot, "content/posts/post-02")))
	if !strings.Contains(file, "tags: [Go, Journal]") || !strings.Contains(file, "deleted_at") {
		t.Fatalf("the trashed post should carry the new name and stay trashed:\n%s", file)
	}
}

// A write is the question a read model cannot answer on its own: a term change
// is refused on a server that does not store what the studio sends, before it
// looks at a term or a taxonomy.
func TestTheRustApiRefusesATermChangeOnAReadOnlyServer(t *testing.T) {
	root := newProject(t, 2)
	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, method := range []string{http.MethodPut, http.MethodDelete} {
		want := termSend(t, fromGo, method, termPathOf("tags", "Go"), `{"name":"Golang"}`, "")
		got := termSend(t, fromRust, method, termPathOf("tags", "Go"), `{"name":"Golang"}`, "")
		sameTermAnswer(t, method+" on a read-only server", want, got)
		if want.Code != http.StatusMethodNotAllowed {
			t.Fatalf("%s on a read-only server = %d, want 405: %s", method, want.Code, want.Body)
		}
		if code := errorCode(t, want); code != "read_only" {
			t.Fatalf("%s: code = %q, want read_only", method, code)
		}
	}
}
