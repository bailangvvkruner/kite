package cli

// `serve --addr` is the flag whose two spellings drifted, and nothing caught it
// because every existing test drove the Rust binary with `--port`.
//
// The Go side's spelling is `host:port` in one string. That is what
// `docs/reference.md` documents, what the container entrypoint passes, and what
// the Go server passes to the Rust binary when it hands it the API. The Rust
// spelling has been a bare host with `--port` beside it. Against the Go spelling
// the Rust binary used to fail outright: it treated `0.0.0.0:1717` as a
// hostname, asked the resolver for it, got "no such host", and exited. A
// container built from this branch would have started and died in a loop, and it
// was only found because this branch needed an image that starts.
//
// So this file pins two different things, and keeps them apart on purpose:
//
//   - For the spellings both binaries accept, the same command line has to
//     start a server on the same address, and the answer has to be the same. A
//     unit test of the Rust parser would not have caught the original bug,
//     because the Rust parser was self-consistently wrong; the argument has to
//     reach the socket.
//
//   - For the spelling only the Rust binary accepts, the difference is asserted
//     rather than smoothed over. Rust now takes a bare host as well as
//     `host:port`; Go refuses a bare host. That is a superset, it is deliberate,
//     and a parity test that pretended otherwise would be a false statement
//     about two binaries that do not in fact agree. The superset does not run
//     the other way -- there is no Go command line the Rust binary refuses --
//     which is what makes retiring Go safe for the documented command line.

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"net/http"
	"os/exec"
	"regexp"
	"strings"
	"testing"
	"time"
)

// servingAddress is the address a started server says it is at.
//
// The two binaries print it differently -- Go opens a small block of lines with
// an indented address, Rust prints one line led by `serving` -- and that
// difference is older than this file and is not what is under test here. What
// both lines carry is the address a client should dial, which is what this
// extracts. Leading whitespace is part of the difference rather than of the
// address.
var servingAddress = regexp.MustCompile(`(?m)^\s*(?:serving\s+)?http://(\S+)$`)

// sharedAddressCases are command lines both binaries are expected to accept.
func sharedAddressCases() [][]string {
	return [][]string{
		// The container's line, and the documented one. `0.0.0.0` is what
		// makes this the interesting case: it is the spelling that used to
		// fail, and it is also the one that decides the server is reachable
		// from elsewhere, which changes what it answers.
		{"serve", "--admin", "--write", "--addr", "0.0.0.0:%s"},
		// A loopback address with its port inside it: the plainest form of
		// the Go spelling, and the one the Go server hands the Rust binary.
		{"serve", "--admin", "--write", "--addr", "127.0.0.1:%s"},
		// Both spellings at once. Go takes the port out of `--addr` and never
		// reads `--port`; anything else is a server on a port nobody asked
		// for. `--port 1` is deliberately one nothing could bind.
		{"serve", "--admin", "--write", "--addr", "127.0.0.1:%s", "--port", "1"},
	}
}

// TestTheSameAddressStartsBothServers is the parity check for `--addr`.
//
// The two binaries run one after the other on the same port, not side by side:
// the address each one names is then the same string, and the comparison is
// about the flag rather than about which process got which port.
func TestTheSameAddressStartsBothServers(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	for i, spelling := range sharedAddressCases() {
		spelling := spelling
		t.Run(fmt.Sprintf("case %d", i), func(t *testing.T) {
			// One port for both binaries, so that the address each one
			// names is the same string and the comparison is about the
			// flag rather than about which process got which port.
			aargs := expandPorts(t, spelling)
			goOut := serveOnce(t, goBin, aargs)
			rustOut := serveOnce(t, rustBin, aargs)

			if goOut.address != rustOut.address {
				t.Errorf("the address differs\n--- go ---\n%s\n--- rust ---\n%s", goOut.address, rustOut.address)
			}
			// And the server answers there. The address is not enough: a
			// process can print a line and then fail to bind.
			if goOut.status != rustOut.status {
				t.Errorf("GET / answered %d against go and %d against rust", goOut.status, rustOut.status)
			}
			// The site, not the refusal: both were made by `init` before
			// being served, so both have something to show and a status of
			// something other than 200 would mean the two agree about the
			// wrong thing.
			if goOut.status != http.StatusOK {
				t.Errorf("go answered %d, so the two are agreeing about the wrong thing", goOut.status)
			}
		})
	}
}

// TestABareHostIsTheRustSuperset is the difference, stated as a difference.
//
// `--addr 127.0.0.1` with `--port` beside it is how the Rust binary has always
// spelled this, and it still works. The Go binary refuses it, so this is not
// parity and is not asserted as parity: it asserts that exactly one of the two
// accepts it, and which one. If the Rust binary ever stopped accepting it, every
// script written against it would break; if the Go binary started, this test
// would say so and the superset note above would be wrong.
func TestABareHostIsTheRustSuperset(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	port := freePort(t)
	args := []string{"serve", "--admin", "--write", "--addr", "127.0.0.1", "--port", port}

	// Each binary makes its own site: `init` refuses a directory that already
	// has one, which is right, and which makes a shared directory unusable
	// here.
	goDir, rustDir := t.TempDir(), t.TempDir()
	initProject(t, goBin, goDir)
	initProject(t, rustBin, rustDir)

	goOut := runInProject(t, goBin, goDir, args...)
	if goOut.exit == 0 {
		t.Errorf("the Go binary now accepts a bare --addr, so the Rust superset has closed:\n%s%s", goOut.stdout, goOut.stderr)
	}
	if !strings.Contains(goOut.stderr, "missing port in address") {
		t.Errorf("the Go binary refuses a bare --addr for some other reason than a missing port:\n%s", goOut.stderr)
	}

	// The Rust binary serves it, at the port that was asked for, in the site
	// that was just made.
	if rustOut := serveIn(t, rustBin, rustDir, args); rustOut.status != http.StatusOK {
		t.Errorf("the Rust binary no longer serves a bare --addr: %d", rustOut.status)
	}
}

// TestTheRefusalOfAServiceNamePortIsWhereTheTwoDiffer pins the one place the
// two binaries do not agree about `--addr`, and it is not the place S73
// thought.
//
// The string `127.0.0.1:http` splits cleanly -- `net.SplitHostPort` says so,
// and so does the Rust parser -- but `http` is not a number. Go hands it to
// `net.Listen`, which resolves it as a *service name*: `http` is port 80. On a
// machine where 80 is free, Go therefore binds it and serves, printing
// `listening addr=http://127.0.0.1:80`, and exits zero when asked to stop. On a
// machine where 80 is taken it fails to bind and exits non-zero with a message
// about the socket, saying nothing about `--addr`.
//
// The Rust binary refuses the string before a resolver is asked, because
// reading `127.0.0.1:http` as a bare hostname is how it used to sit in the
// resolver for minutes instead of complaining. That is the bug this test was
// written for, and a test that only waited for a non-zero exit would have been
// no better than the pause it was testing: the deadline below is what turns
// "it never answered" into a failure.
//
// So the assertion is deliberately one-sided and says what each binary does,
// rather than pretending they match:
//
//   - rust must refuse, within the deadline, and name the flag and its value;
//   - go may refuse *or* bind port 80. Either is Go being Go, and this test
//     would be flaky against a fixed expectation on a machine whose port 80 is
//     free -- which is exactly how it failed the first time it was run with a
//     child that had no deadline.
func TestTheRefusalOfAServiceNamePortIsWhereTheTwoDiffer(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	goDir, rustDir := t.TempDir(), t.TempDir()
	initProject(t, goBin, goDir)
	initProject(t, rustBin, rustDir)

	// Every call is bounded, so a binary that binds port 80 is stopped rather
	// than left holding it: the stray server from the first run made the second
	// run pass for the wrong reason, because a second bind fails at once.
	run := func(name, bin, dir string) (result, error) {
		t.Helper()
		type outcome struct {
			out result
			err error
		}
		done := make(chan outcome, 1)
		go func() {
			out, err := runInProjectErr(bin, dir, "serve", "--addr", "127.0.0.1:http")
			done <- outcome{out: out, err: err}
		}()
		select {
		case got := <-done:
			t.Logf("%s said: %s", name, strings.TrimSpace(got.out.stdout+got.out.stderr))
			return got.out, got.err
		case <-time.After(25 * time.Second):
			t.Fatalf("%s did not answer about `--addr 127.0.0.1:http` within 25s; it is waiting rather than answering", name)
			return result{}, nil
		}
	}

	// rust: a refusal, and one that names what it refused.
	out, err := run("rust", rustBin, rustDir)
	if err != nil {
		t.Fatalf("rust %v: %v", rustBin, err)
	}
	if out.exit == 0 {
		t.Fatalf("rust accepted `--addr 127.0.0.1:http`:\n%s%s", out.stdout, out.stderr)
	}
	said := out.stdout + out.stderr
	if !strings.Contains(said, "--addr") || !strings.Contains(said, "127.0.0.1:http") {
		t.Errorf("rust did not say which flag and value it refused:\n%s", said)
	}

	// go: either outcome, recorded rather than enforced.
	out, err = run("go", goBin, goDir)
	if err != nil {
		t.Fatalf("go %v: %v", goBin, err)
	}
	said = out.stdout + out.stderr
	if out.exit == 0 {
		// It bound port 80. Nothing to assert beyond that it really said so,
		// because the port is not ours to assume.
		if !strings.Contains(said, ":80") {
			t.Errorf("go exited 0 and did not say it had bound port 80:\n%s", said)
		}
		t.Logf("go resolved `http` as a service name and bound port 80; rust refused it. The difference is real and is not being smoothed over.")
	} else if strings.Contains(said, "--addr") {
		t.Logf("go refused `--addr 127.0.0.1:http` by naming the flag")
	} else {
		t.Logf("go refused by way of the socket, without naming the flag")
	}
}


// runInProjectErr is runInProject for a caller that wants to decide what a
// failure means, rather than have the test end on the spot. It is a separate
// function instead of a flag so that the common case stays the simple one.
//
// It is bounded, and the bound actually reaches the server. `exec.CommandContext`
// kills the process it started and nothing else; a `kite serve` that has bound a
// port is not that process by the time it matters, so killing the parent left a
// live server holding both the port and the site's index.db -- the next run then
// passed for the wrong reason (a second bind fails at once) and the TempDir
// cleanup failed on an open handle. `--addr 127.0.0.1:http` is what makes this
// reachable: on a machine with a free port 80, Go resolves `http` as a service
// name and binds it instead of refusing. Hence a process group, killed as a
// group.
func runInProjectErr(bin, dir string, args ...string) (result, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()

	var stdout, stderr bytes.Buffer
	cmd := exec.CommandContext(ctx, bin, args...)
	cmd.Dir = dir
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	ownProcessGroup(cmd)

	exit := 0
	err := cmd.Run()
	killGroup(cmd)
	if err != nil {
		var exitErr *exec.ExitError
		if !errors.As(err, &exitErr) {
			return result{}, fmt.Errorf("running %s %v in %s: %w", bin, args, dir, err)
		}
		exit = exitErr.ExitCode()
	}
	return result{stdout: stdout.String(), stderr: stderr.String(), exit: exit}, nil
}

// served is what one run of one binary taught us.
type served struct {
	address string
	status  int
}

// serveOnce starts a binary in a site it makes itself, then asks it for the
// site. The arguments are already expanded, so that two calls can be given the
// same address.
func serveOnce(t *testing.T, bin string, args []string) served {
	t.Helper()

	dir := t.TempDir()
	// The site is made by the binary under test rather than written by the
	// test, so that both sides agree about what a project is before either
	// one serves it.
	initProject(t, bin, dir)
	return serveIn(t, bin, dir, args)
}

// initProject makes a site with the binary that will serve it.
func initProject(t *testing.T, bin, dir string) {
	t.Helper()
	out := runInProject(t, bin, dir, "init", "--yes", "--workflow=false", ".")
	if out.exit != 0 {
		t.Fatalf("%s init in %s: exit %d\n%s%s", bin, dir, out.exit, out.stdout, out.stderr)
	}
}

// expandPorts turns `%s` into one port, chosen here rather than by the binary so
// that both binaries are handed the same command line. A spelling carrying its
// own port -- the bare-host case does -- is left alone.
func expandPorts(t *testing.T, spelling []string) []string {
	t.Helper()

	port := freePort(t)
	args := make([]string, len(spelling))
	for i, arg := range spelling {
		args[i] = strings.ReplaceAll(arg, "%s", port)
	}
	return args
}

// serveIn starts an already-initialized site and asks it for its own page.
func serveIn(t *testing.T, bin, dir string, args []string) served {
	t.Helper()

	ctx, cancel := context.WithTimeout(context.Background(), 40*time.Second)
	defer cancel()

	var stdout, stderr bytes.Buffer
	cmd := exec.CommandContext(ctx, bin, args...)
	cmd.Dir = dir
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	// Its own process group, so that stopping this stops the server and
	// anything it started.
	// Its own process group, so that stopping this stops the server and
	// anything it started. How to ask for one is per-platform: the Windows
	// spelling is syscall.SysProcAttr{CreationFlags: ...} and the Unix one is
	// Setpgid. Writing the Windows literal here, in a file with no build tag,
	// made this package fail to compile on linux and macos -- which is what
	// CI said, on the two platforms nobody had compiled it for.
	ownProcessGroup(cmd)
	if err := cmd.Start(); err != nil {
		t.Fatalf("starting %s %v: %v", bin, args, err)
	}
	defer func() {
		cancel()
		// The tree, not just the process: cancel() ends the one this test
		// started, and the server it spawned is not that one. Without this a
		// serve test leaks a live server per run, holding its port and the
		// site's index.db, and the next run fails on the cleanup.
		killGroup(cmd)
		_ = cmd.Wait()
	}()

	// The address is printed once the socket is bound, so waiting for it is
	// waiting for the server rather than sleeping and hoping.
	deadline := time.Now().Add(25 * time.Second)
	var address string
	for time.Now().Before(deadline) {
		select {
		case <-ctx.Done():
			t.Fatalf("%s did not name an address within 25s\nstdout:\n%s\nstderr:\n%s", bin, stdout.String(), stderr.String())
		default:
		}
		if m := servingAddress.FindStringSubmatch(stdout.String()); m != nil {
			address = m[1]
			break
		}
		time.Sleep(50 * time.Millisecond)
	}
	if address == "" {
		// A process that exited already is the bug this test exists for, and
		// its own words say more than a timeout does.
		t.Fatalf("%s exited or never bound\nstdout:\n%s\nstderr:\n%s", bin, stdout.String(), stderr.String())
	}

	// The address named is the one a client is meant to open, which is not
	// always the one being listened on: `0.0.0.0` is a direction to listen in,
	// and both binaries name `localhost` for it.
	client := &http.Client{Timeout: 10 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error {
		return http.ErrUseLastResponse
	}}
	response, err := client.Get("http://" + address + "/")
	if err != nil {
		t.Fatalf("%s said %s and did not answer there: %v", bin, address, err)
	}
	status := response.StatusCode
	response.Body.Close()

	return served{address: address, status: status}
}