package serve_test

// GET /api/v1/openapi.json: the description of this API.
//
// It is the one answer that is a document about every other answer, so it is
// compared whole: both sides serve the same bytes, and the asset this side
// serves is the Go side's own document -- derived there from the wire types,
// and kept here rather than generated twice.
//
// Two things can go wrong that a byte comparison alone would not catch, and
// each has its own test: a document that describes an endpoint this side does
// not answer, and one that has fallen behind the wire types after a field was
// added. The first is what `internal/api/openapi_test.go` proves on the Go side
// and what the Rust side's own unit test proves of the table it answers; the
// second is why the asset is compared against a freshly generated document
// rather than only against an answer.

import (
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/api"
)

func TestTheRustApiDescribesItselfAsTheGoSideDoes(t *testing.T) {
	p := newPairLike(t, 1, nil)
	theSameBuild(t, p)

	want := call(t, p.fromGo, http.MethodGet, "/api/v1"+api.OpenAPIPath, nil)
	got := call(t, p.fromRust, http.MethodGet, "/api/v1"+api.OpenAPIPath, nil)
	if want.Code != http.StatusOK || got.Code != http.StatusOK {
		t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s",
			want.Code, got.Code, want.Body, got.Body)
	}
	for _, headerName := range []string{"Content-Type", "Cache-Control"} {
		if a, b := want.Header().Get(headerName), got.Header().Get(headerName); a != b {
			t.Fatalf("%s: go %q, rust %q", headerName, a, b)
		}
	}
	// Both answers are 90 KB of one line; a difference is shown as the bytes
	// around it rather than as two documents a reader would have to diff.
	if a, b := want.Body.String(), got.Body.String(); a != b {
		n := min(len(a), len(b))
		at := 0
		for at < n && a[at] == b[at] {
			at++
		}
		from := max(0, at-60)
		t.Fatalf("the descriptions differ at byte %d of %d and %d\n  go:   ...%s\n  rust: ...%s",
			at, len(a), len(b), sliceAround(a, from, at+60), sliceAround(b, from, at+60))
	}
}

func sliceAround(text string, from, to int) string {
	if from > len(text) {
		from = len(text)
	}
	if to > len(text) {
		to = len(text)
	}
	return text[from:to]
}

// The asset is the Go side's document, not a copy somebody edited: it is
// compared with what the Go side generates today, so a wire type that gained a
// field, or a route that was added, fails here instead of reaching a client.
func TestTheOpenAPIAssetIsTheDocumentTheGoSideGenerates(t *testing.T) {
	fresh, err := api.Document()
	if err != nil {
		t.Fatalf("generate the description: %v", err)
	}

	asset := filepath.Join("..", "..", "rust", "crates", "kite-cli", "assets", "openapi.json")
	data, err := os.ReadFile(asset)
	if err != nil {
		t.Fatalf("read %s: %v", asset, err)
	}
	// The asset carries a marker where the version goes: this side's version is
	// compiled in, and the document is served with it filled in.
	const marker = `"version":"@VERSION@"`
	const theirs = `"version":"dev"`
	if count := strings.Count(string(data), marker); count != 1 {
		t.Fatalf("the asset carries %d version markers, want one", count)
	}
	withDev := strings.Replace(string(data), marker, theirs, 1)

	// The Go side writes the pretty form for this comparison; the served answer
	// is its one line. Both are JSON, so they are compared decoded and then
	// re-encoded without indentation: what matters is the document, not the
	// layout a helper happens to use.
	var want, have any
	if err := json.Unmarshal(fresh, &want); err != nil {
		t.Fatalf("decode the generated description: %v", err)
	}
	if err := json.Unmarshal([]byte(withDev), &have); err != nil {
		t.Fatalf("decode the asset: %v", err)
	}
	if !sameJSON(want, have) {
		t.Fatalf("the asset is not the document the Go side generates: regenerate it from %s",
			"the go server's /api/v1/openapi.json")
	}
}

// sameJSON compares two decoded documents: two maps are compared by their keys
// and values, two lists by their elements, and a number by its text, which is
// what a client reading the document sees.
func sameJSON(a, b any) bool {
	switch x := a.(type) {
	case map[string]any:
		y, ok := b.(map[string]any)
		if !ok || len(x) != len(y) {
			return false
		}
		for key, value := range x {
			other, present := y[key]
			if !present || !sameJSON(value, other) {
				return false
			}
		}
		return true
	case []any:
		y, ok := b.([]any)
		if !ok || len(x) != len(y) {
			return false
		}
		for i := range x {
			if !sameJSON(x[i], y[i]) {
				return false
			}
		}
		return true
	default:
		return a == b
	}
}
