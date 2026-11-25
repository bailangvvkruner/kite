package serve_test

// What a build copies rather than renders: a project's own `static/` tree, a
// page bundle's files beside it, a theme's `static/` and `assets/`, and the two
// ways a server may send any of them -- compressed when the asking takes it,
// and as a part of the file when a range asks for one.
//
// The promise is the same as the pages': a browser cannot tell which server it
// is talking to. That means the bytes, the status, and every header that says
// what the bytes are, including the one that says they are compressed.

import (
	"bytes"
	"compress/gzip"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/andybalholm/brotli"
	"github.com/klauspost/compress/zstd"

	"github.com/kite-plus/kite/internal/serve"
)

// gzipReader reads a body sent as gzip back into the file it carries.
func gzipReader(body []byte) ([]byte, error) {
	reader, err := gzip.NewReader(bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	defer reader.Close()
	return io.ReadAll(reader)
}

// fill writes a file under the project, making the directories it needs.
func fill(t *testing.T, root, name, body string) string {
	t.Helper()
	path := filepath.Join(root, filepath.FromSlash(name))
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
	return path
}

// A compression is applied only where it is worth applying: a file of prose is
// sent smaller, and a picture is sent as it is whatever the asking takes.
func TestTheRustServerCompressesAFileAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	wordy := strings.Repeat("a stylesheet is a file a build copies\n", 60)
	fill(t, root, "static/style.css", wordy)
	fill(t, root, "static/favicon.png", "\x89PNG\r\n\x1a\n"+wordy)
	fill(t, root, "static/tiny.css", "small { color: red }\n")

	handler := newServer(t, root, serve.Options{}).Handler()
	api := rustImpl(t, root)
	origin := origin(t, api)

	for _, path := range []string{"/style.css", "/favicon.png", "/tiny.css"} {
		for _, accept := range []string{"", "gzip", "br", "zstd", "gzip, deflate, br, zstd"} {
			sameCopied(t, path, accept, handler, origin)
		}
	}
}

// A range asks for a part of a file, and the answer says which part. Asked for
// the whole of one, the answer is the file; asked for more than it has, the
// answer says so in Go's words.
func TestTheRustServerAnswersARangeAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	wordy := strings.Repeat("a file a build copies, read in parts\n", 40)
	fill(t, root, "static/long.txt", wordy)

	handler := newServer(t, root, serve.Options{}).Handler()
	api := rustImpl(t, root)
	origin := origin(t, api)

	for _, rangeHeader := range []string{
		"bytes=0-9",
		"bytes=10-",
		"bytes=-20",
		"bytes=0-0",
		"bytes=999999-",
		"bytes=x-y",
		"bytes=5-1",
	} {
		// A range is asked for without a compression: a part of a compressed
		// file is not a compressed file, so there is nothing to read it back as
		// and nothing about the two compressions to compare. The formats are
		// compared where they are whole, in the test above.
		sameCopiedRange(t, rangeHeader, "", handler, origin)
	}
}

// A page bundle's own files are published beside its page, at the address the
// page went to -- not at the path they are stored under. And the project's own
// `static/` wins over a theme's file of the same name.
func TestTheRustServerServesABundlesOwnFilesAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	fill(t, root, "content/posts/with-photo/index.md",
		"---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ951\ntitle: With a photo\nslug: with-photo\n"+
			"publishedAt: 2026-01-02T03:04:05Z\ndraft: false\n---\n\ntext\n")
	fill(t, root, "content/posts/with-photo/photo.svg", "<svg><!-- a photo --></svg>")
	fill(t, root, "static/robots.txt", "User-agent: *\n")

	handler := newServer(t, root, serve.Options{}).Handler()
	api := rustImpl(t, root)
	origin := origin(t, api)

	for _, path := range []string{
		"/posts/with-photo/photo.svg",
		"/robots.txt",
		"/nothing/here.txt",
	} {
		sameCopied(t, path, "", handler, origin)
	}
}

// A path that walks out of the project is not a path the project has, and both
// sides say so by not serving a file.
func TestTheRustServerServesNoFileOutsideTheProject(t *testing.T) {
	root := newProject(t, 1)
	fill(t, root, "static/img/x.svg", "<svg/>")

	handler := newServer(t, root, serve.Options{}).Handler()
	api := rustImpl(t, root)
	origin := origin(t, api)

	for _, path := range []string{
		"/../kite.yaml",
		"/..%2fkite.yaml",
		"/static/../../kite.yaml",
		// These two name a file the project does have, by a path that is not
		// the file's own; neither may walk out of the project.
		"/img/../img/x.svg",
		"/img/./x.svg",
		"/img//x.svg",
	} {
		// The promise is that the project's own files do not leak through a path
		// that climbs out of it -- not that both sides refuse the same way, which
		// they do not: Go's mux cleans `..` before the handler sees it and answers
		// a redirect, and this server sees what was sent.
		asked := httptest.NewRequest(http.MethodGet, path, nil)
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, asked)
		if rec.Code == http.StatusOK && strings.Contains(rec.Body.String(), "baseURL") {
			t.Errorf("%s escaped the project root", path)
		}
		status, _, body := fetchRust(t, origin, path, "GET", nil)
		if status == http.StatusOK && strings.Contains(string(body), "baseURL") {
			t.Errorf("%s escaped the project root in the child", path)
		}
	}
}

// A file is asked for again with the date it was given, and the answer is that
// nothing has changed.
func TestTheRustServerAnswersAConditionalAskAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 1)
	fill(t, root, "static/notes.txt", "a note about the site\n")

	handler := newServer(t, root, serve.Options{}).Handler()
	api := rustImpl(t, root)
	origin := origin(t, api)

	// The date has to be the file's own, and both sides read the same file: ask
	// the Go side for it, then ask both with what it said.
	asked := httptest.NewRequest(http.MethodGet, "/notes.txt", nil)
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, asked)
	stamp := rec.Header().Get("Last-Modified")
	if stamp == "" {
		t.Fatalf("no Last-Modified: %v", rec.Header())
	}

	for name, headers := range map[string]map[string]string{
		"the same date":      {"If-Modified-Since": stamp},
		"an earlier date":    {"If-Modified-Since": "Mon, 01 Jan 2001 00:00:00 GMT"},
		"a name it lacks":    {"If-None-Match": `"not-this-one"`},
		"the date if unruly": {"If-Unmodified-Since": "Mon, 01 Jan 2001 00:00:00 GMT"},
		"a range kept":       {"Range": "bytes=0-3", "If-Range": stamp},
		"a range dropped":    {"Range": "bytes=0-3", "If-Range": "Mon, 01 Jan 2001 00:00:00 GMT"},
	} {
		t.Run(name, func(t *testing.T) {
			sameCopiedAsking(t, "/notes.txt", headers, handler, origin)
		})
	}
}

// sameCopied insists both servers answer one file the same way, with nothing
// said about what it will take.
func sameCopied(t *testing.T, path, accept string, handler http.Handler, origin string) {
	t.Helper()
	headers := map[string]string{}
	if accept != "" {
		headers["Accept-Encoding"] = accept
	}
	sameCopiedAsking(t, path, headers, handler, origin)
}

// sameCopiedRange asks for a part of one file, with nothing said about what it
// will take unless told.
func sameCopiedRange(t *testing.T, rangeHeader, accept string, handler http.Handler, origin string) {
	t.Helper()
	headers := map[string]string{"Range": rangeHeader}
	if accept != "" {
		headers["Accept-Encoding"] = accept
	}
	sameCopiedAsking(t, "/long.txt", headers, handler, origin)
}

// sameCopiedAsking is one file, two servers, and the headers a cache acts on.
//
// The bytes are compared after being read through the compression the answer
// names, because that is what a browser does with them: two compressions of one
// file are both correct even when they differ, and it is the file that was
// promised. Line endings are not a promise either (D172).
func sameCopiedAsking(t *testing.T, path string, headers map[string]string,
	handler http.Handler, origin string) {
	t.Helper()

	asked := httptest.NewRequest(http.MethodGet, path, nil)
	for name, value := range headers {
		asked.Header.Set(name, value)
	}
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, asked)

	status, given, body := fetchRust(t, origin, path, "GET", headers)
	if status != rec.Code {
		t.Fatalf("%s %v: the child answered %d, the Go side %d", path, headers, status, rec.Code)
	}
	for _, name := range []string{
		"Content-Type",
		"Cache-Control",
		"Content-Range",
		"Accept-Ranges",
		"Content-Encoding",
		"Last-Modified",
		"Vary",
	} {
		if got, want := given.Get(name), rec.Header().Get(name); got != want {
			t.Errorf("%s %v: %s is %q, want %q", path, headers, name, got, want)
		}
	}

	// A compressed answer is compared as the file it carries: the codecs are
	// two implementations of one format, and both are right even when they
	// disagree about a byte.
	want := rec.Body.Bytes()
	got := body
	if encoding := rec.Header().Get("Content-Encoding"); encoding != "" {
		want = decompressed(t, want, encoding)
		got = decompressed(t, got, given.Get("Content-Encoding"))
	}
	got = bytes.ReplaceAll(got, []byte("\r\n"), []byte("\n"))
	want = bytes.ReplaceAll(want, []byte("\r\n"), []byte("\n"))
	if !bytes.Equal(got, want) {
		t.Errorf("%s %v: the files differ (%d bytes against %d): %s", path, headers,
			len(got), len(want), apart(got, want))
	}
}

// decompressed reads a body back through the compression it was sent as.
func decompressed(t *testing.T, body []byte, encoding string) []byte {
	t.Helper()
	switch encoding {
	case "":
		return body
	case "gzip":
		reader, err := gzipReader(body)
		if err != nil {
			t.Fatalf("read a gzip answer: %v", err)
		}
		return reader
	case "br":
		reader := brotli.NewReader(bytes.NewReader(body))
		got, err := io.ReadAll(reader)
		if err != nil {
			t.Fatalf("read a br answer: %v", err)
		}
		return got
	case "zstd":
		reader, err := zstd.NewReader(bytes.NewReader(body))
		if err != nil {
			t.Fatalf("read a zstd answer: %v", err)
		}
		defer reader.Close()
		got, err := io.ReadAll(reader)
		if err != nil {
			t.Fatalf("read a zstd answer: %v", err)
		}
		return got
	default:
		t.Fatalf("a compression this test does not read: %q", encoding)
		return nil
	}
}
