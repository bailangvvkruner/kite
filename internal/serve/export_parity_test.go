package serve_test

import (
	"archive/zip"
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// An export is the whole site, built as it is published and handed over as an
// archive. Two things about it are worth comparing between the implementations:
// what the archive holds, file for file, and what a site that will not build is
// told.
//
// What is *not* compared is the archive's own bytes. A deflate stream is each
// side's own compressor, the order and mode fields were compared once by hand,
// and the archive's name carries a clock that is frozen on one side and real on
// the other. The Go side's own test makes the same choice for the same reason:
// it compares what the archive holds with what a build writes, entry by entry.

// exportName is what a Content-Disposition calls the archive: where the site
// lives, and the minute it was taken in.
var exportName = regexp.MustCompile(`^example\.com-\d{8}-\d{4}\.zip$`)

// exportedFrom asks one server to export the site and unpacks what it answered.
// The response is returned either way, so that a refusal can be compared too.
func exportedFrom(t *testing.T, h http.Handler) (map[string][]byte, *http.Response) {
	t.Helper()
	rec := call(t, h, http.MethodPost, "/api/v1/export", nil)
	if rec.Code != http.StatusOK {
		return nil, rec.Result()
	}
	files, err := unpackExport(rec.Body.Bytes())
	if err != nil {
		t.Fatalf("the export is not a zip archive: %v", err)
	}
	return files, rec.Result()
}

// unpackExport reads an archive into the files it holds.
func unpackExport(data []byte) (map[string][]byte, error) {
	zr, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		return nil, err
	}
	files := make(map[string][]byte, len(zr.File))
	for _, f := range zr.File {
		r, err := f.Open()
		if err != nil {
			return nil, err
		}
		entry, err := io.ReadAll(r)
		_ = r.Close()
		if err != nil {
			return nil, err
		}
		files[f.Name] = entry
	}
	return files, nil
}

// aDraftBesideThePosts adds the draft a studio shows and a build never writes.
func aDraftBesideThePosts(t *testing.T, root string) {
	t.Helper()
	dir := filepath.Join(root, "content", "posts", "hidden")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	body := "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ950\ntitle: Hidden\nslug: hidden\nstatus: draft\n---\n\nsecret\n"
	if err := os.WriteFile(filepath.Join(dir, "index.md"), []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
}

// TestTheRustExportIsTheSiteABuildWrites: both servers answer an export of one
// project with the same archive, file for file -- and neither carries the draft
// the project holds.
func TestTheRustExportIsTheSiteABuildWrites(t *testing.T) {
	p := newPairLike(t, 3, aDraftBesideThePosts)

	fromGo, goResponse := exportedFrom(t, p.fromGo)
	if fromGo == nil {
		t.Fatalf("go: status = %d", goResponse.StatusCode)
	}
	fromRust, rustResponse := exportedFrom(t, p.fromRust)
	if fromRust == nil {
		t.Fatalf("rust: status = %d", rustResponse.StatusCode)
	}

	for _, header := range []string{"Content-Type", "Cache-Control"} {
		if a, b := goResponse.Header.Get(header), rustResponse.Header.Get(header); a != b {
			t.Errorf("%s: go %q, rust %q", header, a, b)
		}
	}
	// The name says which site and when, and the two servers do not share a
	// clock: what has to agree is the site's name, the shape of the stamp, and
	// that the answer is an attachment at all.
	for what, header := range map[string]string{
		"go":   goResponse.Header.Get("Content-Disposition"),
		"rust": rustResponse.Header.Get("Content-Disposition"),
	} {
		value := strings.TrimPrefix(header, "attachment; filename=")
		if value == header || !exportName.MatchString(value) {
			t.Errorf("%s: Content-Disposition = %q, want an attachment named example.com-<when>.zip", what, header)
		}
	}

	if len(fromGo) == 0 {
		t.Fatal("the export of a site with pages is empty")
	}
	if len(fromGo) != len(fromRust) {
		t.Fatalf("the archives hold %d and %d files", len(fromGo), len(fromRust))
	}
	for name, want := range fromGo {
		got, ok := fromRust[name]
		if !ok {
			t.Errorf("%s is in go's archive and not in rust's", name)
			continue
		}
		if !bytes.Equal(got, want) {
			t.Errorf("%s differs between the two archives:\n  go:   %s\n  rust: %s", name, want, got)
		}
	}
	for name := range fromRust {
		if _, ok := fromGo[name]; !ok {
			t.Errorf("%s is in rust's archive and not in go's", name)
		}
	}
	// A draft is a page a build never writes, so no archive of this site holds
	// it, whether or not the server that made the archive was showing it.
	for name := range fromGo {
		if strings.Contains(name, "hidden") {
			t.Errorf("go exported the draft: %s", name)
		}
	}
}

// TestTheRustExportRefusesASiteThatWillNotBuild: a project the index refuses is
// not exported, and the author is told which file, in the same bytes.
func TestTheRustExportRefusesASiteThatWillNotBuild(t *testing.T) {
	seed := func(t *testing.T, root string) {
		// A second file claiming post-00's id: the index keeps one and refuses
		// the other, and a build will not publish a site missing a post.
		twin := filepath.Join(root, "content", "posts", "twin")
		if err := os.MkdirAll(twin, 0o755); err != nil {
			t.Fatal(err)
		}
		body := "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ000\ntitle: Twin\nslug: twin\nstatus: published\n---\n\nbody\n"
		if err := os.WriteFile(filepath.Join(twin, "index.md"), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	p := newPairLike(t, 2, seed)

	want := call(t, p.fromGo, http.MethodPost, "/api/v1/export", nil)
	if want.Code != http.StatusConflict {
		t.Fatalf("go: status = %d, want 409\nbody: %s", want.Code, want.Body)
	}
	got := call(t, p.fromRust, http.MethodPost, "/api/v1/export", nil)
	sameRecorded(t, "POST /api/v1/export", want, got)

	var refusal struct {
		Error struct{ Code, Message string } `json:"error"`
	}
	if err := json.Unmarshal(got.Body.Bytes(), &refusal); err != nil {
		t.Fatal(err)
	}
	if refusal.Error.Code != "build_failed" ||
		!strings.Contains(refusal.Error.Message, "content/posts/twin/index.md") {
		t.Errorf("refusal = %+v, want build_failed naming the file", refusal.Error)
	}
}

// TestTheRustExportNeedsNoWriteFlag: an export writes nothing to the project, so
// a server started to look at one can still hand it over.
func TestTheRustExportNeedsNoWriteFlag(t *testing.T) {
	root := newProject(t, 1)
	handler := newServer(t, root, serve.Options{Admin: true, APIUpstream: rustImpl(t, root)}).Handler()

	files, response := exportedFrom(t, handler)
	if files == nil {
		t.Fatalf("status = %d, want 200", response.StatusCode)
	}
	if _, ok := files["index.html"]; !ok {
		names := make([]string, 0, len(files))
		for name := range files {
			names = append(names, name)
		}
		t.Errorf("the archive holds no index.html: %v", names)
	}
}
