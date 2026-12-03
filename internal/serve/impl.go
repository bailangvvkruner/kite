package serve

import (
	"bufio"
	"bytes"
	"context"
	"fmt"
	"log/slog"
	"net/url"
	"os"
	"os/exec"
	"strings"
	"sync"
	"time"
)

// ImplHandshake is what the Rust implementation prints once it is listening;
// the URL follows it on the same line.
//
// The child chooses its own port and says which one, rather than taking a port
// from this side. Two processes agreeing on a fixed port is a class of
// flakiness that passes alone and fails together; the port the operating system
// hands out is the only one nobody else holds.
const ImplHandshake = "serving "

// implStartTimeout bounds the wait for the child to say it is up.
const implStartTimeout = 30 * time.Second

// StartImpl runs the Rust implementation as a child process and returns the
// base URL to give to [api.Options.Upstream], with a stop function the caller
// defers.
//
// writable is whether this server was started to store what the studio sends,
// and the child is told so that its `/site` answer describes the same
// deployment this one does. A studio that saw a writable site turn read-only
// because a route moved would hide the editor from an author who is allowed to
// use it.
//
// admin is whether this server answers the API at all, and it is passed down
// for the same reason writable is: the child stands behind the door this
// server opens, so it has to serve the API whenever this one does. A child
// that does not answers every forwarded request with the site's own 404 page,
// which an operator reads as a page that is missing rather than as a flag that
// was never passed.
func StartImpl(ctx context.Context, bin, dir string, writable, admin bool, log *slog.Logger) (*url.URL, func(), error) {
	return StartImplOn(ctx, bin, dir, "127.0.0.1", writable, admin, log)
}

// StartImplOn is [StartImpl] with the address the child is asked to listen on.
//
// An implementation is answerable for the address it was given as well as for
// the project in it: whether the studio needs an account, and whether it may
// answer at all, are decided from where it can be reached. A test of that has
// to be able to start the child somewhere other than the loopback, and to know
// where to connect: the child says so, and an unspecified listening address is
// not a place to connect to.
func StartImplOn(ctx context.Context, bin, dir, addr string, writable, admin bool, log *slog.Logger) (*url.URL, func(), error) {
	if log == nil {
		log = slog.New(slog.DiscardHandler)
	}

	ctx, cancel := context.WithCancel(ctx)

	// `--live-reload=false` because the pages this child answers are not its own
	// to edit: the host is what a browser loads, and the child is here to answer
	// the API. A reload script in the child's pages would be a script nothing
	// broadcasts to, and it would put those pages through the path that appends
	// to a document rather than through the one that sends the built page as it
	// was written.
	cmd := exec.CommandContext(ctx, bin, "serve", "--addr", addr, "--port", "0",
		"--exit-with-stdin", "--omit-index", "--live-reload=false")
	if writable {
		cmd.Args = append(cmd.Args, "--write")
	}
	// The API this server routes is this child's to answer, so the door it
	// closes is the same one: without this flag the child answers every
	// forwarded request with the site's 404 page.
	if admin {
		cmd.Args = append(cmd.Args, "--admin")
	}
	// Started in the project, so that a handler reading files later reads the
	// ones the caller meant.
	cmd.Dir = dir

	// The other end of the pipe is held here for as long as this side runs, and
	// closed by the operating system if this side is killed. Either way the
	// child sees its input end and stops, which is the one signal that works on
	// every platform.
	reads, writes, err := os.Pipe()
	if err != nil {
		cancel()
		return nil, nil, fmt.Errorf("serve: starting %s: %w", bin, err)
	}
	cmd.Stdin = reads

	stdout, err := cmd.StdoutPipe()
	if err != nil {
		cancel()
		_ = reads.Close()
		_ = writes.Close()
		return nil, nil, fmt.Errorf("serve: starting %s: %w", bin, err)
	}
	// What the child writes to stderr is worth seeing as it happens: a panic in
	// it otherwise looks exactly like an endpoint that has not been ported.
	cmd.Stderr = &lineLog{log: log, from: "rust"}

	if err := cmd.Start(); err != nil {
		cancel()
		_ = reads.Close()
		_ = writes.Close()
		return nil, nil, fmt.Errorf("serve: starting %s: %w", bin, err)
	}
	// The child has its own copy of the reading end now.
	_ = reads.Close()

	stopInput := func() { _ = writes.Close() }

	// Waited for exactly once, by whichever side gets there first: the exit
	// below, or the stop function the caller was given.
	var (
		waitOnce sync.Once
		waitErr  error
	)
	exited := make(chan struct{})
	go func() {
		waitErr = cmd.Wait()
		close(exited)
	}()
	wait := func() error {
		waitOnce.Do(func() {
			stopInput()
			cancel()
			<-exited
		})
		return waitErr
	}

	address := make(chan string, 1)
	go func() {
		scanner := bufio.NewScanner(stdout)
		for scanner.Scan() {
			if url, found := strings.CutPrefix(scanner.Text(), ImplHandshake); found {
				select {
				case address <- strings.TrimSpace(url):
				default:
				}
			}
			// Reading continues past the handshake: a child blocked on a full
			// pipe stops answering, which is a hang nobody can diagnose.
		}
	}()

	stop := func() {
		// The exit this causes is the expected one, so it says nothing.
		_ = wait()
	}

	select {
	case said := <-address:
		base, err := url.Parse(said + "/api/v1")
		if err != nil {
			_ = wait()
			return nil, nil, fmt.Errorf("serve: %s said it was serving %q: %w", bin, said, err)
		}
		return base, stop, nil
	case <-exited:
		return nil, nil, fmt.Errorf("serve: %s stopped before it was listening: %w", bin, waitErr)
	case <-time.After(implStartTimeout):
		_ = wait()
		return nil, nil, fmt.Errorf("serve: %s did not say it was listening within %s", bin, implStartTimeout)
	case <-ctx.Done():
		_ = wait()
		return nil, nil, ctx.Err()
	}
}

// lineLog writes what a child process says to the log, one line at a time, so
// that its output is not spliced into this program's mid-line.
type lineLog struct {
	log  *slog.Logger
	from string
	rest []byte
}

func (w *lineLog) Write(p []byte) (int, error) {
	w.rest = append(w.rest, p...)
	for {
		i := bytes.IndexByte(w.rest, '\n')
		if i < 0 {
			return len(p), nil
		}
		line := strings.TrimRight(string(w.rest[:i]), "\r")
		w.rest = w.rest[i+1:]
		if line != "" {
			w.log.Info(line, "from", w.from)
		}
	}
}
