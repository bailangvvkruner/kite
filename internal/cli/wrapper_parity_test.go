package cli

// The wrapper is the one command that writes three files at once -- the two
// scripts and the pin -- and that asks a network. So the parity test has two
// halves: a fake mirror serving the checksums.txt of two releases, and a
// project built from the same bytes on each side.
//
// What may differ without meaning anything is one sentence: the note a failed
// fetch prints repeats the request library's own error (Go's `%v`, ureq's
// text). That is language-owned, like the decoder's words on a malformed
// cursor, so it is compared as a prefix rather than byte for byte.

import (
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// wrapperProject puts a site with no pin and no wrapper in a fresh directory,
// which is the state `kite wrapper` exists to change.
func wrapperProject(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	putFile(t, root, "kite.yaml", "site:\n  title: Wrapper\n  baseURL: https://example.com\nbuild:\n  output: public\n")
	putFile(t, root, "content/posts/first.md",
		"---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ000\ntitle: First\ndate: 2026-01-01\n---\nbody\n")
	return root
}

// mirror serves the checksums.txt of each version as a release does, and
// returns the digest each list makes.
func mirror(t *testing.T, versions ...string) (string, map[string]string) {
	t.Helper()
	lists := make(map[string]string, len(versions))
	want := make(map[string]string, len(versions))
	for _, v := range versions {
		list := strings.Repeat("a", 64) + "  kite_" + v + "_linux_amd64.tar.gz\n"
		sum := sha256.Sum256([]byte(list))
		lists["/v"+v+"/checksums.txt"] = list
		want[v] = "sha256:" + hex.EncodeToString(sum[:])
	}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		list, ok := lists[r.URL.Path]
		if !ok {
			http.NotFound(w, r)
			return
		}
		_, _ = w.Write([]byte(list))
	}))
	t.Cleanup(srv.Close)
	return srv.URL, want
}

// filesOf reads the three files `kite wrapper` writes, as a map from name to
// bytes; a file that is not there is not in the map.
func filesOf(t *testing.T, root string) map[string][]byte {
	t.Helper()
	out := make(map[string][]byte, 3)
	for _, name := range []string{"kite.lock", "kitew", "kitew.ps1"} {
		data, err := os.ReadFile(filepath.Join(root, name))
		if err != nil {
			if os.IsNotExist(err) {
				continue
			}
			t.Fatalf("read %s: %v", name, err)
		}
		out[name] = data
	}
	return out
}

func names(m map[string][]byte) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	return out
}

// The pins: the running release, an older one, and the same with a flag and as
// JSON. Each writes three files, and each file is compared.
func TestTheRustWrapperPinsAndWritesWhatTheGoOneDoes(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	// The running release is whatever this binary was stamped with, not a
	// constant. Hardcoding 0.1.7 here worked for exactly as long as HEAD was
	// described as v0.1.7; `make parity` stamps `git describe`, so on this branch
	// both binaries report v0.1.12-109-... and the mirror served a release that
	// neither of them considers running -- which failed, correctly, and for a
	// reason that had nothing to do with either implementation.
	var running string
	for _, bin := range []string{goBin, rustBin} {
		if v := runningRelease(t, bin); v != "" {
			if running != "" && running != v {
				t.Fatalf("the two binaries disagree about their own release: %q and %q", running, v)
			}
			running = v
		}
	}
	if running == "" {
		t.Skip("neither binary says which release it is; build one with a version stamp")
	}
	url, digests := mirror(t, "0.1.6", running)
	t.Setenv("KITE_DOWNLOAD_URL", url)

	for _, c := range []struct {
		name  string
		words []string
		// want is the release both should pin, which is also the digest the
		// lock has to record: two empty pins compare equal.
		want string
	}{
		{name: "the running release", words: []string{"wrapper"}, want: running},
		{name: "the running release, as json", words: []string{"wrapper", "--json"}, want: running},
		{name: "an older release", words: []string{"wrapper", "--version", "0.1.6"}, want: "0.1.6"},
		{name: "an older release with its v", words: []string{"wrapper", "--version", "v0.1.6"}, want: "0.1.6"},
	} {
		t.Run(c.name, func(t *testing.T) {
			groot := wrapperProject(t)
			rroot := wrapperProject(t)

			g := runInProject(t, goBin, groot, c.words...)
			r := runInProject(t, rustBin, rroot, c.words...)

			if g.exit != r.exit {
				t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s", g.exit, r.exit, g.stdout, r.stdout)
			}
			if g.stdout != r.stdout {
				t.Fatalf("stdout differs\n  go:   %q\n  rust: %q", g.stdout, r.stdout)
			}
			if g.stderr != r.stderr {
				t.Fatalf("stderr differs\n  go:   %q\n  rust: %q", g.stderr, r.stderr)
			}

			gf := filesOf(t, groot)
			rf := filesOf(t, rroot)
			if len(gf) != len(rf) {
				t.Fatalf("wrote %d files on the Go side and %d here: %v / %v",
					len(gf), len(rf), names(gf), names(rf))
			}
			for name, want := range gf {
				got, ok := rf[name]
				if !ok {
					t.Fatalf("%s was written by Go and not here", name)
				}
				if string(want) != string(got) {
					t.Fatalf("%s differs\n  go:   %q\n  rust: %q", name, want, got)
				}
			}
			// The lock records the digest the mirror's list makes. Without this
			// the test would pass on two pins that both failed to fetch.
			lock := string(rf["kite.lock"])
			if !strings.Contains(lock, "version: "+c.want) {
				t.Fatalf("the lock does not pin %s:\n%s", c.want, lock)
			}
			if !strings.Contains(lock, digests[c.want]) {
				t.Fatalf("the lock records no digest for %s, so the fixture did not serve it:\n%s",
					c.want, lock)
			}
		})
	}
}

// The refusals: a version that names no release at all, and a release that was
// never published. Both are answered before anything is written, so both leave
// the project as it was.
func TestTheRustWrapperRefusesWhatTheGoOneRefuses(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	url, _ := mirror(t, "0.1.6")
	t.Setenv("KITE_DOWNLOAD_URL", url)

	for _, c := range []struct {
		name  string
		words []string
		// complaint is the part a script reads; the rest of the sentence is
		// the store's or the version's own.
		complaint string
	}{
		{name: "a version that is no release", words: []string{"wrapper", "--version", "latest"},
			complaint: "names no release; give one such as 0.1.6"},
		{name: "a release never published", words: []string{"wrapper", "--version", "9.9.9"},
			complaint: "no such release: Kite 9.9.9 was never released"},
	} {
		t.Run(c.name, func(t *testing.T) {
			groot := wrapperProject(t)
			rroot := wrapperProject(t)

			g := runInProject(t, goBin, groot, c.words...)
			r := runInProject(t, rustBin, rroot, c.words...)

			if g.exit != r.exit {
				t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s", g.exit, r.exit, g.stdout, r.stdout)
			}
			if g.exit == 0 {
				t.Fatalf("a refusal exited 0")
			}
			if !strings.Contains(g.stderr, c.complaint) || !strings.Contains(r.stderr, c.complaint) {
				t.Fatalf("the refusal does not carry %q\n  go:   %s\n  rust: %s", c.complaint, g.stderr, r.stderr)
			}

			for _, root := range []string{groot, rroot} {
				for _, name := range []string{"kite.lock", "kitew", "kitew.ps1"} {
					if _, err := os.Stat(filepath.Join(root, name)); !os.IsNotExist(err) {
						t.Fatalf("a refused pin wrote %s: %v", name, err)
					}
				}
			}
		})
	}
}

// A project whose wrapper is already right is not rewritten: the mtime is what
// a watcher and a diff both read, and writing the same bytes moves it.
func TestTheRustWrapperLeavesAWrapperThatIsAlreadyRight(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	running := runningRelease(t, goBin)
	if running == "" {
		t.Skip("the Go binary would not say which release it is")
	}
	url, _ := mirror(t, running)
	t.Setenv("KITE_DOWNLOAD_URL", url)

	groot := wrapperProject(t)
	rroot := wrapperProject(t)
	// Both get their wrapper from their own binary first...
	if g := runInProject(t, goBin, groot, "wrapper"); g.exit != 0 {
		t.Fatalf("go wrapper: %s", g.stderr)
	}
	if r := runInProject(t, rustBin, rroot, "wrapper"); r.exit != 0 {
		t.Fatalf("rust wrapper: %s", r.stderr)
	}

	// ...then ask again. The answer still says what it pinned, and names no
	// file, because both files were already these bytes.
	g := runInProject(t, goBin, groot, "wrapper")
	r := runInProject(t, rustBin, rroot, "wrapper")
	if g.stdout != r.stdout {
		t.Fatalf("the second wrapper differs\n  go:   %q\n  rust: %q", g.stdout, r.stdout)
	}
	if !strings.Contains(g.stdout, "pinned Kite "+running) {
		t.Fatalf("the second wrapper did not say what it pinned:\n%s", g.stdout)
	}
	if strings.Contains(g.stdout, "wrote kitew") {
		t.Fatalf("a wrapper already in place was written again:\n%s", g.stdout)
	}
}

// runningRelease is the release a binary reports for itself, without the `v`
// that a tag carries and a release name does not.
//
// Empty when the binary was built without a stamp, and empty too when it was
// stamped from `git describe` -- `v0.1.12-109-gee6b850-dirty` is not a release
// anybody can download, and both binaries say so themselves: "this Kite ...
// is a build from source, which no release stands for". A pin test needs a
// release, so this returns one only for a plain x.y.z.
func runningRelease(t *testing.T, bin string) string {
	t.Helper()
	out := runInProject(t, bin, t.TempDir(), "version")
	for _, line := range strings.Split(out.stdout, "\n") {
		fields := strings.Fields(line)
		// `kite 0.1.7 (abc1234, 2026-12-01) go1.27.4 windows/amd64`
		if len(fields) < 2 || fields[0] != "kite" {
			continue
		}
		v := strings.TrimPrefix(fields[1], "v")
		if !releaseOnly.MatchString(v) {
			return ""
		}
		return v
	}
	return ""
}

// releaseOnly is a plain release number: three numbers and nothing else. A
// describe stamp, a dirty working tree, or `dev` all fail it.
var releaseOnly = regexp.MustCompile(`^\d+\.\d+\.\d+$`)
