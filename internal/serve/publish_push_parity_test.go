package serve_test

import (
	"net/http"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// pushMoment matches the parts of a push's answer that two repositories cannot
// share: the hash of a commit, and the moments commits and answers were made at.
var pushMoment = regexp.MustCompile(`"(at|commit|hash)":"[^"]*"`)

// pushHash is the shape of a commit hash in the remote's side of an answer,
// which is the part that is a contract.
var pushHash = regexp.MustCompile(`"hash":"[0-9a-f]{40}"`)

// pushShort matches the shortened commit a refusal reassures an author about:
// the commit is the same one in both repositories, and its hash is not.
var pushShort = regexp.MustCompile(`(?i)your commit [0-9a-f]{8} is safe`)

// withoutPushMoment blanks what two repositories cannot share.
//
// Every commit is a hash of its parents, its tree, its message and its moment,
// and these are two repositories created milliseconds apart: not one hash can be
// the same in both. The shape is compared, and the values are not.
func withoutPushMoment(text string) string {
	text = pushMoment.ReplaceAllString(text, `"$1":"-now-"`)
	return pushShort.ReplaceAllString(text, `your commit -now- is safe`)
}

// samePush asks both servers to send what is already committed and compares the
// answers, handing back what each said.
func samePush(t *testing.T, p *pair, body map[string]any) (string, string) {
	t.Helper()

	want := call(t, p.fromGo, http.MethodPost, "/api/v1/publish/push", body)
	got := call(t, p.fromRust, http.MethodPost, "/api/v1/publish/push", body)

	if want.Code != got.Code {
		t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s",
			want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{"Content-Type", "Cache-Control"} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: go %q, rust %q", header, a, b)
		}
	}
	a, b := withoutPushMoment(want.Body.String()), withoutPushMoment(got.Body.String())
	if a != b {
		t.Fatalf("the answers differ (%d vs %d)\n%s", want.Code, got.Code, differ(a, b))
	}
	// A commit hash is a contract even where its value is not: a full hash, not
	// an abbreviation.
	if strings.Contains(got.Body.String(), `"hash":"`) && !pushHash.MatchString(got.Body.String()) {
		t.Fatalf("a commit of the remote is not a full hash:\n%s", got.Body.String())
	}
	return want.Body.String(), got.Body.String()
}

// diverged gives each repository one commit the other does not have: theirs,
// pushed to the remote and then taken back out of this branch, and ours, made
// here and nowhere else. It hands back both hashes.
func diverged(t *testing.T, root, theirsPath, oursPath, theirs, ours string) (string, string) {
	t.Helper()
	writeFile(t, root, theirsPath, theirs)
	gitIn(t, root, "add", "--", theirsPath)
	gitIn(t, root, "commit", "-q", "-m", "theirs")
	remote := strings.TrimSpace(gitIn(t, root, "rev-parse", "HEAD"))
	gitIn(t, root, "push", "-q", "origin", "main")
	gitIn(t, root, "reset", "-q", "--hard", "HEAD^")

	writeFile(t, root, oursPath, ours)
	gitIn(t, root, "add", "--", oursPath)
	gitIn(t, root, "commit", "-q", "-m", "ours")
	return remote, strings.TrimSpace(gitIn(t, root, "rev-parse", "HEAD"))
}

// TestTheRustApiSaysThereIsNothingToPushWhenTheBranchIsOnTheRemote is the
// answer that stops a panel offering to send what is already sent.
func TestTheRustApiSaysThereIsNothingToPushWhenTheBranchIsOnTheRemote(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	// Asked to replay it: a repository that has nothing to send has nothing to
	// replay either, and says the same thing.
	answer, _ := samePush(t, p, map[string]any{"rebase": true})

	for _, want := range []string{
		`"code":"publish_failed"`,
		`"problem":{"code":"nothing_to_push","detail":"there is nothing to push"`,
		`"fix":"everything committed on main is already on origin"`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
	if strings.Contains(answer, `"done"`) {
		t.Fatalf("nothing was committed, yet the answer carries one:\n%s", answer)
	}

	// A field the route does not have is named rather than dropped: silently
	// ignoring one lets a client believe it is being honored.
	answer, _ = samePush(t, p, map[string]any{"rebase": true, "nope": true})
	for _, want := range []string{
		`"code":"invalid_request"`,
		`malformed body: json: unknown field \"nope\"`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
}

// TestTheRustApiPushesACommitTheRemoteDoesNotHave is the ordinary send: one
// commit made here, and the remote catches up to it.
func TestTheRustApiPushesACommitTheRemoteDoesNotHave(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	for _, root := range []string{p.goRoot, p.rustRoot} {
		writeFile(t, root, "content/posts/post-00/index.md", changedPost)
	}
	// Left unstaged on purpose: what is sent is what is committed, and this test
	// is about the send rather than about making the commit.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		gitIn(t, root, "commit", "-q", "-am", "a change")
	}

	answer, _ := samePush(t, p, map[string]any{})
	if !strings.Contains(answer, `"pushed":true`) {
		t.Fatalf("the push did not finish:\n%s", answer)
	}
	if strings.Contains(answer, `"rebased"`) || strings.Contains(answer, `"committed"`) {
		t.Fatalf("a push makes no commit and replays nothing:\n%s", answer)
	}

	for _, root := range []string{p.goRoot, p.rustRoot} {
		head := headOf(t, root)
		if remote := remoteHeadOf(t, root); remote != head {
			t.Fatalf("%s: remote = %s, branch = %s", root, remote, head)
		}
	}

	// Asked a second time there is nothing left to send, which is also the
	// check that the first answer was about a branch that had moved.
	answer, _ = samePush(t, p, map[string]any{"rebase": true})
	if !strings.Contains(answer, `"code":"nothing_to_push"`) {
		t.Fatalf("a second push was not refused as nothing to do:\n%s", answer)
	}
}

// TestTheRustApiWillNotPushAProjectWithNoRepository walks the three answers that
// come before a push can be attempted at all: no repository, no branch, no
// remote.
func TestTheRustApiWillNotPushAProjectWithNoRepository(t *testing.T) {
	p := newPair(t, 2)
	answer, _ := samePush(t, p, map[string]any{})
	for _, want := range []string{
		`"code":"publish_failed"`,
		`"problem":{"code":"not_a_repository","detail":"this project is not a git repository"}`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
	if strings.Contains(answer, `"fix"`) {
		t.Fatalf("there is nothing to fix about a project that has no repository:\n%s", answer)
	}
}

// TestTheRustApiWillNotPushFromADetachedHead is the checkout that has no branch
// to send.
func TestTheRustApiWillNotPushFromADetachedHead(t *testing.T) {
	p := newPairLike(t, 2, func(t *testing.T, root string) {
		publishing(t, root)
		gitIn(t, root, "checkout", "-q", "--detach")
	})
	answer, _ := samePush(t, p, map[string]any{})
	for _, want := range []string{
		`"problem":{"code":"detached_head","detail":"HEAD is not on a branch"`,
		`"fix":"check out a branch first, or create one here with 'git switch -c'"`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
}

// TestTheRustApiWillNotPushWithoutARemote is a repository with somewhere to
// commit and nowhere to send it.
func TestTheRustApiWillNotPushWithoutARemote(t *testing.T) {
	p := newPairLike(t, 2, func(t *testing.T, root string) {
		gitIn(t, root, "init", "-q")
		gitIn(t, root, "config", "user.name", "Kite Test")
		gitIn(t, root, "config", "user.email", "test@example.invalid")
		gitIn(t, root, "config", "commit.gpgsign", "false")
		gitIn(t, root, "add", "-A")
		gitIn(t, root, "commit", "-q", "-m", "initial")
	})
	answer, _ := samePush(t, p, map[string]any{})
	for _, want := range []string{
		`"problem":{"code":"no_remote","detail":"no remote to push to"`,
		// Git's angle brackets are escaped in a JSON body, as Go writes them.
		`"fix":"add one with 'git remote add origin \u003curl\u003e'"`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
}

// TestTheRustApiShowsWhatARemoteChangedBeforeReplayingIt is a remote that moved
// on, and an author who has not yet asked for their commit to be laid on top of
// it: what the remote has is reported, and nothing is rewritten.
func TestTheRustApiShowsWhatARemoteChangedBeforeReplayingIt(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	remote := map[string]string{}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		theirs, _ := diverged(t, root,
			"content/posts/post-01/index.md", "content/posts/post-00/index.md",
			"their words.\n", changedPost)
		remote[root] = theirs
	}

	answer, _ := samePush(t, p, map[string]any{})
	for _, want := range []string{
		`"code":"publish_failed"`,
		`"problem":{"code":"remote_moved"`,
		`"detail":"origin/main has 1 commit(s) this branch does not"`,
		`"fix":"your commit `,
		`"remote":{"upstream":"origin/main","behind":1,"commits":[{"hash":`,
		`"subject":"theirs"`,
		`"author":"Kite Test"`,
		`"rebase":true`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
	// A push that was refused rewrites nothing: the commit here is the one that
	// was made, and the remote still has its own.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if head := headOf(t, root); head == remote[root] {
			t.Fatalf("%s: the branch was moved by a refused push", root)
		}
		if got := remoteHeadOf(t, root); got != remote[root] {
			t.Fatalf("%s: the remote moved to %s, want %s", root, got, remote[root])
		}
	}
}

// TestTheRustApiReplaysTheOneCommitTheRemoteDidNotChange is the offer the panel
// makes when the remote changed other files: the commit is replayed on top of
// it, and what the remote had arrives on disk.
func TestTheRustApiReplaysTheOneCommitTheRemoteDidNotChange(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	remote := map[string]string{}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		theirs, _ := diverged(t, root,
			"content/posts/post-01/index.md", "content/posts/post-00/index.md",
			"their words.\n", changedPost)
		remote[root] = theirs
	}

	answer, _ := samePush(t, p, map[string]any{"rebase": true})
	for _, want := range []string{
		`"pushed":true`,
		`"rebased":true`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the answer does not say %s:\n%s", want, answer)
		}
	}
	if strings.Contains(answer, `"remote"`) {
		t.Fatalf("a replayed push has nothing left to explain:\n%s", answer)
	}

	for _, root := range []string{p.goRoot, p.rustRoot} {
		head := headOf(t, root)
		// The commit is the remote's, with this branch's one commit on top of
		// it: that is what a rebase leaves.
		if parent := strings.TrimSpace(gitIn(t, root, "rev-parse", "HEAD^")); parent != remote[root] {
			t.Fatalf("%s: the replayed commit sits on %s, want the remote's %s", root, parent, remote[root])
		}
		if got := remoteHeadOf(t, root); got != head {
			t.Fatalf("%s: remote = %s, branch = %s", root, got, head)
		}
		// What the remote wrote is on disk now, and what was published is what
		// was on disk before. Line endings are the working tree's business:
		// a checkout on Windows writes what core.autocrlf asks it to.
		if got := string(readFile(t, filepath.Join(root, "content/posts/post-01/index.md"))); strings.TrimSpace(got) != "their words." {
			t.Fatalf("%s: the remote's file is not on disk: %q", root, got)
		}
		if got := string(readFile(t, filepath.Join(root, "content/posts/post-00/index.md"))); strings.TrimSpace(got) != strings.TrimSpace(changedPost) {
			t.Fatalf("%s: the published file changed:\n%s", root, got)
		}
		// A publish leaves nothing half done: the index agrees with the branch.
		if dirty := strings.TrimSpace(gitIn(t, root, "status", "--porcelain", "--", "content")); dirty != "" {
			t.Fatalf("%s: the content is still dirty after a replay:\n%s", root, dirty)
		}
	}
}

// TestTheRustApiShowsTheFilesBothSidesChanged is the remote that changed what
// the unpushed commit changed: nothing can be replayed, and the remote's side of
// those files comes back for a person to read.
func TestTheRustApiShowsTheFilesBothSidesChanged(t *testing.T) {
	p := newPairLike(t, 2, publishing)
	for _, root := range []string{p.goRoot, p.rustRoot} {
		diverged(t, root,
			"content/posts/post-00/index.md", "content/posts/post-00/index.md",
			"their words.\n", changedPost)
	}

	answer, _ := samePush(t, p, map[string]any{"rebase": true})
	for _, want := range []string{
		`"problem":{"code":"remote_overlap"`,
		`"detail":"the remote also changed content/posts/post-00/index.md"`,
		`"overlap":["content/posts/post-00/index.md"]`,
		`"rebase":false`,
		`"blocked":{"code":"remote_overlap"`,
		`their words.`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
	// The commit that could not be replayed is still here, untouched.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if dirty := strings.TrimSpace(gitIn(t, root, "status", "--porcelain", "--", "content")); dirty != "" {
			t.Fatalf("%s: a refused replay changed the working tree:\n%s", root, dirty)
		}
	}
}

// TestTheRustApiReplaysOnlyASinglePublish is the rule that keeps a replay from
// standing in for a rebase nobody asked for: two unpushed commits are handed
// back to a terminal.
func TestTheRustApiReplaysOnlyASinglePublish(t *testing.T) {
	p := newPairLike(t, 3, publishing)
	for _, root := range []string{p.goRoot, p.rustRoot} {
		diverged(t, root,
			"content/posts/post-02/index.md", "content/posts/post-00/index.md",
			"their words.\n", changedPost)
		writeFile(t, root, "content/posts/post-01/index.md", changedPost)
		gitIn(t, root, "add", "--", "content/posts/post-01/index.md")
		gitIn(t, root, "commit", "-q", "-m", "another")
	}

	answer, _ := samePush(t, p, map[string]any{"rebase": true})
	for _, want := range []string{
		`"problem":{"code":"unpushed_commits"`,
		`"detail":"2 commits on this branch are not pushed yet, and only a single publish is replayed for you"`,
		`"fix":"rebase or merge in a terminal, then push"`,
	} {
		if !strings.Contains(answer, want) {
			t.Fatalf("the refusal does not say %s:\n%s", want, answer)
		}
	}
}
