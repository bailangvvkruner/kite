package serve_test

import (
	"bytes"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// A build finishes by writing the feed and the sitemap, and a server promises
// those same files: `internal/serve/serve_test.go` holds the side that compares
// a build's `public/` with what the server answers, file by file.
//
// What is compared here is the other side of that promise, between the two
// implementations: the child plans the site itself and writes the XML through
// its own hooks, so agreeing byte for byte means the plan, the item order, the
// escaping and the element shape all agree, not just that both put an `<rss>` at
// the top of a file.
func TestTheRustServerServesTheFeedAndTheSitemapAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 7)
	// A stale static file of the same name. A build writes the feed last, over
	// whatever the theme left there, so a server has to answer with the feed.
	writeFile(t, root, "static/rss.xml", "<rss>stale</rss>\n")

	// A feed names the build that wrote it, and the Go side is told which build
	// that is before its site is opened: the generator is read once, when the
	// site opens.
	alignTheBuilds(t)
	handler := newServer(t, root, serve.Options{}).Handler()
	origin := origin(t, rustImpl(t, root))

	for _, path := range []string{"/rss.xml", "/sitemap.xml", "/rss.xml/", "/sitemap.xml/"} {
		_, body := sameFile(t, handler, origin, path, http.MethodGet, nil)
		if !bytes.Contains(body, []byte("<rss ")) && !bytes.Contains(body, []byte("<urlset ")) {
			t.Fatalf("%s answered neither a feed nor a sitemap: %s", path, body)
		}
		if bytes.Contains(body, []byte("stale")) {
			t.Fatalf("%s answered the static file of that name instead of the feed", path)
		}
	}

	// A range of a file whose modification time is not known is still a range:
	// readers that resume a download do it, and the pixels of a page's bytes do
	// not change because a caller asked for the first hundred.
	_, whole := sameFile(t, handler, origin, "/rss.xml", http.MethodGet, nil)
	status, part := sameFile(t, handler, origin, "/rss.xml", http.MethodGet,
		map[string]string{"Range": "bytes=0-99"})
	if status != http.StatusPartialContent {
		t.Fatalf("a ranged request answered %d, want 206", status)
	}
	if !bytes.Equal(part, whole[:100]) {
		t.Fatalf("the first hundred bytes do not begin the feed")
	}

	// A range that names no byte of the file is refused, with the size said so
	// a reader can ask again for what is there.
	status, body := sameFile(t, handler, origin, "/rss.xml", http.MethodGet,
		map[string]string{"Range": "bytes=99999999-"})
	if status != http.StatusRequestedRangeNotSatisfiable {
		t.Fatalf("a range past the end answered %d, want 416: %s", status, body)
	}

	// A reader asking what is there before it asks for it: the length is the
	// file's, and no bytes of it are sent.
	status, head := sameFile(t, handler, origin, "/sitemap.xml", http.MethodHead, nil)
	if status != http.StatusOK || len(head) != 0 {
		t.Fatalf("HEAD answered %d with %d bytes", status, len(head))
	}
}

// A project hosted under a path answers its feed under that path, and not at
// the root: the two sites share a host with everything else the author keeps
// there.
func TestTheRustServerServesTheFeedUnderTheSitesPath(t *testing.T) {
	root := newProjectAt(t, 3, "https://example.github.io/blog/")
	// A feed names the build that wrote it, and the Go side is told which build
	// that is before its site is opened: the generator is read once, when the
	// site opens.
	alignTheBuilds(t)
	handler := newServer(t, root, serve.Options{}).Handler()
	origin := origin(t, rustImpl(t, root))

	for _, path := range []string{"/blog/rss.xml", "/blog/sitemap.xml"} {
		_, body := sameFile(t, handler, origin, path, http.MethodGet, nil)
		if !bytes.Contains(body, []byte("https://example.github.io/blog/")) {
			t.Fatalf("%s does not name the site's own address: %s", path, body)
		}
	}
}

// Turning the feed and the sitemap off leaves the site without them, and the
// names they would have taken free for the theme's own static files.
func TestTheRustServerHasNoFeedWhenTheProjectDoesNot(t *testing.T) {
	root := newProject(t, 1)
	writeFile(t, root, "kite.yaml", strings.Replace(config, "  pageSize: 3\n",
		"  pageSize: 3\n  feed: false\n  sitemap: false\n", 1))
	// A feed names the build that wrote it, and the Go side is told which build
	// that is before its site is opened: the generator is read once, when the
	// site opens.
	alignTheBuilds(t)
	handler := newServer(t, root, serve.Options{}).Handler()
	origin := origin(t, rustImpl(t, root))

	for _, path := range []string{"/rss.xml", "/sitemap.xml"} {
		status, body := sameFile(t, handler, origin, path, http.MethodGet, nil)
		if status != http.StatusNotFound {
			t.Fatalf("%s answered %d although the project writes no such file", path, status)
		}
		if bytes.Contains(body, []byte("<rss ")) {
			t.Fatalf("%s answered a feed the project turned off", path)
		}
	}
}

// origin is where a child serves the site, which is the address it reports with
// the API's own path taken off it.
func origin(t *testing.T, api *url.URL) string {
	t.Helper()
	site := *api
	site.Path = ""
	site.RawPath = ""
	site.RawQuery = ""
	return strings.TrimSuffix(site.String(), "/")
}

// sameFile answers one path from the Go server and from the child, and insists
// they agree: the status, the bytes, and the headers that say what the bytes
// are, which is what a cache and a reader act on.
func sameFile(t *testing.T, handler http.Handler, origin, path, method string,
	headers map[string]string) (int, []byte) {
	t.Helper()

	asked := httptest.NewRequest(method, path, nil)
	for name, value := range headers {
		asked.Header.Set(name, value)
	}
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, asked)

	status, given, body := fetchRust(t, origin, path, method, headers)
	want := rec.Body.Bytes()
	if rec.Header().Get("Content-Type") == "text/html; charset=utf-8" {
		// Line endings are not a promise (D172): a theme keeps whatever its
		// files have, and both sides are asked to say the same page.
		body = bytes.ReplaceAll(body, []byte("\r\n"), []byte("\n"))
		want = bytes.ReplaceAll(want, []byte("\r\n"), []byte("\n"))
	}
	if status != rec.Code {
		t.Errorf("%s: the child answered %d, the Go side %d", path, status, rec.Code)
	}
	if !bytes.Equal(body, want) {
		t.Errorf("%s: the answers differ (%d bytes against %d): %s", path,
			len(body), len(want), apart(body, want))
	}
	for _, name := range []string{
		"Content-Type", "Cache-Control", "Content-Range", "Accept-Ranges", "Last-Modified",
	} {
		if got, expect := given.Get(name), rec.Header().Get(name); got != expect {
			t.Errorf("%s: %s is %q, want %q (%v against %v)", path, name,
				got, expect, given, rec.Header())
		}
	}
	return status, body
}

// fetchRust asks the child for one path, the way a browser would.
func fetchRust(t *testing.T, origin, path, method string, headers map[string]string) (int, http.Header, []byte) {
	t.Helper()
	asked, err := http.NewRequest(method, origin+path, nil)
	if err != nil {
		t.Fatalf("ask for %s: %v", path, err)
	}
	for name, value := range headers {
		asked.Header.Set(name, value)
	}
	answer, err := http.DefaultClient.Do(asked)
	if err != nil {
		t.Fatalf("ask the child for %s: %v", path, err)
	}
	defer answer.Body.Close()
	body, err := io.ReadAll(answer.Body)
	if err != nil {
		t.Fatalf("read %s from the child: %v", path, err)
	}
	return answer.StatusCode, answer.Header, body
}

// apart is where two answers begin to differ, said in the words of a person
// reading the test output.
func apart(got, want []byte) string {
	for at := range min(len(got), len(want)) {
		if got[at] != want[at] {
			from := max(0, at-40)
			return fmt.Sprintf("at byte %d: child ...%s... Go ...%s...", at,
				near(got[from:]), near(want[from:]))
		}
	}
	return "one is a beginning of the other"
}

// near is a slice readable on one line of a test's output.
func near(body []byte) string {
	if len(body) > 80 {
		body = body[:80]
	}
	return string(body)
}
