package cli

// `kite init` pins a release too, and that pin is written by a different path
// than `kite wrapper`'s: it asks for the checksums for a moment only, and a
// fetch that fails leaves the project made all the same. Two things are
// compared here, because both were wrong on the Rust side until this round:
// the lock's bytes, and the report line that names the release.

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestTheRustInitPinnedTheReleaseTheGoOnePinned(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	// What a release pin has to match is the binary's own version, which
	// `make parity` sets from `git describe` -- so this cannot name 0.1.7 and
	// expect to be right on a branch whose describe is v0.1.12-109-...
	running := runningRelease(t, goBin)
	if running == "" {
		t.Skip("the Go binary would not say which release it is")
	}
	url, digests := mirror(t, running)
	t.Setenv("KITE_DOWNLOAD_URL", url)

	gbase := t.TempDir()
	rbase := t.TempDir()

	g := runInProject(t, goBin, gbase, "init", "--yes")
	r := runInProject(t, rustBin, rbase, "init", "--yes")
	if g.exit != r.exit {
		t.Fatalf("exit: go %d, rust %d\n  rust stderr: %s", g.exit, r.exit, r.stderr)
	}

	// The report names the pinned release, which a project that pins none
	// cannot: that line is how an author sees which Kite the deploy runs.
	if !strings.Contains(r.stdout, "kite      "+running+", which ./kitew runs") {
		t.Fatalf("the report does not name the pinned release %s:\n%s", running, r.stdout)
	}
	// Everything else is the same but for the directory each was made in.
	masked := func(out, dir string) string {
		return strings.ReplaceAll(out, dir, "<dir>")
	}
	if want, got := masked(g.stdout, gbase), masked(r.stdout, rbase); want != got {
		t.Fatalf("the report differs\n--- go ---\n%s\n--- rust ---\n%s", want, got)
	}

	glock, err := os.ReadFile(filepath.Join(gbase, "kite.lock"))
	if err != nil {
		t.Fatalf("the Go side wrote no lock: %v", err)
	}
	rlock, err := os.ReadFile(filepath.Join(rbase, "kite.lock"))
	if err != nil {
		t.Fatalf("the Rust side wrote no lock: %v", err)
	}
	if string(glock) != string(rlock) {
		t.Fatalf("the lock differs\n--- go ---\n%s\n--- rust ---\n%s", glock, rlock)
	}
	// And its digest is the one the mirror served: a lock without one would be
	// a project the deploy builds with unchecked bytes.
	if !strings.Contains(string(rlock), digests[running]) {
		t.Fatalf("the lock records no digest for %s:\n%s", running, rlock)
	}

	// The scripts are the same bytes as each other, which is the property the
	// deploy depends on: both run the release the lock names.
	for _, name := range []string{"kitew", "kitew.ps1"} {
		a, err := os.ReadFile(filepath.Join(gbase, name))
		if err != nil {
			t.Fatalf("go %s: %v", name, err)
		}
		b, err := os.ReadFile(filepath.Join(rbase, name))
		if err != nil {
			t.Fatalf("rust %s: %v", name, err)
		}
		if string(a) != string(b) {
			t.Fatalf("%s differs between the two sides", name)
		}
	}
}

// A project made with no network is still made: the pin carries no digest, and
// the doctor says how to add one. The Go side's ten second bound is a promise
// about how long a first run waits, not a refusal.
func TestTheRustInitWithoutANetworkPinsWithoutADigest(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	// A port nothing listens on: the address is a promise that fails, not a
	// server that answers 404 (which is a release that was never published).
	t.Setenv("KITE_DOWNLOAD_URL", "http://127.0.0.1:1")

	gbase := t.TempDir()
	rbase := t.TempDir()
	g := runInProject(t, goBin, gbase, "init", "--yes")
	r := runInProject(t, rustBin, rbase, "init", "--yes")
	if g.exit != r.exit {
		t.Fatalf("exit: go %d, rust %d\n  rust stderr: %s", g.exit, r.exit, r.stderr)
	}

	glock, _ := os.ReadFile(filepath.Join(gbase, "kite.lock"))
	rlock, _ := os.ReadFile(filepath.Join(rbase, "kite.lock"))
	if string(glock) != string(rlock) {
		t.Fatalf("the lock differs without a network\n--- go ---\n%s\n--- rust ---\n%s", glock, rlock)
	}
	if strings.Contains(string(rlock), "checksums") {
		t.Fatalf("a lock made offline records a digest:\n%s", rlock)
	}
}
