package web_test

import (
	"bufio"
	"context"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/web"
)

// The admin is what a user sees, so "the same UI" means the same bytes and the
// same routing rules, not the same Go code. Both servers are handed the same
// paths, and everything a browser can observe is compared: status, the cache and
// content-type headers, and the body itself.
//
// Both sides embed web/dist at compile time, so this is only meaningful on a
// build that has an admin; `make parity-web` stages a small one, builds both, and
// cleans up afterwards.
func TestTheRustServerServesTheSameAdmin(t *testing.T) {
	bin := os.Getenv("KITE_RUST_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_BIN=rust/target/debug/kite to compare servers")
	}
	if !web.Built() {
		t.Skip("this build carries no admin; run make parity-web")
	}

	base, stop := startRustServe(t, bin)
	defer stop()

	// The mount rules are the ones in internal/serve/server.go, written out here
	// so that what is compared is the admin and not which mux each side uses.
	mux := http.NewServeMux()
	mux.Handle(web.Path+"/", web.Handler())
	mux.Handle(web.Path, http.RedirectHandler(web.Path+"/", http.StatusMovedPermanently))

	for _, path := range []string{
		"/admin",
		"/admin/",
		"/admin/index.html",
		"/admin/assets/app-abc123.js",
		"/admin/assets/app-abc123.css",
		"/admin/favicon.svg",
		"/admin/robots.txt",
		// A client route: no file behind it, so index.html answers it.
		"/admin/posts/some-slug",
		"/admin/settings/content/types",
		// Looks like a file and is not there: a 404, not the page.
		"/admin/missing.js",
		"/admin/assets/missing.png",
	} {
		t.Run(strings.TrimPrefix(path, web.Path), func(t *testing.T) {
			want := byGo(mux, path)
			got := byRust(t, base+path)

			if want.Code != got.Code {
				t.Fatalf("status: go %d, rust %d", want.Code, got.Code)
			}
			if want.Code == http.StatusMovedPermanently {
				if goTo, rustTo := want.Header.Get("Location"), got.Header.Get("Location"); goTo != rustTo {
					t.Fatalf("Location: go %q, rust %q", goTo, rustTo)
				}
				return
			}
			for _, header := range []string{"Cache-Control", "Content-Type", "X-Content-Type-Options"} {
				if goValue, rustValue := want.Header.Get(header), got.Header.Get(header); goValue != rustValue {
					t.Fatalf("%s: go %q, rust %q", header, goValue, rustValue)
				}
			}
			if want.Body != got.Body {
				t.Fatalf("body differs\n  go:   %q\n  rust: %q", want.Body, got.Body)
			}
		})
	}
}

type served struct {
	Code   int
	Header http.Header
	Body   string
}

func byGo(mux http.Handler, path string) served {
	recorder := httptest.NewRecorder()
	mux.ServeHTTP(recorder, httptest.NewRequest(http.MethodGet, path, nil))
	return served{Code: recorder.Code, Header: recorder.Header(), Body: recorder.Body.String()}
}

func byRust(t *testing.T, url string) served {
	t.Helper()
	client := &http.Client{
		// A redirect is an answer to compare, not something to follow.
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
	response, err := client.Get(url)
	if err != nil {
		t.Fatalf("GET %s: %v", url, err)
	}
	defer func() { _ = response.Body.Close() }()

	body, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatalf("read %s: %v", url, err)
	}
	return served{Code: response.StatusCode, Header: response.Header, Body: string(body)}
}

// A build without the admin is the state a fresh clone is in, and the state CI
// builds in, so the answer it gives has to match too. It cannot be compared in
// the same run as the test above: both sides embed web/dist when they compile,
// so a binary either has an admin or does not.
func TestTheRustBinaryWithoutTheAdminSaysSoTheSameWay(t *testing.T) {
	bin := os.Getenv("KITE_RUST_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_BIN=rust/target/debug/kite to compare servers")
	}
	if web.Built() {
		t.Skip("this build carries an admin; run this without a web/dist")
	}

	base, stop := startRustServe(t, bin)
	defer stop()

	want := byGo(web.Handler(), web.Path+"/")
	got := byRust(t, base+web.Path+"/")

	if want.Code != got.Code {
		t.Fatalf("status: go %d, rust %d", want.Code, got.Code)
	}
	if goType, rustType := want.Header.Get("Content-Type"), got.Header.Get("Content-Type"); goType != rustType {
		t.Fatalf("Content-Type: go %q, rust %q", goType, rustType)
	}
	if want.Body != got.Body {
		t.Fatalf("body differs\n  go:   %q\n  rust: %q", want.Body, got.Body)
	}
}

var servingRE = regexp.MustCompile(`serving (http://\S+)`)

// startRustServe starts `kite serve --port 0` and waits for it to say which port
// it picked; a fixed sleep would either be slow or flaky.
//
// It is started inside a project, because it is a project server: asked to serve
// one that is not there, it says so and exits, and a test that started it
// anywhere would be comparing the admin against nothing.
func startRustServe(t *testing.T, bin string) (base string, stop func()) {
	t.Helper()

	dir := t.TempDir()
	project := "site:\n  title: Admin parity\n  baseURL: https://example.com\n"
	if err := os.WriteFile(filepath.Join(dir, "kite.yaml"), []byte(project), 0o644); err != nil {
		t.Fatal(err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	// `--admin` because the admin is what is being compared: since S54 the
	// studio's mount is a flag rather than the default, and a server started
	// without it answers `/admin/` with the site's own 404 page. The Go side is
	// hand-driven here with `Options{Admin: true}`, so the two have to be asked
	// the same way.
	cmd := exec.CommandContext(ctx, bin, "serve", "--port", "0", "--admin")
	cmd.Dir = dir
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		cancel()
		t.Fatal(err)
	}
	cmd.Stderr = io.Discard
	if err := cmd.Start(); err != nil {
		cancel()
		t.Fatal(err)
	}

	found := make(chan string, 1)
	go func() {
		scanner := bufio.NewScanner(stdout)
		for scanner.Scan() {
			if match := servingRE.FindStringSubmatch(scanner.Text()); match != nil {
				found <- match[1]
			}
			// Keep draining: a server blocked on a full pipe looks hung.
		}
	}()

	select {
	case base = <-found:
		return base, func() {
			cancel()
			_ = cmd.Wait()
		}
	case <-time.After(20 * time.Second):
		cancel()
		_ = cmd.Wait()
		t.Fatal("the Rust server never said which port it picked")
		return "", func() {}
	}
}
