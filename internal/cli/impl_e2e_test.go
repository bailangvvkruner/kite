package cli

// The flag this file tests is the whole of "one route at a time": the Go server
// stays the thing a browser talks to and hands the API to a Rust binary it
// started itself. Two real processes, two real ports, compared as a client
// would see them.

import (
	"context"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

const implSite = `site:
  title: Impl
  baseURL: https://example.com
build:
  output: public
`

func TestTheRustApiIsServedByAChildProcess(t *testing.T) {
	goBin := os.Getenv("KITE_GO_BIN")
	rustBin := os.Getenv("KITE_RUST_BIN")
	if goBin == "" || rustBin == "" {
		t.Skip("KITE_GO_BIN and KITE_RUST_BIN must both be set; run `make parity`")
	}

	root := implProject(t)
	plain := startServe(t, goBin, root, nil)
	handed := startServe(t, goBin, root, []string{"--impl=rust", "--rust-bin=" + rustBin})

	for _, ask := range []struct{ method, path string }{
		{http.MethodGet, "/api/v1/nope"},
		{http.MethodPost, "/api/v1/site"},
		{http.MethodGet, "/api/v1/auth/login"},
	} {
		t.Run(ask.method+" "+ask.path, func(t *testing.T) {
			want := fetch(t, plain, ask.method, ask.path)
			got := fetch(t, handed, ask.method, ask.path)

			if want.status != got.status {
				t.Fatalf("status: without the flag %d, with it %d", want.status, got.status)
			}
			if want.header.Get("Content-Type") != got.header.Get("Content-Type") {
				t.Fatalf("Content-Type: without the flag %q, with it %q",
					want.header.Get("Content-Type"), got.header.Get("Content-Type"))
			}
			if want.body != got.body {
				t.Fatalf("body differs\n  without: %s\n  with:    %s", want.body, got.body)
			}
		})
	}

	// And a route that has moved is answered by the other program: the bytes
	// below can only come from it, which is what makes the comparison above
	// worth anything.
	//
	// The witness has to be a route that is still unported, which is a fact that
	// changes: `/api/v1/site` was this one until S14 answered it, and the test
	// then said the API had not been handed over while it had. A route's
	// porting makes its own witness stale, so the witness is the one the next
	// session is about rather than the one that was convenient.
	moved := fetch(t, handed, http.MethodPost, "/api/v1/site/pin")
	if moved.status != http.StatusNotImplemented {
		t.Fatalf("the api was not handed over: %d %s", moved.status, moved.body)
	}
	if want := "not ported yet: POST /api/v1/site/pin"; !strings.Contains(moved.body, want) {
		t.Fatalf("body does not name the request\n  want: %s\n  got:  %s", want, moved.body)
	}

	// The banner has to say it, or an operator looking at a working studio has
	// no way to know which implementation is answering it.
	if banner := handed.banner(); !strings.Contains(banner, "api answered by the rust implementation") {
		t.Errorf("the banner does not mention the handover:\n%s", banner)
	}
	if banner := plain.banner(); strings.Contains(banner, "rust") {
		t.Errorf("a plain server mentions rust:\n%s", banner)
	}
}

func TestWhoAnswersTheApiIsAChoiceBetweenTwo(t *testing.T) {
	for _, c := range []struct {
		impl, bin string
		upstream  bool
		complaint string
	}{
		{impl: "", upstream: false},
		{impl: "go", upstream: false},
		{impl: "rust", complaint: "--rust-bin"},
		{impl: "bogus", complaint: "neither go nor rust"},
		// A binary but no intention of using it is a mistyped flag, not a
		// request that should quietly do nothing.
		{impl: "go", bin: "C:/nope/kite.exe", complaint: "means nothing without"},
	} {
		t.Run(c.impl+"/"+c.bin, func(t *testing.T) {
			upstream, stop, err := implementation(context.Background(), c.impl, c.bin, t.TempDir(), false, false, quietLog())
			defer stop()

			if c.complaint != "" {
				if err == nil || !strings.Contains(err.Error(), c.complaint) {
					t.Fatalf("want a complaint about %q, got %v", c.complaint, err)
				}
				return
			}
			if err != nil {
				t.Fatalf("%q: %v", c.impl, err)
			}
			if (upstream != nil) != c.upstream {
				t.Fatalf("%q: upstream %v, want %v", c.impl, upstream, c.upstream)
			}
		})
	}
}

func implProject(t *testing.T) string {
	t.Helper()
	// Not t.TempDir: its removal runs before this test's servers are stopped,
	// and on Windows a directory a process still sits in cannot be removed. The
	// cleanup below is registered first, so it runs last, and it waits.
	root, err := os.MkdirTemp("", "kite-impl-")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		for range 50 {
			if err := os.RemoveAll(root); err == nil {
				return
			}
			time.Sleep(100 * time.Millisecond)
		}
		// A directory still held after five seconds means a child outlived its
		// owner, which is worth saying out loud and not worth failing over:
		// the temp directory is not what this test is about.
		t.Logf("a server still holds %s", root)
	})

	write := func(path, body string) {
		t.Helper()
		full := filepath.Join(root, path)
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(full, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("kite.yaml", implSite)
	write("content/pages/about.md",
		"---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ900\ntitle: About\nslug: about\nstatus: published\n---\n\nAbout this site.\n")
	return root
}

type server struct {
	base   string
	banner func() string
}

// startServe runs the Go binary as a server on a port picked here, because the
// banner of a server asked for port 0 shows the port it asked for and not the
// one it got.
func startServe(t *testing.T, bin, dir string, extra []string) server {
	t.Helper()

	port := freePort(t)
	args := append([]string{"serve", "--admin", "--port=" + port}, extra...)
	ctx, cancel := context.WithCancel(context.Background())
	cmd := exec.CommandContext(ctx, bin, args...)
	cmd.Dir = dir

	// Both streams, because the banner goes to one and the log to the other,
	// and a leftover half line is not worth a flaky test.
	var said syncedBuffer
	cmd.Stdout = &said
	cmd.Stderr = &said

	if err := cmd.Start(); err != nil {
		cancel()
		t.Fatal(err)
	}
	exited := make(chan struct{})
	go func() {
		_ = cmd.Wait()
		close(exited)
	}()
	t.Cleanup(func() {
		cancel()
		<-exited
	})

	base := "http://127.0.0.1:" + port
	for deadline := time.Now().Add(30 * time.Second); time.Now().Before(deadline); {
		select {
		case <-exited:
			t.Fatalf("the server stopped before answering:\n%s", said.String())
		default:
		}
		response, err := http.Get(base + "/api/v1/nope")
		if err == nil {
			_ = response.Body.Close()
			return server{base: base, banner: said.String}
		}
		time.Sleep(50 * time.Millisecond)
	}
	t.Fatalf("the server never answered on %s:\n%s", base, said.String())
	return server{}
}

// syncedBuffer is what a child process says, readable while it is still
// running.
type syncedBuffer struct {
	mu   sync.Mutex
	text strings.Builder
}

func (b *syncedBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.text.Write(p)
}

func (b *syncedBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.text.String()
}

func freePort(t *testing.T) string {
	t.Helper()
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = listener.Close() }()
	_, port, err := net.SplitHostPort(listener.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	return port
}

type reply struct {
	status int
	header http.Header
	body   string
}

// quietLog keeps a child's chatter out of the test's output unless it says
// something worth reading.
func quietLog() *slog.Logger {
	return slog.New(slog.NewTextHandler(io.Discard, nil))
}

func fetch(t *testing.T, srv server, method, path string) reply {
	t.Helper()
	request, err := http.NewRequest(method, srv.base+path, nil)
	if err != nil {
		t.Fatal(err)
	}
	response, err := http.DefaultClient.Do(request)
	if err != nil {
		t.Fatalf("%s %s: %v", method, path, err)
	}
	defer func() { _ = response.Body.Close() }()

	body, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}
	return reply{status: response.StatusCode, header: response.Header, body: string(body)}
}
