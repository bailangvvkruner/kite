package serve_test

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/buildinfo"
	"github.com/kite-plus/kite/internal/kitew"
	"github.com/kite-plus/kite/internal/serve"
)

// POST /api/v1/site/pin is the first write that asks another computer for
// something: the release's checksums.txt, over the network, which is the list a
// download is checked against.
//
// Three questions are asked, in this order, and each is compared:
//
//   - may this server be written to at all, which is asked before anything else
//     and answered in the same words as every other write;
//   - does this binary name a release, which a build from source does not -- and
//     the refusal names the version, so both sides are told the same one before
//     the comparison starts (the Go side reads `buildinfo.Version` per request,
//     the Rust side has its own stamped in at compile time, and without that the
//     two sentences would name this repository's dirty `git describe` on one
//     side and the binary's stamp on the other);
//   - can the release's list be fetched: it can, and its digest is recorded; it
//     cannot because there is no such release, which is a refusal; or it cannot
//     for any other reason, and the version is pinned without a digest.
//
// What a pin leaves behind is kite.lock, so the file is compared as well as the
// answer: two implementations that answered the same JSON out of differently
// written files would agree here and disagree at the next install.
//
// The download address has to be known before either side starts, because the
// Rust side is a child process and inherits the environment it was started with.
// The address depends on the release the binary names, so it is read from the
// binary itself first -- one `kite version --json`, which is cheaper than the
// extra child a probe server would cost.
//
// The cases that need a release are skipped, with the reason, when the harness
// is pointed at a build from source. Running them takes one extra build:
//
//	KITE_VERSION=0.1.7 cargo build --release
//	KITE_RUST_BIN=.../kite.exe go test ./internal/serve/ -run TestTheRustApi

// rustRelease is the release the Rust binary names, by the Go side's own rule,
// and empty for a build from source.
func rustRelease(t *testing.T) string {
	t.Helper()
	bin := os.Getenv("KITE_RUST_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_BIN=rust/target/debug/kite to compare implementations")
	}
	out, err := exec.Command(bin, "version", "--json").Output()
	if err != nil {
		t.Fatalf("ask %s what it is: %v", bin, err)
	}
	var said struct {
		Version string `json:"version"`
	}
	if err := json.Unmarshal(out, &said); err != nil {
		t.Fatalf("read what %s says it is: %v: %s", bin, err, out)
	}
	running, ok := kitew.Release(said.Version)
	if !ok {
		return ""
	}
	return running
}

// pinPair starts both implementations over one project each, with the downloads
// taken from downloadURL -- empty for the real address, which a build from
// source never reaches.
func pinPair(t *testing.T, writable bool, downloadURL string) *pair {
	t.Helper()
	if downloadURL != "" {
		// Before the child starts: `serve.StartImplOn` gives the child this
		// process's environment, and the address is read per request afterwards.
		t.Setenv("KITE_DOWNLOAD_URL", downloadURL)
	}
	p := &pair{goRoot: newProject(t, 1), rustRoot: newProject(t, 1)}
	p.fromGo = newServer(t, p.goRoot, serve.Options{Admin: true, Write: writable}).Handler()
	rust := rustImplWriting(t, p.rustRoot, writable)
	p.fromRust = newServer(t, p.rustRoot, serve.Options{
		Admin: true, Write: writable, APIUpstream: rust,
	}).Handler()
	return p
}

// alignTheBuilds tells this process which release the Rust binary is, before
// either server opens a site.
//
// Both implementations credit the build that wrote a page: `<meta
// name=generator>`, the feed's `<generator>`, and the API's own version. The
// Rust binary was stamped by `make rust-build` with `git describe`; this
// process was compiled with whatever `make build` passed, which for a `go test`
// run is the default `dev`, and `buildinfo.Generator()` answers "Kite" for it.
// So without this every page and every feed differs, for a reason that has
// nothing to do with either server being wrong.
//
// It has to happen before a site is opened, not after: the generator is read
// once, in site.Options, and a build started before that keeps the old value.
// `theSameBuild` cannot do this job -- the handler it asks has already built
// its site.
func alignTheBuilds(t *testing.T) {
	t.Helper()
	bin := os.Getenv("KITE_RUST_BIN")
	if bin == "" {
		return
	}
	out, err := exec.Command(bin, "version").Output()
	if err != nil {
		// A binary that cannot say what it is will fail the tests that name
		// a version anyway; the ones that do not are unaffected.
		return
	}
	fields := strings.Fields(string(out))
	if len(fields) < 2 {
		return
	}
	was := buildinfo.Version
	// <generator> drops the leading v, so the value the Go side is given is
	// the one the Rust side prints after its own: `kite v0.1.12-115-g51e3c40`
	// against `Kite 0.1.12-115-g51e3c40`.
	buildinfo.Version = fields[1]
	t.Cleanup(func() { buildinfo.Version = was })
}

// theSameBuild asks the Rust side which build it is and tells the Go side, so
// that an answer naming the version names one version on both sides. Only for
// answers read while they are being given -- the API's own version. A page or a
// feed was rendered by a build that started earlier, so for those the value has
// to be set before the site is opened: see [alignTheBuilds].
func theSameBuild(t *testing.T, p *pair) {
	t.Helper()
	answer := call(t, p.fromRust, http.MethodGet, "/api/v1/site", nil)
	var info struct {
		Version string `json:"version"`
	}
	if err := json.Unmarshal(answer.Body.Bytes(), &info); err != nil {
		t.Fatalf("read what the rust side says it is: %v: %s", err, answer.Body)
	}
	was := buildinfo.Version
	buildinfo.Version = info.Version
	t.Cleanup(func() { buildinfo.Version = was })
}

// aReleaseServer serves the checksums.txt of version and 404s everything else,
// as a release's downloads do. A nil body answers 500 instead, which is the
// "cannot be fetched for another reason" case.
func aReleaseServer(t *testing.T, version string, body []byte) string {
	t.Helper()
	served := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/v"+version+"/checksums.txt" {
			http.NotFound(w, r)
			return
		}
		if body == nil {
			http.Error(w, "the mirror is down", http.StatusInternalServerError)
			return
		}
		_, _ = w.Write(body)
	}))
	t.Cleanup(served.Close)
	return served.URL
}

// aListOf is a checksums.txt of one release: the shape `sha256sum` prints, and
// an archive of the release asked for, which is what makes it that release's
// list rather than another's.
func aListOf(version string) []byte {
	return []byte(hexOf([]byte(version)) + "  kite_" + version + "_linux_amd64.tar.gz\n")
}

// pin sends the request both sides answer, and compares the answers.
func pin(t *testing.T, p *pair) *httptest.ResponseRecorder {
	t.Helper()
	want := call(t, p.fromGo, http.MethodPost, "/api/v1/site/pin", nil)
	got := call(t, p.fromRust, http.MethodPost, "/api/v1/site/pin", nil)
	sameRecorded(t, "POST /api/v1/site/pin", want, got)
	return want
}

// lockOf is the lock file a project holds, or nothing when it holds none.
func lockOf(t *testing.T, root string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, "kite.lock"))
	if err != nil {
		if os.IsNotExist(err) {
			return ""
		}
		t.Fatal(err)
	}
	return string(data)
}

// sameLock compares the two locks byte for byte, saying what each side wrote
// when they differ.
func sameLock(t *testing.T, p *pair) {
	t.Helper()
	fromGo, fromRust := lockOf(t, p.goRoot), lockOf(t, p.rustRoot)
	if fromGo != fromRust {
		t.Fatalf("kite.lock differs\n%s", differ(fromGo, fromRust))
	}
}

// TestTheRustApiRefusesAPinItMayNotMake is the read-only deployment: the studio
// is open, the editor is not, and pinning a release is a write like any other.
// It is asked before the version is looked at, so a build from source on a
// read-only server is answered as read-only rather than as a build it cannot
// pin.
func TestTheRustApiRefusesAPinItMayNotMake(t *testing.T) {
	p := pinPair(t, false, "")
	theSameBuild(t, p)

	answer := pin(t, p)
	if answer.Code != http.StatusMethodNotAllowed {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusMethodNotAllowed, answer.Body)
	}
	if !strings.Contains(answer.Body.String(), `"code":"read_only"`) {
		t.Fatalf("the refusal is not a read-only one: %s", answer.Body)
	}
	sameLock(t, p)
	if lock := lockOf(t, p.goRoot); lock != "" {
		t.Fatalf("a refused pin wrote a lock:\n%s", lock)
	}
}

// TestTheRustApiRefusesToPinABuildFromSource is the sentence that names the
// binary: a pin is a promise that a release can be downloaded, and a build from
// source names none.
//
// It is also the case a build from source can always compare, which is why the
// cases below are gated on a binary that names a release.
func TestTheRustApiRefusesToPinABuildFromSource(t *testing.T) {
	if running := rustRelease(t); running != "" {
		t.Skipf("the rust binary names release %s, so it is not a build from source", running)
	}
	p := pinPair(t, true, "")
	theSameBuild(t, p)

	answer := pin(t, p)
	if answer.Code != http.StatusConflict {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusConflict, answer.Body)
	}
	if !strings.Contains(answer.Body.String(), "is a build from source, which no release stands for") {
		t.Fatalf("the refusal does not say why: %s", answer.Body)
	}
	sameLock(t, p)
	if lock := lockOf(t, p.goRoot); lock != "" {
		t.Fatalf("a refused pin wrote a lock:\n%s", lock)
	}
}

// TestTheRustApiPinsTheReleaseItRuns is the whole route: the list is fetched,
// its digest is recorded, and the answer is the release description read back
// from the file just written.
func TestTheRustApiPinsTheReleaseItRuns(t *testing.T) {
	running := rustRelease(t)
	if running == "" {
		t.Skip("the rust binary is a build from source; stamp KITE_VERSION=0.1.7 to compare a pin")
	}

	list := aListOf(running)
	p := pinPair(t, true, aReleaseServer(t, running, list))
	theSameBuild(t, p)

	answer := pin(t, p)
	if answer.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusOK, answer.Body)
	}
	sameLock(t, p)

	lock := lockOf(t, p.rustRoot)
	for _, want := range []string{
		"kite:\n  version: " + running + "\n",
		"  checksums: sha256:" + hexOf(list) + "\n",
	} {
		if !strings.Contains(lock, want) {
			t.Fatalf("kite.lock does not hold %q:\n%s", want, lock)
		}
	}

	// The answer is the release description, and it is the one `/site` gives
	// afterwards -- which is why the route answers with it rather than with the
	// pin: a studio redraws the panel without a second request.
	var pinned struct {
		Pinned    string `json:"pinned"`
		Checksums bool   `json:"checksums"`
		Running   string `json:"running"`
	}
	if err := json.Unmarshal(answer.Body.Bytes(), &pinned); err != nil {
		t.Fatalf("read the answer: %v: %s", err, answer.Body)
	}
	if pinned.Pinned != running || !pinned.Checksums || pinned.Running != running {
		t.Fatalf("the answer describes %+v, not the pin just made: %s", pinned, answer.Body)
	}
	sameAnswer(t, p.fromGo, p.fromRust, "/api/v1/site")
}

// TestTheRustApiRefusesAPinTheDownloadsDoNotHave is a release that was never
// published: a 409 that carries the store's own sentence, which names the
// release, and the lock the site had left as it was.
func TestTheRustApiRefusesAPinTheDownloadsDoNotHave(t *testing.T) {
	running := rustRelease(t)
	if running == "" {
		t.Skip("the rust binary is a build from source; stamp KITE_VERSION=0.1.7 to compare a pin")
	}

	// A server that has never heard of any release, which is what the real
	// downloads do for a tag nobody published.
	empty := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.NotFound(w, r)
	}))
	t.Cleanup(empty.Close)

	p := pinPair(t, true, empty.URL)
	theSameBuild(t, p)
	// A pin the site already holds, so that a refused pin has something to leave
	// alone.
	writeFile(t, p.goRoot, "kite.lock", "lockfileVersion: 1\nkite:\n  version: 0.1.6\n")
	writeFile(t, p.rustRoot, "kite.lock", "lockfileVersion: 1\nkite:\n  version: 0.1.6\n")

	answer := pin(t, p)
	if answer.Code != http.StatusConflict {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusConflict, answer.Body)
	}
	if !strings.Contains(answer.Body.String(), `"code":"no_release"`) {
		t.Fatalf("the refusal is not a no_release one: %s", answer.Body)
	}
	if !strings.Contains(answer.Body.String(), "no such release: Kite "+running+" was never released") {
		t.Fatalf("the refusal does not carry the store's sentence: %s", answer.Body)
	}
	sameLock(t, p)
	if lock := lockOf(t, p.rustRoot); !strings.Contains(lock, "version: 0.1.6") {
		t.Fatalf("a refused pin changed the lock:\n%s", lock)
	}
}

// TestTheRustApiPinsWithoutADigestWhenTheListCannotBeFetched is the other half
// of the fetch: a mirror that answers 500 is not a release that does not exist,
// so the version is pinned alone and `kitew` checks the download against the
// list the release serves.
func TestTheRustApiPinsWithoutADigestWhenTheListCannotBeFetched(t *testing.T) {
	running := rustRelease(t)
	if running == "" {
		t.Skip("the rust binary is a build from source; stamp KITE_VERSION=0.1.7 to compare a pin")
	}

	p := pinPair(t, true, aReleaseServer(t, running, nil))
	theSameBuild(t, p)

	answer := pin(t, p)
	if answer.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusOK, answer.Body)
	}
	sameLock(t, p)

	lock := lockOf(t, p.rustRoot)
	if !strings.Contains(lock, "kite:\n  version: "+running+"\n") || strings.Contains(lock, "checksums") {
		t.Fatalf("the pin records a digest it never fetched:\n%s", lock)
	}
	var pinned struct {
		Pinned    string `json:"pinned"`
		Checksums bool   `json:"checksums"`
	}
	if err := json.Unmarshal(answer.Body.Bytes(), &pinned); err != nil {
		t.Fatalf("read the answer: %v: %s", err, answer.Body)
	}
	if pinned.Pinned != running || pinned.Checksums {
		t.Fatalf("the answer describes %+v: %s", pinned, answer.Body)
	}
}

// hexOf is the hex a digest is written as.
func hexOf(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}
