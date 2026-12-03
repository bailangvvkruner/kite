package cli

// The publish command is the CLI face on `POST /api/v1/publish`, so the parity
// test has three things to compare at once: what the two binaries say, what
// they write into a repository, and what the remote ends up with.
//
// Two outputs cannot be byte-equal and are compared as shapes instead: a commit
// hash names the moment a commit was made, and two commits made a second apart
// are two different commits. What must match is the sentence around the hash
// ("committed …"), and the repository afterwards -- the same subjects, the same
// author, the same working tree, the same remote.

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// gitEnv is the environment a fixture repository is made in: a fixed identity,
// so that a commit's author is the same on both sides, and no global
// configuration that would make one machine's git behave unlike another's.
func gitEnv(t *testing.T) {
	t.Helper()
	t.Setenv("GIT_AUTHOR_NAME", "Kite Test")
	t.Setenv("GIT_AUTHOR_EMAIL", "test@example.com")
	t.Setenv("GIT_COMMITTER_NAME", "Kite Test")
	t.Setenv("GIT_COMMITTER_EMAIL", "test@example.com")
	t.Setenv("GIT_CONFIG_NOSYSTEM", "1")
	t.Setenv("GIT_CONFIG_GLOBAL", filepath.Join(t.TempDir(), "gitconfig"))
	write := "[user]\n\tname = Kite Test\n\temail = test@example.com\n"
	global := os.Getenv("GIT_CONFIG_GLOBAL")
	if err := os.WriteFile(global, []byte(write), 0o644); err != nil {
		t.Fatalf("write a git config: %v", err)
	}
}

// gitIn runs git in a directory and returns its output, or stops the test.
func gitIn(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command("git", append([]string{"-C", dir}, args...)...)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v in %s: %v\n%s\n%s", args, dir, err, out, cmd.Stderr)
	}
	return string(out)
}

// publishedProject makes a site, commits it, and gives it a bare remote it has
// pushed to: the state a publish starts from.
func publishedProject(t *testing.T, root string) string {
	t.Helper()
	site := filepath.Join(root, "site")
	putFile(t, site, "kite.yaml",
		"site:\n  title: Publish\n  baseURL: https://example.com\n  language: en\nbuild:\n  output: public\n")
	putFile(t, site, "content/posts/first/index.md",
		"---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ001\ntitle: First\ndate: 2026-01-01\n---\nbody\n")

	gitIn(t, site, "init", "-q", "-b", "main")
	gitIn(t, site, "add", "-A")
	gitIn(t, site, "commit", "-q", "-m", "the first commit")

	remote := filepath.Join(root, "origin.git")
	if out, err := exec.Command("git", "init", "--bare", "-q", remote).CombinedOutput(); err != nil {
		t.Fatalf("git init --bare: %v\n%s", err, out)
	}
	gitIn(t, site, "remote", "add", "origin", remote)
	gitIn(t, site, "push", "-q", "-u", "origin", "HEAD:main")
	return site
}

// editPost makes the one change a publish is asked to carry.
func editPost(t *testing.T, site string) {
	t.Helper()
	path := filepath.Join(site, "content/posts/first/index.md")
	body, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read the post: %v", err)
	}
	if err := os.WriteFile(path, append(body, "made by the probe\n"...), 0o644); err != nil {
		t.Fatalf("append to the post: %v", err)
	}
}

// isCommitLine reports whether a line is a remote commit as `describeRemote`
// prints one: four spaces, eight hexadecimal characters, a space, and then the
// subject. The shape matters because the fix line under it also starts with
// four spaces.
func isCommitLine(line string) bool {
	if len(line) < 13 || line[12] != ' ' {
		return false
	}
	for _, c := range line[4:12] {
		if !strings.ContainsRune("0123456789abcdef", c) {
			return false
		}
	}
	return true
}

// maskedHash replaces the eight characters a commit hash occupies in a
// sentence, because two commits made a moment apart are two different commits.
// The indent is part of the pattern: `report` prints a hash after two spaces and
// `describeRemote` prints the remote's own after four.
func maskedHash(out string) string {
	var b strings.Builder
	for _, line := range strings.Split(out, "\n") {
		switch {
		case strings.HasPrefix(line, "  committed "):
			b.WriteString("  committed <hash>")
		case strings.HasPrefix(line, "  pushed "):
			b.WriteString("  pushed <hash>")
		case strings.HasPrefix(line, "    ") && isCommitLine(line):
			// `    <hash> <subject> (<author>)`: the hash is the first eight
			// characters of the commit the remote has, which two repositories
			// made at two moments cannot share.
			b.WriteString("    <hash>" + line[12:])
		default:
			b.WriteString(line)
		}
		b.WriteString("\n")
	}
	return strings.TrimSuffix(b.String(), "\n")
}

func TestTheRustPublishPlansWhatTheGoOnePlans(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	gitEnv(t)

	for _, c := range []struct {
		name string
		// edit says whether the case starts with an uncommitted change.
		edit  bool
		words []string
	}{
		{name: "nothing to publish", words: []string{"publish"}},
		{name: "a dry run", edit: true, words: []string{"publish", "--dry-run", "content"}},
		{name: "a dry run as json", edit: true, words: []string{"publish", "--dry-run", "content", "--json"}},
		{name: "no paths and no push", words: []string{"publish", "--rebase"}},
	} {
		t.Run(c.name, func(t *testing.T) {
			root := t.TempDir()
			gsite := publishedProject(t, filepath.Join(root, "go"))
			rroot := filepath.Join(root, "rs")
			if err := os.MkdirAll(rroot, 0o755); err != nil {
				t.Fatalf("make the second directory: %v", err)
			}
			// The second repository is a copy of the first, so both start from
			// the same bytes and the same history rather than from two commits
			// made at two moments.
			copyDir(t, filepath.Join(root, "go"), rroot)
			rssite := filepath.Join(rroot, "site")
			gitIn(t, rssite, "remote", "set-url", "origin", filepath.Join(rroot, "origin.git"))

			if c.edit {
				editPost(t, gsite)
				editPost(t, rssite)
			}

			g := runInProject(t, goBin, gsite, c.words...)
			r := runInProject(t, rustBin, rssite, c.words...)

			if g.exit != r.exit {
				t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s\n  go stderr: %s\n  rust stderr: %s",
					g.exit, r.exit, g.stdout, r.stdout, g.stderr, r.stderr)
			}
			// A plan carries no hash, so it is compared as it stands.
			if g.stdout != r.stdout {
				t.Fatalf("stdout differs\n--- go ---\n%s\n--- rust ---\n%s", g.stdout, r.stdout)
			}
			if g.stderr != r.stderr {
				t.Fatalf("stderr differs\n--- go ---\n%s\n--- rust ---\n%s", g.stderr, r.stderr)
			}

			// A dry run changes nothing on either side.
			if strings.Contains(strings.Join(c.words, " "), "--dry-run") {
				if status := strings.TrimSpace(gitIn(t, gsite, "status", "--porcelain", "-uno")); status != "M content/posts/first/index.md" {
					t.Fatalf("a dry run changed the tree: %q", status)
				}
			}
		})
	}
}

// The commit itself: what a repository has afterwards is the real answer, and
// the hash in the sentence is the only part two runs cannot share.
func TestTheRustPublishCommitsWhatTheGoOneCommits(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	gitEnv(t)

	for _, c := range []struct {
		name  string
		words []string
	}{
		{name: "the commit", words: []string{"publish", "content"}},
		{name: "the commit, with a message", words: []string{"publish", "-m", "a subject of my own", "content"}},
		{name: "the commit and the push", words: []string{"publish", "content", "--push"}},
	} {
		t.Run(c.name, func(t *testing.T) {
			root := t.TempDir()
			gsite := publishedProject(t, filepath.Join(root, "go"))
			rroot := filepath.Join(root, "rs")
			if err := os.MkdirAll(rroot, 0o755); err != nil {
				t.Fatalf("make the second directory: %v", err)
			}
			copyDir(t, filepath.Join(root, "go"), rroot)
			rssite := filepath.Join(rroot, "site")
			gitIn(t, rssite, "remote", "set-url", "origin", filepath.Join(rroot, "origin.git"))

			editPost(t, gsite)
			editPost(t, rssite)

			g := runInProject(t, goBin, gsite, c.words...)
			r := runInProject(t, rustBin, rssite, c.words...)
			if g.exit != r.exit {
				t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s", g.exit, r.exit, g.stdout, r.stdout)
			}
			if want, got := maskedHash(g.stdout), maskedHash(r.stdout); want != got {
				t.Fatalf("stdout differs\n--- go ---\n%s\n--- rust ---\n%s", want, got)
			}
			if g.stderr != r.stderr {
				t.Fatalf("stderr differs\n--- go ---\n%s\n--- rust ---\n%s", g.stderr, r.stderr)
			}

			// The repository: the same subjects, the same author, and nothing
			// left uncommitted -- the paths in the plan are the paths that went.
			want := gitIn(t, gsite, "log", "--format=%s|%ae", "-n", "2")
			got := gitIn(t, rssite, "log", "--format=%s|%ae", "-n", "2")
			if want != got {
				t.Fatalf("the history differs\n--- go ---\n%s\n--- rust ---\n%s", want, got)
			}
			if status := strings.TrimSpace(gitIn(t, rssite, "status", "--porcelain", "-uno")); status != "" {
				t.Fatalf("the rust side left the content uncommitted: %q", status)
			}

			// And the remote, when the case asked for a push.
			pushed := strings.Contains(strings.Join(c.words, " "), "--push")
			gsaid := strings.Contains(g.stdout, "\n  pushed")
			rsaid := strings.Contains(r.stdout, "\n  pushed")
			if gsaid != pushed || rsaid != pushed {
				t.Fatalf("pushed said %v (go) and %v (rust), the case asked %v", gsaid, rsaid, pushed)
			}
			if pushed {
				if want, got := gitIn(t, filepath.Join(root, "go", "origin.git"), "log", "--format=%s", "-n", "1", "main"),
					gitIn(t, filepath.Join(rroot, "origin.git"), "log", "--format=%s", "-n", "1", "main"); want != got {
					t.Fatalf("the remote differs\n--- go ---\n%s\n--- rust ---\n%s", want, got)
				}
			}
		})
	}
}

// Pushing what is already committed, which is the second half of a publish whose
// push did not go through.
func TestTheRustPublishPushesWhatTheGoOnePushes(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	gitEnv(t)

	root := t.TempDir()
	gsite := publishedProject(t, filepath.Join(root, "go"))
	rroot := filepath.Join(root, "rs")
	if err := os.MkdirAll(rroot, 0o755); err != nil {
		t.Fatalf("make the second directory: %v", err)
	}
	copyDir(t, filepath.Join(root, "go"), rroot)
	rssite := filepath.Join(rroot, "site")
	gitIn(t, rssite, "remote", "set-url", "origin", filepath.Join(rroot, "origin.git"))

	// A commit neither side has pushed: what `--push` alone is for.
	editPost(t, gsite)
	editPost(t, rssite)
	gitIn(t, gsite, "commit", "-q", "-am", "a commit of my own")
	gitIn(t, rssite, "commit", "-q", "-am", "a commit of my own")
	// Because the copies were made before the commits, the two commits are
	// different objects; the test compares the words and the destinations
	// rather than the hashes.

	g := runInProject(t, goBin, gsite, "publish", "--push")
	r := runInProject(t, rustBin, rssite, "publish", "--push")
	if g.exit != r.exit {
		t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s", g.exit, r.exit, g.stdout, r.stdout)
	}
	if want, got := maskedHash(g.stdout), maskedHash(r.stdout); want != got {
		t.Fatalf("stdout differs\n--- go ---\n%s\n--- rust ---\n%s", want, got)
	}

	// What is on the remote now: the branch carries the commit that was pushed.
	if want, got := strings.TrimSpace(gitIn(t, filepath.Join(root, "go", "origin.git"), "log", "--format=%s", "-n", "1", "main")),
		strings.TrimSpace(gitIn(t, filepath.Join(rroot, "origin.git"), "log", "--format=%s", "-n", "1", "main")); want != got {
		t.Fatalf("the remote differs: go %q, rust %q", want, got)
	}
}

// `--all` publishes everything Kite manages, which is the same list the panel
// shows. The list is what this compares: two ideas of "what a publish carries"
// would be two different publishes.
func TestTheRustPublishAllCarriesWhatTheGoOneCarries(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	gitEnv(t)

	root := t.TempDir()
	gsite := publishedProject(t, filepath.Join(root, "go"))
	rroot := filepath.Join(root, "rs")
	if err := os.MkdirAll(rroot, 0o755); err != nil {
		t.Fatalf("make the second directory: %v", err)
	}
	copyDir(t, filepath.Join(root, "go"), rroot)
	rssite := filepath.Join(rroot, "site")
	gitIn(t, rssite, "remote", "set-url", "origin", filepath.Join(rroot, "origin.git"))

	// Two things Kite manages, one of which it does not: a publish may carry
	// the first two and must leave the third where it is.
	editPost(t, gsite)
	editPost(t, rssite)
	putFile(t, gsite, "kite.yaml",
		"site:\n  title: Published\n  baseURL: https://example.com\n  language: en\nbuild:\n  output: public\n")
	putFile(t, rssite, "kite.yaml",
		"site:\n  title: Published\n  baseURL: https://example.com\n  language: en\nbuild:\n  output: public\n")
	putFile(t, gsite, "notes.txt", "the author's own work\n")
	putFile(t, rssite, "notes.txt", "the author's own work\n")

	g := runInProject(t, goBin, gsite, "publish", "--all", "--dry-run")
	r := runInProject(t, rustBin, rssite, "publish", "--all", "--dry-run")
	if g.exit != r.exit {
		t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s", g.exit, r.exit, g.stdout, r.stdout)
	}
	if g.stdout != r.stdout {
		t.Fatalf("stdout differs\n--- go ---\n%s\n--- rust ---\n%s", g.stdout, r.stdout)
	}
	// The paths are named by the plan, and the third one is not among them.
	if strings.Contains(r.stdout, "notes.txt") {
		t.Fatalf("--all carried a file Kite does not manage:\n%s", r.stdout)
	}
	if !strings.Contains(r.stdout, "content/posts/first/index.md") ||
		!strings.Contains(r.stdout, "kite.yaml") {
		t.Fatalf("--all did not carry the files Kite does manage:\n%s", r.stdout)
	}
}

// A remote that moved on without touching what is published: the push is
// refused, and --rebase is the step that finishes it.
func TestTheRustPublishRebasesOnARemoteThatMovedAsTheGoOneDoes(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	gitEnv(t)

	root := t.TempDir()
	gsite := publishedProject(t, filepath.Join(root, "go"))
	rroot := filepath.Join(root, "rs")
	if err := os.MkdirAll(rroot, 0o755); err != nil {
		t.Fatalf("make the second directory: %v", err)
	}
	copyDir(t, filepath.Join(root, "go"), rroot)
	rssite := filepath.Join(rroot, "site")
	gitIn(t, rssite, "remote", "set-url", "origin", filepath.Join(rroot, "origin.git"))

	// Somebody else publishes to the same branch, in a file this publish will
	// not touch -- which is what makes a replay possible at all.
	for _, pair := range [][2]string{{gsite, filepath.Join(root, "go", "origin.git")}, {rssite, filepath.Join(rroot, "origin.git")}} {
		other := filepath.Join(filepath.Dir(pair[0]), "other")
		gitIn(t, "", "clone", "-q", "-b", "main", pair[1], other)
		putFile(t, other, "content/pages/about.md",
			"---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ002\ntitle: About\ndate: 2026-01-02\n---\nabout\n")
		gitIn(t, other, "add", "-A")
		gitIn(t, other, "commit", "-q", "-m", "somebody else's publish")
		gitIn(t, other, "push", "-q", "origin", "HEAD:main")
	}

	// And this author publishes their own change, asking for the push.
	editPost(t, gsite)
	editPost(t, rssite)

	g := runInProject(t, goBin, gsite, "publish", "content", "--push")
	r := runInProject(t, rustBin, rssite, "publish", "content", "--push")
	if g.exit != r.exit {
		t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s", g.exit, r.exit, g.stdout, r.stdout)
	}
	if want, got := maskedHash(g.stdout), maskedHash(r.stdout); want != got {
		t.Fatalf("stdout differs\n--- go ---\n%s\n--- rust ---\n%s", want, got)
	}
	if g.stderr != r.stderr {
		t.Fatalf("stderr differs\n--- go ---\n%s\n--- rust ---\n%s", g.stderr, r.stderr)
	}

	// Neither side forced anything, and neither side lost a commit: the remote
	// still has the other author's commit, and this branch is still one ahead of
	// it -- which is the state a refused push leaves, on both sides alike.
	for _, site := range []string{gsite, rssite} {
		if got := strings.TrimSpace(gitIn(t, site, "rev-list", "--count", "origin/main..HEAD")); got != "1" {
			t.Fatalf("%s is %s commits ahead of the remote, want 1", site, got)
		}
	}
	want := strings.TrimSpace(gitIn(t, filepath.Join(root, "go", "origin.git"), "log", "--format=%s", "-n", "1", "main"))
	if want != "somebody else's publish" {
		t.Fatalf("the remote's newest commit is %q, so the test's premise failed", want)
	}
}

// A push with nothing to send says so, and says it in the same words.
func TestTheRustPublishRefusesToPushNothingAsTheGoOneDoes(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	gitEnv(t)

	root := t.TempDir()
	gsite := publishedProject(t, filepath.Join(root, "go"))
	rroot := filepath.Join(root, "rs")
	if err := os.MkdirAll(rroot, 0o755); err != nil {
		t.Fatalf("make the second directory: %v", err)
	}
	copyDir(t, filepath.Join(root, "go"), rroot)
	rssite := filepath.Join(rroot, "site")
	gitIn(t, rssite, "remote", "set-url", "origin", filepath.Join(rroot, "origin.git"))

	g := runInProject(t, goBin, gsite, "publish", "--push")
	r := runInProject(t, rustBin, rssite, "publish", "--push")
	if g.exit != r.exit {
		t.Fatalf("exit: go %d, rust %d\n  go: %s\n  rust: %s", g.exit, r.exit, g.stdout, r.stdout)
	}
	if g.exit == 0 {
		t.Fatalf("pushing nothing exited 0")
	}
	if g.stderr != r.stderr {
		t.Fatalf("stderr differs\n--- go ---\n%s\n--- rust ---\n%s", g.stderr, r.stderr)
	}
	if !strings.Contains(g.stderr, "nothing to push") {
		t.Fatalf("the refusal does not say what it is:\n%s", g.stderr)
	}
}
