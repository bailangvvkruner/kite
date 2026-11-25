package serve_test

// The trash: DELETE /api/v1/contents/{id} and POST /api/v1/contents/{id}/restore.
//
// Neither removes anything. A delete writes one line into the front matter and
// a restore takes it out again, so what is compared is the file: everything the
// author put there -- the comment beside a value, the legacy flag, the summary,
// the timestamps -- has to survive a trip through the trash and back. The
// moment the trash was entered is the one value two runs cannot share, and it is
// drained exactly as a create's instant is.

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// trunkTag is the revision of the fixture file as it stands on one side: an
// item's revision is the digest of its own bytes, not of the project's config.
func trunkTag(t *testing.T, root string) string {
	t.Helper()
	sum := sha256.Sum256(readFile(t, fileOf(root, "content/posts/fixture")))
	return `"sha256:` + hex.EncodeToString(sum[:]) + `"`
}

// deleteItem sends one delete the way the studio does.
func deleteItem(t *testing.T, h http.Handler, id, revision string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodDelete, "/api/v1/contents/"+id, nil)
	if revision != "" {
		req.Header.Set("If-Match", revision)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// restoreItem asks for a deleted item back.
func restoreItem(t *testing.T, h http.Handler, id, revision string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/contents/"+id+"/restore", nil)
	if revision != "" {
		req.Header.Set("If-Match", revision)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// trashBoth sends the same change to both sides and compares what each answered
// and what each one's file became.
func trashBoth(t *testing.T, p *pair, id, goTag, rustTag string, restore bool) (*httptest.ResponseRecorder, *httptest.ResponseRecorder) {
	t.Helper()
	var want, got *httptest.ResponseRecorder
	if restore {
		want = restoreItem(t, p.fromGo, id, goTag)
		got = restoreItem(t, p.fromRust, id, rustTag)
	} else {
		want = deleteItem(t, p.fromGo, id, goTag)
		got = deleteItem(t, p.fromRust, id, rustTag)
	}

	if want.Code != got.Code {
		t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s",
			want.Code, got.Code, want.Body, got.Body)
	}
	if a, b := drained(want.Body.String()), drained(got.Body.String()); a != b {
		t.Fatalf("body differs\n%s", differ(a, b))
	}
	if a, b := drained(want.Header().Get("ETag")), drained(got.Header().Get("ETag")); a != b {
		t.Fatalf("ETag: go %q, rust %q", a, b)
	}

	goFile := drained(string(readFile(t, fileOf(p.goRoot, "content/posts/fixture"))))
	rustFile := drained(string(readFile(t, fileOf(p.rustRoot, "content/posts/fixture"))))
	if goFile != rustFile {
		t.Fatalf("the files differ\n%s", differ(goFile, rustFile))
	}
	return want, got
}

// TestTheRustApiKeepsATrashedItemInItsFile is the round trip the studio makes
// when somebody changes their mind: delete, look at it, put it back.
func TestTheRustApiKeepsATrashedItemInItsFile(t *testing.T) {
	p := newPairLike(t, 1, seedFixture)
	const id = "01J8KQ2P3R4S5T6V7W8X9YZF00"

	// A delete answers with nothing at all, and the file keeps everything the
	// author wrote -- including the comment, the legacy draft flag and the
	// summary that is read as the description.
	want, _ := trashBoth(t, p, id, trunkTag(t, p.goRoot), trunkTag(t, p.rustRoot), false)
	if want.Code != http.StatusNoContent {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusNoContent, want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		file := string(readFile(t, fileOf(root, "content/posts/fixture")))
		for _, keep := range []string{
			"extra: kept   # the author's note\n",
			"summary: old words\n",
			"id: 01J8KQ2P3R4S5T6V7W8X9YZF00\n",
		} {
			if !strings.Contains(file, keep) {
				t.Fatalf("%s lost %q:\n%s", root, keep, file)
			}
		}
		if !strings.Contains(file, "deleted_at: ") {
			t.Fatalf("%s did not record the deletion:\n%s", root, file)
		}
	}

	// The item is still there to be read, with the moment it went in.
	for _, side := range []struct {
		name string
		h    http.Handler
	}{{"go", p.fromGo}, {"rust", p.fromRust}} {
		out := getItem(t, side.h, id)
		if out.Deleted == "" {
			t.Fatalf("%s: the item does not say it is in the trash: %+v", side.name, out)
		}
	}

	// A restore takes the line out and answers the item as it now stands.
	tagAgain := func(root string) string { return trunkTag(t, root) }
	want, got := trashBoth(t, p, id, tagAgain(p.goRoot), tagAgain(p.rustRoot), true)
	if want.Code != http.StatusOK {
		t.Fatalf("restore: status = %d, want %d: %s", want.Code, http.StatusOK, want.Body)
	}
	var fromGo, fromRust created
	if err := json.Unmarshal(want.Body.Bytes(), &fromGo); err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(got.Body.Bytes(), &fromRust); err != nil {
		t.Fatal(err)
	}
	for _, side := range []struct {
		name string
		item created
	}{{"go", fromGo}, {"rust", fromRust}} {
		if side.item.Deleted != "" {
			t.Fatalf("%s: a restored item still says it is in the trash: %s", side.name, want.Body)
		}
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		file := string(readFile(t, fileOf(root, "content/posts/fixture")))
		if strings.Contains(file, "deleted_at") {
			t.Fatalf("%s kept the line after a restore:\n%s", root, file)
		}
		if !strings.Contains(file, "extra: kept   # the author's note\n") {
			t.Fatalf("%s lost the comment on the way back:\n%s", root, file)
		}
	}
}

// TestTheRustApiRefusesATrashThatMakesNoSense compares the refusals too: a
// second delete, a restore of something that was never deleted, a revision that
// is no longer the file's, and a request with no revision at all.
func TestTheRustApiRefusesATrashThatMakesNoSense(t *testing.T) {
	p := newPairLike(t, 1, seedFixture)
	const id = "01J8KQ2P3R4S5T6V7W8X9YZF00"
	// The revision before the trash is entered, kept for the stale case below:
	// after the delete the file holds a different digest.
	stale := trunkTag(t, p.goRoot)

	// Restoring what was never deleted.
	want, got := trashBoth(t, p, id, trunkTag(t, p.goRoot), trunkTag(t, p.rustRoot), true)
	if want.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
	}
	if body := want.Body.String(); !strings.Contains(body, "is not deleted") {
		t.Fatalf("the refusal does not say why: %s", body)
	}
	if a, b := drained(want.Body.String()), drained(got.Body.String()); a != b {
		t.Fatalf("body differs\n%s", differ(a, b))
	}

	// Deleting it for real, then deleting it again.
	if rec, _ := trashBoth(t, p, id, trunkTag(t, p.goRoot), trunkTag(t, p.rustRoot), false); rec.Code != http.StatusNoContent {
		t.Fatalf("delete: %d %s", rec.Code, rec.Body)
	}
	tagAgain := func(root string) string { return trunkTag(t, root) }
	want, got = trashBoth(t, p, id, tagAgain(p.goRoot), tagAgain(p.rustRoot), false)
	if want.Code != http.StatusBadRequest {
		t.Fatalf("second delete: status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
	}
	if body := want.Body.String(); !strings.Contains(body, "is already deleted") {
		t.Fatalf("the refusal does not say why: %s", body)
	}
	if a, b := drained(want.Body.String()), drained(got.Body.String()); a != b {
		t.Fatalf("body differs\n%s", differ(a, b))
	}

	// A revision from before the delete is stale now, and the answer says what
	// the file holds instead.
	want = deleteItem(t, p.fromGo, id, stale)
	got = deleteItem(t, p.fromRust, id, stale)
	if want.Code != http.StatusConflict || got.Code != http.StatusConflict {
		t.Fatalf("stale: go %d, rust %d\n  go:   %s\n  rust: %s", want.Code, got.Code, want.Body, got.Body)
	}
	if a, b := drained(want.Body.String()), drained(got.Body.String()); a != b {
		t.Fatalf("stale body differs\n%s", differ(a, b))
	}
	if a, b := drained(want.Header().Get("ETag")), drained(got.Header().Get("ETag")); a != b {
		t.Fatalf("stale ETag: go %q, rust %q", a, b)
	}

	// No revision at all: the header is mandatory, for a delete as for an edit.
	want = deleteItem(t, p.fromGo, id, "")
	got = deleteItem(t, p.fromRust, id, "")
	if want.Code != http.StatusPreconditionRequired || got.Code != http.StatusPreconditionRequired {
		t.Fatalf("no revision: go %d, rust %d\n  go:   %s\n  rust: %s",
			want.Code, got.Code, want.Body, got.Body)
	}
	if a, b := want.Body.String(), got.Body.String(); a != b {
		t.Fatalf("no revision body differs\n%s", differ(a, b))
	}
}
