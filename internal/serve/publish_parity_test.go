package serve_test

import (
	"encoding/json"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"
)

// publishState is the answer to GET /publish, as much of it as these tests read.
//
// The rest of the struct -- the deployment host, the address a deployment is
// live at -- belongs to the half of this route that asks GitHub and the site
// itself, which is not ported; a project published at example.com has nobody to
// ask, so nothing here can tell the difference.
type publishState struct {
	Local     string   `json:"local"`
	Committed string   `json:"committed"`
	Pushed    string   `json:"pushed"`
	Deployed  string   `json:"deployed"`
	Branch    string   `json:"branch"`
	Remote    string   `json:"remote"`
	Ahead     int      `json:"ahead"`
	Behind    int      `json:"behind"`
	Dirty     []string `json:"dirty"`
	CheckedAt string   `json:"checked_at"`
}

// checkedAtText matches the one field of this answer that two runs cannot share.
var checkedAtText = regexp.MustCompile(`"checked_at":"[^"]*"`)

// withoutCheckedAt blanks the moment the answer was worked out.
//
// It is the clock, and the two servers are asked one after the other, so it is
// compared for shape rather than for value: the shape is the contract, since a
// client parses it, and the moment is not.
func withoutCheckedAt(text string) string {
	return checkedAtText.ReplaceAllString(text, `"checked_at":"-now-"`)
}

// samePublish asks both servers where the content has got to and compares the
// answers, handing back what each said.
func samePublish(t *testing.T, p *pair) (publishState, publishState) {
	t.Helper()

	want := call(t, p.fromGo, http.MethodGet, "/api/v1/publish", nil)
	got := call(t, p.fromRust, http.MethodGet, "/api/v1/publish", nil)

	if want.Code != got.Code {
		t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s",
			want.Code, got.Code, want.Body, got.Body)
	}
	if want.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusOK, want.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: go %q, rust %q", header, a, b)
		}
	}
	if a, b := withoutCheckedAt(want.Body.String()), withoutCheckedAt(got.Body.String()); a != b {
		t.Fatalf("the answers differ\n%s", differ(a, b))
	}

	fromGo, fromRust := publishState{}, publishState{}
	if err := json.Unmarshal(want.Body.Bytes(), &fromGo); err != nil {
		t.Fatalf("read the Go answer: %v", err)
	}
	if err := json.Unmarshal(got.Body.Bytes(), &fromRust); err != nil {
		t.Fatalf("read the Rust answer: %v", err)
	}
	return fromGo, fromRust
}

// gitIn runs one git command in a directory and hands back what it printed.
//
// Every command is given the identity and the settings it needs on the command
// line, so that neither this test nor the servers it starts read the git
// configuration of whoever is running the tests: a global `commit.gpgsign` would
// otherwise make a commit wait for a key.
func gitIn(t *testing.T, dir string, args ...string) string {
	t.Helper()
	base := []string{
		"-c", "user.name=Kite Test",
		"-c", "user.email=test@example.invalid",
		"-c", "commit.gpgsign=false",
		"-c", "init.defaultBranch=main",
		"-c", "advice.detachedHead=false",
	}
	cmd := exec.Command("git", append(base, args...)...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "GIT_TERMINAL_PROMPT=0", "LANGUAGE=en")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %s in %s: %v\n%s", strings.Join(args, " "), dir, err, out)
	}
	return string(out)
}

// committed is a project that has been put in a repository and pushed to a
// remote beside it, which is where a publish starts from.
func committed(t *testing.T, root string) {
	t.Helper()
	gitIn(t, root, "init", "-q")
	gitIn(t, root, "add", "-A")
	gitIn(t, root, "commit", "-q", "-m", "initial")

	remote := root + "-remote.git"
	gitIn(t, filepath.Dir(root), "init", "-q", "--bare", remote)
	gitIn(t, root, "remote", "add", "origin", remote)
	gitIn(t, root, "push", "-q", "-u", "origin", "main")
}

// TestTheRustApiSaysWhatIsAlreadyCommittedAndPushed is the ordinary answer: a
// project in a clean repository whose branch is on its remote. There is nothing
// to publish, and saying so is what stops the studio offering to.
func TestTheRustApiSaysWhatIsAlreadyCommittedAndPushed(t *testing.T) {
	p := newPairLike(t, 2, committed)
	want, fromRust := samePublish(t, p)

	if want.Local != "done" || want.Committed != "done" || want.Pushed != "done" {
		t.Fatalf("local, committed, pushed = %q, %q, %q, want done throughout",
			want.Local, want.Committed, want.Pushed)
	}
	if want.Branch != "main" || want.Remote != "origin" {
		t.Fatalf("branch, remote = %q, %q, want main, origin", want.Branch, want.Remote)
	}
	if want.Ahead != 0 || want.Behind != 0 || len(want.Dirty) != 0 {
		t.Fatalf("ahead, behind, dirty = %d, %d, %q, want a clean branch with nothing to send",
			want.Ahead, want.Behind, want.Dirty)
	}
	// A moment, not a placeholder: the panel shows when it last asked, so the
	// answer has to be a time a browser can read.
	if _, err := time.Parse(time.RFC3339Nano, want.CheckedAt); err != nil {
		t.Fatalf("checked_at = %q: %v", want.CheckedAt, err)
	}
	if _, err := time.Parse(time.RFC3339Nano, fromRust.CheckedAt); err != nil {
		t.Fatalf("rust checked_at = %q: %v", fromRust.CheckedAt, err)
	}
}

// TestTheRustApiSaysWhatAPublishWouldCarry walks one change through the two
// answers it can have: a file nothing has committed yet, and the same file once
// it is a commit the remote has not seen.
func TestTheRustApiSaysWhatAPublishWouldCarry(t *testing.T) {
	p := newPairLike(t, 2, committed)

	// What a publish carries, and what it never does: an uncommitted README is
	// the author's own business and is not the panel's to report.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		writeFile(t, root, "content/posts/post-00/notes.txt", "some words\n")
		writeFile(t, root, "README.md", "# not published\n")
	}

	want, _ := samePublish(t, p)
	if got := strings.Join(want.Dirty, ","); got != "content/posts/post-00/notes.txt" {
		t.Fatalf("dirty = %q, want just the file under content/", got)
	}
	if want.Committed != "pending" {
		t.Fatalf("committed = %q, want pending with an uncommitted file", want.Committed)
	}
	// Nothing is ahead of the remote, but the tree is not what was committed,
	// so what is on the remote is not what is here.
	if want.Pushed != "pending" || want.Ahead != 0 {
		t.Fatalf("pushed, ahead = %q, %d, want pending and 0", want.Pushed, want.Ahead)
	}

	for _, root := range []string{p.goRoot, p.rustRoot} {
		gitIn(t, root, "add", "-A")
		gitIn(t, root, "commit", "-q", "-m", "notes")
	}

	want, _ = samePublish(t, p)
	if len(want.Dirty) != 0 || want.Committed != "done" {
		t.Fatalf("dirty, committed = %q, %q, want nothing left to commit", want.Dirty, want.Committed)
	}
	if want.Ahead != 1 || want.Pushed != "pending" {
		t.Fatalf("ahead, pushed = %d, %q, want one commit the remote has not seen", want.Ahead, want.Pushed)
	}
}

// TestTheRustApiSaysWhenTheProjectIsNotARepository: an author who commits by
// hand, or not at all. Nothing is wrong, and nothing is pending either.
func TestTheRustApiSaysWhenTheProjectIsNotARepository(t *testing.T) {
	p := newPairLike(t, 1, nil)
	want, _ := samePublish(t, p)

	if want.Local != "done" {
		t.Fatalf("local = %q, want done: the files are here either way", want.Local)
	}
	for name, step := range map[string]string{
		"committed": want.Committed,
		"pushed":    want.Pushed,
		"deployed":  want.Deployed,
	} {
		if step != "not_applicable" {
			t.Fatalf("%s = %q, want not_applicable without a repository", name, step)
		}
	}
	if want.Branch != "" || want.Remote != "" {
		t.Fatalf("branch, remote = %q, %q, want neither", want.Branch, want.Remote)
	}
	// The question was still asked, and the answer says when.
	if want.CheckedAt == "" {
		t.Fatal("checked_at is missing, so the panel cannot say when it last looked")
	}
}

// TestTheRustApiSaysWhenNothingPublishesThroughARepository is the other way to
// have no repository: the project says so. The answer differs from the one
// above by the moment it was worked out, because no repository was read.
func TestTheRustApiSaysWhenNothingPublishesThroughARepository(t *testing.T) {
	p := newPairLike(t, 1, func(t *testing.T, root string) {
		config := filepath.Join(root, "kite.yaml")
		writeFile(t, root, "kite.yaml", string(readFile(t, config))+"publish:\n  publisher: none\n")
	})
	want, _ := samePublish(t, p)

	if want.Local != "done" || want.Committed != "not_applicable" {
		t.Fatalf("local, committed = %q, %q", want.Local, want.Committed)
	}
	if want.Pushed != "not_applicable" || want.Deployed != "not_applicable" {
		t.Fatalf("pushed, deployed = %q, %q", want.Pushed, want.Deployed)
	}
	if want.CheckedAt != "" {
		t.Fatalf("checked_at = %q, want none: no repository was looked at", want.CheckedAt)
	}
}

// TestTheRustApiSaysWhenHeadIsDetached: there is a repository and a commit, but
// no branch, so there is nothing a remote could be ahead or behind of.
func TestTheRustApiSaysWhenHeadIsDetached(t *testing.T) {
	p := newPairLike(t, 1, func(t *testing.T, root string) {
		committed(t, root)
		gitIn(t, root, "checkout", "-q", "--detach")
	})
	want, _ := samePublish(t, p)

	if want.Branch != "" {
		t.Fatalf("branch = %q, want none with a detached HEAD", want.Branch)
	}
	// The one remote is still the one a publish would go to.
	if want.Remote != "origin" {
		t.Fatalf("remote = %q, want origin", want.Remote)
	}
	if want.Committed != "done" {
		t.Fatalf("committed = %q, want done: the tree is committed", want.Committed)
	}
	if want.Pushed != "not_applicable" || want.Deployed != "not_applicable" {
		t.Fatalf("pushed, deployed = %q, %q, want not_applicable without a branch",
			want.Pushed, want.Deployed)
	}
}

// TestTheRustApiSaysWhenThereIsMoreThanOneRemoteAndNoUpstream: which of them a
// publish would go to is the author's decision, and a guess is worse than
// nothing.
func TestTheRustApiSaysWhenThereIsMoreThanOneRemoteAndNoUpstream(t *testing.T) {
	p := newPairLike(t, 1, func(t *testing.T, root string) {
		committed(t, root)
		gitIn(t, root, "branch", "--unset-upstream")
		gitIn(t, root, "remote", "remove", "origin")
		gitIn(t, root, "remote", "add", "a", root+"-remote.git")
		gitIn(t, root, "remote", "add", "b", root+"-remote.git")
	})
	want, _ := samePublish(t, p)

	if want.Remote != "" {
		t.Fatalf("remote = %q, want none chosen among several", want.Remote)
	}
	if want.Branch != "main" {
		t.Fatalf("branch = %q, want main", want.Branch)
	}
	if want.Committed != "done" {
		t.Fatalf("committed = %q, want done", want.Committed)
	}
	if want.Pushed != "not_applicable" || want.Deployed != "not_applicable" {
		t.Fatalf("pushed, deployed = %q, %q, want not_applicable without a remote to compare",
			want.Pushed, want.Deployed)
	}
}
