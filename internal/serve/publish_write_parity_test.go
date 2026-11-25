package serve_test

import (
	"net/http"
	"regexp"
	"strings"
	"testing"
)

// publishWriteMoment matches the two fields of a publish's answer that two
// repositories cannot share: the moment the commit was made, and the hash git
// gave it, which is that moment's.
var publishWriteMoment = regexp.MustCompile(`"(at|commit)":"[^"]*"`)

// publishWriteCommit is the shape of the commit field, which is the part that
// is a contract: a full hash, not an abbreviation.
var publishWriteCommit = regexp.MustCompile(`"commit":"[0-9a-f]{40}"`)

// withoutPublishMoment blanks what two repositories cannot share.
//
// A commit is a hash of its parents, its tree, its message and its moment, and
// these are two different repositories: one was created milliseconds after the
// other. The hash is compared for shape rather than for value, since the shape
// is what a client reads, and the hash is not.
func withoutPublishMoment(text string) string {
	return publishWriteMoment.ReplaceAllString(text, `"$1":"-now-"`)
}

// publishing is a project that has been put in a repository, pushed to a remote
// beside it, and given an identity to commit with.
//
// The identity is written into the repository rather than passed on a command
// line, because it is the servers that commit and this test that does not: a
// repository with no committer of its own would leave both of them reading the
// git configuration of whoever is running the tests.
func publishing(t *testing.T, root string) {
	t.Helper()
	committed(t, root)
	gitIn(t, root, "config", "user.name", "Kite Test")
	gitIn(t, root, "config", "user.email", "test@example.invalid")
	gitIn(t, root, "config", "commit.gpgsign", "false")
}

// refusedHook installs a pre-commit hook that refuses, the way an author's own
// repository might: a check that must pass before anything is committed.
//
// Git for Windows runs a hook that merely exists, so no executable bit is set:
// on the Windows file systems where one exists at all, it is what writing the
// file already did.
func refusedHook(t *testing.T, root string) {
	t.Helper()
	writeFile(t, root, ".git/hooks/pre-commit",
		"#!/bin/sh\necho 'no commits today' >&2\nexit 1\n")
}

// headOf is the commit a repository's branch points at.
func headOf(t *testing.T, root string) string {
	t.Helper()
	return strings.TrimSpace(gitIn(t, root, "rev-parse", "HEAD"))
}

// remoteHeadOf is the commit the remote's branch points at, which is the same
// question asked of the other repository.
func remoteHeadOf(t *testing.T, root string) string {
	t.Helper()
	remote := root + "-remote.git"
	return strings.TrimSpace(gitIn(t, root, "--git-dir", remote, "rev-parse", "main"))
}

// samePublishWrite asks both servers to publish the same thing and compares the
// answers, handing back what each said.
func samePublishWrite(t *testing.T, p *pair, path string, body map[string]any) (string, string) {
	t.Helper()

	want := call(t, p.fromGo, http.MethodPost, "/api/v1/"+path, body)
	got := call(t, p.fromRust, http.MethodPost, "/api/v1/"+path, body)

	if want.Code != got.Code {
		t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s",
			want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: go %q, rust %q", header, a, b)
		}
	}
	a, b := withoutPublishMoment(want.Body.String()), withoutPublishMoment(got.Body.String())
	if a != b {
		t.Fatalf("the answers differ (%d vs %d)\n%s", want.Code, got.Code, differ(a, b))
	}
	// A plan has no commit in it: nothing was made. Anything that carries one
	// is a finished publish, and the hash is the part that is a contract.
	if got.Code == http.StatusOK && strings.Contains(got.Body.String(), `"pushed"`) {
		for _, body := range []string{want.Body.String(), got.Body.String()} {
			if !publishWriteCommit.MatchString(body) {
				t.Fatalf("no commit in the answer to a finished publish:\n%s", body)
			}
		}
	}
	return want.Body.String(), got.Body.String()
}

// TestTheRustApiPlansWhatAPublishWouldCommit walks the plan a publish starts
// from. It is the half with no side effects, so the two answers are the same
// bytes: what would be committed, under what subject, to which remote.
func TestTheRustApiPlansWhatAPublishWouldCommit(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	for _, root := range []string{p.goRoot, p.rustRoot} {
		writeFile(t, root, "content/posts/post-00/index.md", changedPost)
	}

	asked := map[string]any{
		"paths": []string{"content/posts/post-00"},
		"push":  true,
	}
	answer, _ := samePublishWrite(t, p, "publish/preflight", asked)

	for _, want := range []string{
		`"publisher":"git"`,
		`"branch":"main"`,
		`"remote":"origin"`,
		`"message":"publish: post-00"`,
		`"paths":["content/posts/post-00/index.md"]`,
		`"push":true`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the plan does not say %s:\n%s", want, answer)
		}
	}
	if strings.Contains(answer, `"problems"`) || strings.Contains(answer, `"warnings"`) {
		t.Fatalf("nothing is wrong with this repository, yet the plan says:\n%s", answer)
	}

	// Committing without pushing is a plan of its own: whether the commit should
	// leave the machine is the caller's decision, not the publisher's.
	asked["push"] = false
	answer, _ = samePublishWrite(t, p, "publish/preflight", asked)
	if !strings.Contains(answer, `"push":false`) {
		t.Fatalf("a plan that does not push says it does:\n%s", answer)
	}
}

// TestTheRustApiCommitsAndPushesWhatWasAskedToPublish does the whole thing: the
// commit, the push, and the repository each of them left behind.
func TestTheRustApiCommitsAndPushesWhatWasAskedToPublish(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	before := map[string]string{}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		writeFile(t, root, "content/posts/post-00/index.md", changedPost)
		before[root] = headOf(t, root)
	}

	answer, _ := samePublishWrite(t, p, "publish", map[string]any{
		"paths": []string{"content/posts/post-00"},
		"push":  true,
	})

	for _, want := range []string{
		`"pushed":true`,
		`"committed":["content/posts/post-00/index.md"]`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the result does not say %s:\n%s", want, answer)
		}
	}

	for _, root := range []string{p.goRoot, p.rustRoot} {
		head := headOf(t, root)
		if head == before[root] {
			t.Fatalf("%s: the branch did not move", root)
		}
		if len(head) != 40 {
			t.Fatalf("%s: commit = %q, want a full hash", root, head)
		}
		// The commit a person reads says what it carried.
		if subject := strings.TrimSpace(gitIn(t, root, "log", "-1", "--format=%s")); subject != "publish: post-00" {
			t.Fatalf("%s: subject = %q", root, subject)
		}
		if shown := gitIn(t, root, "show", "HEAD:content/posts/post-00/index.md"); shown != changedPost {
			t.Fatalf("%s: the commit does not hold what was on disk:\n%s", root, shown)
		}
		// A publish leaves nothing half done: what it committed is no longer
		// dirty, and the remote is where the branch is.
		if dirty := gitIn(t, root, "status", "--porcelain", "--", "content"); strings.TrimSpace(dirty) != "" {
			t.Fatalf("%s: the content is still dirty after a publish:\n%s", root, dirty)
		}
		if remote := remoteHeadOf(t, root); remote != head {
			t.Fatalf("%s: remote = %s, branch = %s", root, remote, head)
		}
	}
}

// TestTheRustApiStopsAtAHookThatRefusesToCommit is the failure the studio shows
// a dialog for: nothing is committed, and the repository is exactly as it was.
func TestTheRustApiStopsAtAHookThatRefusesToCommit(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	before := map[string]string{}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		refusedHook(t, root)
		writeFile(t, root, "content/posts/post-00/index.md", changedPost)
		before[root] = headOf(t, root)
	}

	asked := map[string]any{
		"paths": []string{"content/posts/post-00"},
		"push":  true,
	}
	answer, _ := samePublishWrite(t, p, "publish", asked)

	for _, want := range []string{
		`"code":"publish_failed"`,
		`"problem":{"code":"hook_refused"`,
		`the repository's pre-commit hook refused: no commits today`,
		`"fix":"fix what the hook reports, or publish without running the hooks"`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}

	for _, root := range []string{p.goRoot, p.rustRoot} {
		// A refused commit commits nothing, and its intent-to-add entries are
		// taken back out, so the change is still the author's to keep.
		if head := headOf(t, root); head != before[root] {
			t.Fatalf("%s: a refused publish moved the branch to %s", root, head)
		}
		if dirty := strings.TrimSpace(gitIn(t, root, "status", "--porcelain", "--", "content")); dirty != "M content/posts/post-00/index.md" {
			t.Fatalf("%s: the content after a refused publish is:\n%s", root, dirty)
		}
	}

	// An author who has read why the hook refused may choose to publish anyway.
	asked["force"] = true
	asked["skip_hooks"] = true
	answer, _ = samePublishWrite(t, p, "publish", asked)
	if !strings.Contains(answer, `"pushed":true`) {
		t.Fatalf("publishing without the hooks did not finish:\n%s", answer)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		head := headOf(t, root)
		if head == before[root] {
			t.Fatalf("%s: publishing without the hooks did not commit", root)
		}
		if subject := strings.TrimSpace(gitIn(t, root, "log", "-1", "--format=%s")); subject != "publish: post-00" {
			t.Fatalf("%s: subject = %q", root, subject)
		}
		if shown := gitIn(t, root, "show", "HEAD:content/posts/post-00/index.md"); shown != changedPost {
			t.Fatalf("%s: the commit does not hold what was on disk:\n%s", root, shown)
		}
		if remote := remoteHeadOf(t, root); remote != head {
			t.Fatalf("%s: remote = %s, branch = %s", root, remote, head)
		}
		if dirty := strings.TrimSpace(gitIn(t, root, "status", "--porcelain", "--", "content")); dirty != "" {
			t.Fatalf("%s: the content is still dirty after publishing:\n%s", root, dirty)
		}
	}
}

// TestTheRustApiAsksBeforeCommittingOverStagedWork is the warning an author has
// to read: what they staged is about to be committed under a subject they did
// not write.
func TestTheRustApiAsksBeforeCommittingOverStagedWork(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	for _, root := range []string{p.goRoot, p.rustRoot} {
		writeFile(t, root, "content/posts/post-00/index.md", changedPost)
		gitIn(t, root, "add", "content/posts/post-00/index.md")
	}

	asked := map[string]any{
		"paths": []string{"content/posts/post-00"},
		"push":  false,
	}
	answer, _ := samePublishWrite(t, p, "publish", asked)

	for _, want := range []string{
		`"code":"publish_needs_confirmation"`,
		`you have already staged changes to: content/posts/post-00/index.md`,
		`"code":"staged_elsewhere"`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the answer does not say %s:\n%s", want, answer)
		}
	}

	// Confirmed, it commits what is on disk -- which is what the author staged
	// -- and does not push, because the plan did not ask to.
	asked["force"] = true
	answer, _ = samePublishWrite(t, p, "publish", asked)
	if !strings.Contains(answer, `"pushed":false`) {
		t.Fatalf("a plan that does not push says it did:\n%s", answer)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if shown := gitIn(t, root, "show", "HEAD:content/posts/post-00/index.md"); shown != changedPost {
			t.Fatalf("%s: the commit does not hold what was staged:\n%s", root, shown)
		}
		if dirty := strings.TrimSpace(gitIn(t, root, "status", "--porcelain", "--", "content")); dirty != "" {
			t.Fatalf("%s: the content is still dirty after a commit:\n%s", root, dirty)
		}
	}
}

// changedPost is a post with a body that is not the one the fixture committed.
const changedPost = `---
id: 01J8KQ2P3R4S5T6V7W8X9YZF00
title: Post 00
slug: post-00
status: draft
---

First words. Second words.
`
