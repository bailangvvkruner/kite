package serve_test

// The second write to move is PUT /api/v1/contents/{id}.
//
// An update is a create's opposite: the file is already there, and what is
// compared is what the write did to it. So both implementations are started
// over the same project, the same edit is sent to each with the revision *that
// side* answered with, and both the answer and the bytes on disk are compared.
//
// What an update is *supposed* to differ in is drained before the comparison,
// exactly as a create's identity and instant are: the item's ULID, the moment
// it is written at, and the digest of the bytes. Everything else -- the keys the
// file keeps, the lines the edit rewrites, the sentence a refused edit is given
// -- has to match to the byte.

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/serve"
)

// fixtureFile is a post somebody wrote by hand rather than through the studio:
// a comment beside a value, the legacy draft flag, a summary that is read as the
// description, a bare timestamp in a field of its own, and an updated_at. A file
// a create writes has none of these, and an edit has to keep them.
const fixtureFile = `---
id: 01J8KQ2P3R4S5T6V7W8X9YZF00
title: Fixture
slug: fixture
status: draft
draft: true
summary: old words
description: html, not text
event: 2026-01-02T03:04:05Z
weight: 3
updated_at: 2026-01-02T03:04:05Z
tags: [Go, Notes]
categories: [Tech]
aliases: [/old/, /older/]
locale: zh-CN
extra: kept   # the author's note
---

Old body.
`

func seedFixture(t *testing.T, root string) {
	t.Helper()
	dir := filepath.Join(root, "content", "posts", "fixture")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "index.md"), []byte(fixtureFile), 0o644); err != nil {
		t.Fatal(err)
	}
}

// newPairLike is newPair with a chance to write the same file into both projects
// before either server opens them.
func newPairLike(t *testing.T, posts int, seed func(t *testing.T, root string)) *pair {
	t.Helper()
	p := &pair{goRoot: newProject(t, posts), rustRoot: newProject(t, posts)}
	if seed != nil {
		seed(t, p.goRoot)
		seed(t, p.rustRoot)
	}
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

// putItem sends one update the way the studio does: the item is the address, the
// revision it was loaded at travels as If-Match, and the body is the draft.
func putItem(t *testing.T, h http.Handler, id, revision, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPut, "/api/v1/contents/"+id, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	if revision != "" {
		req.Header.Set("If-Match", revision)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// createBoth posts one draft to both sides and hands back what each answered
// with, which is the identity and revision each side's edits are addressed to.
func createBoth(t *testing.T, p *pair, body string) (created, created) {
	t.Helper()
	want := postCreate(t, p.fromGo, body, "")
	got := postCreate(t, p.fromRust, body, "")
	if want.Code != got.Code {
		t.Fatalf("%s: status: go %d, rust %d\n  go:   %s\n  rust: %s",
			body, want.Code, got.Code, want.Body, got.Body)
	}
	if want.Code != http.StatusCreated {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	if a, b := want.Body.Len(), got.Body.Len(); a != b {
		t.Fatalf("%s: the answers are %d and %d bytes long\n  go:   %s\n  rust: %s",
			body, a, b, want.Body, got.Body)
	}
	if a, b := want.Body.String(), got.Body.String(); drained(a) != drained(b) {
		t.Fatalf("%s: body differs\n%s", body, differ(drained(a), drained(b)))
	}
	var fromGo, fromRust created
	if err := json.Unmarshal(want.Body.Bytes(), &fromGo); err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(got.Body.Bytes(), &fromRust); err != nil {
		t.Fatal(err)
	}
	// Each side first: what it answered with is what it wrote.
	checkCreated(t, "go", want, p.goRoot)
	checkCreated(t, "rust", got, p.rustRoot)
	return fromGo, fromRust
}

// editBoth sends one draft to both sides, each against its own item, and
// compares the answers, the files, and the identity of the file that was there
// before and is there after.
func editBoth(t *testing.T, p *pair, goItem, rustItem created, body string) (created, created) {
	t.Helper()
	want := putItem(t, p.fromGo, goItem.ID, `"`+goItem.Revision+`"`, body)
	got := putItem(t, p.fromRust, rustItem.ID, `"`+rustItem.Revision+`"`, body)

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
	if a, b := drained(want.Body.String()), drained(got.Body.String()); a != b {
		t.Fatalf("%s: body differs\n%s", body, differ(a, b))
	}
	if a, b := drained(want.Header().Get("ETag")), drained(got.Header().Get("ETag")); a != b {
		t.Fatalf("%s: ETag: go %q, rust %q", body, a, b)
	}
	if want.Code != http.StatusOK {
		return goItem, rustItem
	}

	fromGo := checkEdited(t, "go", want, p.goRoot, goItem)
	fromRust := checkEdited(t, "rust", got, p.rustRoot, rustItem)
	if fromGo.Slug != fromRust.Slug || fromGo.Kind != fromRust.Kind {
		t.Fatalf("%s: the item was not edited the same way: %+v, %+v", body, fromGo, fromRust)
	}

	goFile := drained(string(readFile(t, fileOf(p.goRoot, fromGo.Locator))))
	rustFile := drained(string(readFile(t, fileOf(p.rustRoot, fromRust.Locator))))
	if goFile != rustFile {
		t.Fatalf("%s: the files differ\n%s", body, differ(goFile, rustFile))
	}
	return fromGo, fromRust
}

// checkEdited holds one side's answer to the file that side just wrote.
func checkEdited(t *testing.T, side string, rec *httptest.ResponseRecorder, root string, before created) created {
	t.Helper()
	var out created
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("%s: the answer is not an item: %v\n%s", side, err, rec.Body)
	}
	// The store owns these three, and an edit may not move them.
	if out.ID != before.ID {
		t.Fatalf("%s: id = %q, was %q", side, out.ID, before.ID)
	}
	if out.Locator != before.Locator {
		t.Fatalf("%s: locator = %q, was %q", side, out.Locator, before.Locator)
	}
	if out.CreatedAt != before.CreatedAt {
		t.Fatalf("%s: created_at = %q, was %q", side, out.CreatedAt, before.CreatedAt)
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
	return out
}

// TestTheRustApiEditsAnItemItCreated is the round trip the studio makes: create,
// load, edit, edit again. Every draft below is the whole form -- an update
// replaces the item rather than patching it -- and each one is sent against the
// revision its own side answered with last.
func TestTheRustApiEditsAnItemItCreated(t *testing.T) {
	p := newPairLike(t, 1, nil)
	goItem, rustItem := createBoth(t, p, `{"kind":"post","title":"First","status":"draft","body":"One."}`)

	// A retitled post takes the slug of its new title and keeps its address.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Second title","status":"draft","body":"One."}`)
	if goItem.Slug != "second-title" || goItem.Locator != "content/posts/first" {
		t.Fatalf("slug = %q at %q, want the new title at the old address",
			goItem.Slug, goItem.Locator)
	}

	// Publishing adds the instant. The fraction reaches the file, and the answer
	// leaves it out: the read model keeps whole seconds, on both sides.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Second title","status":"published","body":"One.","published_at":"2026-01-02T03:04:05.120Z"}`)
	if got := goItem.Published; got != "2026-01-02T03:04:05Z" {
		t.Fatalf("published_at = %q", got)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		file := string(readFile(t, fileOf(root, goItem.Locator)))
		if !strings.Contains(file, "\npublished_at: 2026-01-02T03:04:05.12Z\n") {
			t.Fatalf("the fraction did not reach the file:\n%s", file)
		}
	}

	// Taxonomy terms, aliases and a locale are written in the type's order.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Second title","status":"published","body":"One.","published_at":"2026-01-02T03:04:05.12Z","taxonomies":{"tags":["Go","Notes"],"categories":["Tech"]},"aliases":["/a/","/b/"],"locale":"fr"}`)

	// A body written on Windows keeps its own line endings.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		"{\"title\":\"Second title\",\"status\":\"published\",\"body\":\"Two lines\\r\\nhere.\",\"published_at\":\"2026-01-02T03:04:05.12Z\",\"taxonomies\":{\"tags\":[\"Go\",\"Notes\"],\"categories\":[\"Tech\"]},\"aliases\":[\"/a/\",\"/b/\"],\"locale\":\"fr\"}")

	// A save that changes nothing costs nothing: the file is handed back to
	// itself, and neither the answer nor the bytes on disk may move.
	before := goItem
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		"{\"title\":\"Second title\",\"status\":\"published\",\"body\":\"Two lines\\r\\nhere.\",\"published_at\":\"2026-01-02T03:04:05.12Z\",\"taxonomies\":{\"tags\":[\"Go\",\"Notes\"],\"categories\":[\"Tech\"]},\"aliases\":[\"/a/\",\"/b/\"],\"locale\":\"fr\"}")
	if goItem.Revision != before.Revision {
		t.Fatalf("a save that changed nothing rewrote the file: %s, was %s",
			goItem.Revision, before.Revision)
	}

	// And the instant the answer gave back -- without the fraction the read model
	// never had -- replaces the one in the file. yaml.v3 writes a string that
	// spells a time without quotes, so the file cannot tell a date the draft kept
	// from one it changed: the Go side's typing shows up in the read model, not
	// in the bytes.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Second title","status":"published","body":"Two lines\nhere.","published_at":"2026-01-02T03:04:05Z","taxonomies":{"tags":["Go","Notes"],"categories":["Tech"]},"aliases":["/a/","/b/"],"locale":"fr"}`)
	file := string(readFile(t, fileOf(p.rustRoot, rustItem.Locator)))
	if !strings.Contains(file, "\npublished_at: 2026-01-02T03:04:05Z\n") {
		t.Fatalf("the instant was not written back:\n%s", file)
	}
}

// TestTheRustApiEditsAFileSomebodyElseWrote is the other half of the work: the
// file was written by hand, so it holds things a create would never write, and
// an edit has to leave them alone.
func TestTheRustApiEditsAFileSomebodyElseWrote(t *testing.T) {
	p := newPairLike(t, 1, seedFixture)
	goItem := getItem(t, p.fromGo, "01J8KQ2P3R4S5T6V7W8X9YZF00")
	rustItem := getItem(t, p.fromRust, "01J8KQ2P3R4S5T6V7W8X9YZF00")
	if a, b := goItem.Revision, rustItem.Revision; a != b {
		t.Fatalf("the two sides read the fixture differently: %s, %s", a, b)
	}

	// The whole form as the studio would send it: every field it shows, with the
	// bare timestamp in `event` sent back as the text it was read as. The file
	// keeps the comment, the ordering, and the timestamp's own spelling.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Fixture","slug":"fixture","status":"published","body":"New body.","meta":{"description":"a new description","event":"2026-01-02T03:04:05Z","weight":3,"extra":"kept"},"taxonomies":{"tags":["Go","Notes"],"categories":["Tech"]}}`)
	fromGo := string(readFile(t, fileOf(p.goRoot, goItem.Locator)))
	for _, want := range []string{
		"\nevent: 2026-01-02T03:04:05Z\n",
		"\nextra: kept   # the author's note\n",
		"\nweight: 3\n",
	} {
		if !strings.Contains(fromGo, want) {
			t.Fatalf("the file lost %q:\n%s", want, fromGo)
		}
	}
	if strings.Contains(fromGo, "\ndraft:") || strings.Contains(fromGo, "\nsummary:") {
		t.Fatalf("the legacy keys outlived the edit:\n%s", fromGo)
	}
	if !strings.Contains(fromGo, "\nupdated_at: 2026-") && !strings.Contains(fromGo, "\nupdated_at: 20") {
		t.Fatalf("the file that keeps an updated_at lost it:\n%s", fromGo)
	}
	// The moment the edit happened is the file's to keep: a file that has an
	// `updated_at` moves it, and one that does not must not grow the line. Both
	// sides stamp the moment they are asked, so the two files can only be
	// compared once the moment is drained -- each side is held to the clock here,
	// where the difference is still visible.
	stamped := stampOf(t, p.goRoot, goItem.Locator)
	if since := time.Since(stamped); since < 0 || since > 2*time.Minute {
		t.Fatalf("updated_at = %s, which is not when the edit happened", stamped)
	}
	if got := stampOf(t, p.rustRoot, rustItem.Locator); !got.Equal(stamped) {
		// Two requests, so two readings of the clock: a second is as close as
		// they can be held to each other without asking one process to lend
		// the other its time.
		if apart := got.Sub(stamped); apart > time.Second || apart < -time.Second {
			t.Fatalf("the rust side stamped %s where the go side stamped %s", got, stamped)
		}
	}

	// A date the draft changed is written as the string it now is: the type is
	// kept only while the text is.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Fixture","slug":"fixture","status":"published","body":"New body.","meta":{"description":"a new description","event":"2026-02-03T04:05:06Z","weight":3,"extra":"kept"},"taxonomies":{"tags":["Go","Notes"],"categories":["Tech"]}}`)

	// A field the form cleared takes its line out.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Fixture","slug":"fixture","status":"published","body":"New body.","meta":{"description":"a new description","event":"2026-02-03T04:05:06Z","weight":null,"extra":"kept"},"taxonomies":{"tags":["Go","Notes"],"categories":["Tech"]}}`)
	if strings.Contains(string(readFile(t, fileOf(p.goRoot, goItem.Locator))), "\nweight:") {
		t.Fatal("a cleared field is still in the file")
	}
}

// getItem reads one item the way the studio does, which is how an edit of a file
// nobody created here finds its revision.
// stampOf reads the moment a file records, as the file holds it rather than as
// an answer formats it: an answer is drawn from the index, where a moment is
// whole seconds, and the file is where the two implementations can be told apart.
func stampOf(t *testing.T, root, locator string) time.Time {
	t.Helper()
	file := string(readFile(t, fileOf(root, locator)))
	for _, line := range strings.Split(file, "\n") {
		text, ok := strings.CutPrefix(line, "updated_at: ")
		if !ok {
			continue
		}
		at, err := time.Parse(time.RFC3339, text)
		if err != nil {
			t.Fatalf("updated_at: %q: %v", text, err)
		}
		return at
	}
	t.Fatalf("no updated_at in\n%s", file)
	return time.Time{}
}

// getItem reads one item the way the studio does, which is how an edit of a file
// nobody created here finds its revision.
func getItem(t *testing.T, h http.Handler, id string) created {
	t.Helper()
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/api/v1/contents/"+id, nil))
	if rec.Code != http.StatusOK {
		t.Fatalf("GET %s: %d %s", id, rec.Code, rec.Body)
	}
	var out created
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	return out
}

// TestTheRustApiRefusesAnEditItCannotMake is every way an update is turned down,
// including the one that is the whole point of the header: an edit made against
// a version that has since been replaced, answered with the version that is
// there now.
func TestTheRustApiRefusesAnEditItCannotMake(t *testing.T) {
	p := newPairLike(t, 1, nil)
	goItem, rustItem := createBoth(t, p, `{"kind":"post","title":"Guarded","status":"draft","body":"Body."}`)
	staleGo, staleRust := goItem, rustItem

	// One edit lands, which is what makes the revision above stale.
	goItem, rustItem = editBoth(t, p,
		goItem, rustItem,
		`{"title":"Guarded","status":"draft","body":"Edited."}`)

	whole := `{"title":"Guarded","status":"draft","body":"Third."}`
	for _, c := range []struct {
		why      string
		id       func(created) string
		revision func(now, was created) string
		body     string
		status   int
		problem  string
	}{
		{"no revision", func(c created) string { return c.ID }, func(created, created) string { return "" }, whole, http.StatusPreconditionRequired, "revision this edit was made against"},
		{"a star", func(c created) string { return c.ID }, func(created, created) string { return "*" }, whole, http.StatusBadRequest, "* would overwrite whatever is there"},
		{"a stale revision", func(c created) string { return c.ID }, func(_, was created) string { return `"` + was.Revision + `"` }, whole, http.StatusConflict, "this item changed since it was loaded"},
		{"a kind that is not the item's", func(c created) string { return c.ID }, func(now, _ created) string { return `"` + now.Revision + `"` }, `{"kind":"page","title":"Guarded","status":"draft","body":"Third."}`, http.StatusBadRequest, "an update cannot change the kind"},
		{"an item that is not there", func(created) string { return "01J8KQ2P3R4S5T6V7W8X9YZ999" }, func(now, _ created) string { return `"` + now.Revision + `"` }, whole, http.StatusNotFound, "content: not found: 01J8KQ2P3R4S5T6V7W8X9YZ999"},
		{"a status that is not one", func(c created) string { return c.ID }, func(now, _ created) string { return `"` + now.Revision + `"` }, `{"title":"Guarded","status":"bogus","body":"Third."}`, http.StatusBadRequest, `unknown status "bogus"`},
	} {
		t.Run(c.why, func(t *testing.T) {
			// The stale revision is each side's own: the two files differ in
			// their identity, so their digests do too.
			want := putItem(t, p.fromGo, c.id(goItem), c.revision(goItem, staleGo), c.body)
			got := putItem(t, p.fromRust, c.id(rustItem), c.revision(rustItem, staleRust), c.body)
			if want.Code != c.status {
				t.Fatalf("status = %d, want %d: %s", want.Code, c.status, want.Body)
			}
			sameRefusal(t, c.problem, want, got)
		})
	}

	// A refused edit wrote nothing: the file is still the one the last good edit
	// left, which is what the answer's revision still names.
	if got := getItem(t, p.fromGo, goItem.ID); got.Revision != goItem.Revision {
		t.Fatalf("a refused edit changed the file: %s, was %s", got.Revision, goItem.Revision)
	}
}

// sameRefusal compares two refusals and holds the Go side to saying what was
// wrong, so that a pair of identically empty answers cannot pass for agreement.
func sameRefusal(t *testing.T, problem string, want, got *httptest.ResponseRecorder) {
	t.Helper()
	if want.Code != got.Code {
		t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s", want.Code, got.Code, want.Body, got.Body)
	}
	if a, b := drained(want.Body.String()), drained(got.Body.String()); a != b {
		t.Fatalf("body differs\n%s", differ(a, b))
	}
	if a, b := want.Header().Get("ETag"), got.Header().Get("ETag"); drained(a) != drained(b) {
		t.Fatalf("ETag: go %q, rust %q", a, b)
	}
	if m := refusalOf(t, want); !strings.Contains(m.Message, problem) {
		t.Fatalf("the refusal does not say %q: %s", problem, want.Body)
	}
	if want.Code < 400 {
		t.Fatalf("status = %d, which is not a refusal", want.Code)
	}
}
