package index_test

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/content"
	"github.com/kite-plus/kite/internal/index"
)

// The dump test proves the two implementations read the same rows, and the
// verify test proves they agree about when a row is stale. This one covers the
// third way they meet: the same files indexed by each side in turn must leave
// the same database behind, column for column, because whichever writer ran
// last decides what every reader sees next.
//
// Only the moment of the pass is masked. It is the one value both runs are
// entitled to differ on -- `indexed_at_ns` is the time the pass started -- and
// everything else has to agree, so every column is compared and the mask
// refuses to run over a row it did not mean to touch.
func TestTheRustWriterWritesTheSameIndex(t *testing.T) {
	bin := os.Getenv("KITE_RUST_INDEX_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_INDEX_BIN=rust/target/debug/kite-index to compare writers")
	}

	t.Run("with content", func(t *testing.T) {
		// ÉTÉ is a term whose upper case letters are not ASCII. The Go side
		// folds only A to Z, so its slug keeps the accents and folds the T; a
		// writer that folded with Unicode would answer `été` instead and put
		// two terms on one page. The fixture carries it beside the ASCII
		// spellings, because a dump that never saw one would pass while the
		// sides disagreed about every tag that does.
		accented, accentedSlug := "\u00C9T\u00C9", "\u00C9t\u00C9"

		root := t.TempDir()
		dirs := []string{filepath.Join(root, "go"), filepath.Join(root, "rust")}
		when := time.Date(2026, 1, 2, 3, 4, 5, 0, time.UTC)
		type source struct {
			rel  string
			body string
		}
		files := []source{
			{"kite.yaml", "site:\n  title: Parity\n  baseURL: https://example.com\nbuild:\n  pageSize: 3\n"},
			{"content/posts/a/index.md", post(idA, "Accented", "accented",
				"tags: ["+accented+", GO]", "categories: [Notes]")},
			{"content/posts/b/index.md", post(idB, "Lower", "lower", "tags: [\u00E9t\u00E9, go, C++]")},
			{"content/posts/c/index.md", post(idC, "Spaced", "spaced", "tags: [Web Dev]")},
		}
		for _, dir := range dirs {
			for _, file := range files {
				path := filepath.Join(dir, filepath.FromSlash(file.rel))
				write(t, dir, file.rel, file.body)
				// The index records each file's mtime, and the two copies are
				// written a few milliseconds apart. One fixed instant makes the
				// two dumps comparable without masking a column that is
				// supposed to agree.
				if err := os.Chtimes(path, when, when); err != nil {
					t.Fatalf("Chtimes %s: %v", path, err)
				}
			}
		}

		// Go writes the index of the first copy.
		ix, err := index.Open(dirs[0], content.DefaultRegistry())
		if err != nil {
			t.Fatalf("Open: %v", err)
		}
		stats, err := ix.Reconcile(context.Background())
		if err != nil {
			t.Fatalf("Reconcile: %v", err)
		}
		if stats.Scanned != 3 || stats.Indexed != 3 {
			t.Fatalf("stats = %+v, want three files indexed", stats)
		}
		fromGo := dumpIndex(t, ix.DB())
		if err := ix.Close(); err != nil {
			t.Fatal(err)
		}

		// Rust writes the index of the second copy from the same bytes.
		if out, err := exec.Command(bin, "write", dirs[1]).CombinedOutput(); err != nil {
			t.Fatalf("%s write %s: %v\n%s", filepath.Base(bin), dirs[1], err, out)
		}
		// Go reads the database Rust wrote: the rows are compared through the
		// same queries the dump test uses, so a schema either side could not
		// open fails here rather than in a reader that expects it.
		assertSameDump(t, maskIndexedAt(t, fromGo), maskIndexedAt(t, rustDump(t, bin, dirs[1])))

		// The fixture has to have produced the row this test is about, or a
		// writer that folded no case at all would go unnoticed.
		want := fmt.Sprintf(`row s%q s"tags" s%q s%q i0`, idA, accented, accentedSlug)
		if !strings.Contains(fromGo, want) {
			t.Fatalf("the go index is missing %s\n%s", want, fromGo)
		}
	})

	// A tree with a checkout behind it is the case the whole of git.go exists
	// for: the stat walk alone would skip a row that a checkout replaced, so the
	// fixture is built to make stat say "current" when the bytes are not.
	t.Run("after a checkout", func(t *testing.T) {
		root := t.TempDir()
		dirs := []string{filepath.Join(root, "go"), filepath.Join(root, "rust")}
		when := time.Date(2026, 1, 2, 3, 4, 5, 0, time.UTC)

		// Two revisions of one post of exactly the same length, written at the
		// same instant. A checkout leaves the size and the mtime it had, so
		// only the diff between the commits can tell that anything changed.
		one := post(idA, "Alpha", "alpha", "tags: [One]")
		two := post(idA, "Alpha", "alpha", "tags: [Two]")
		if len(one) != len(two) {
			t.Fatalf("the two revisions differ in length: %d and %d bytes", len(one), len(two))
		}

		for _, dir := range dirs {
			write(t, dir, "kite.yaml", "site:\n  title: Parity\n  baseURL: https://example.com\n")
			// The index itself is derived, and a project keeps it out of git:
			// a commit that carried it would differ between the two copies for
			// no reason but the moment each pass ran.
			write(t, dir, ".gitignore", ".kite/\n")
			write(t, dir, "content/posts/a/index.md", one)
			stamp(t, filepath.Join(dir, "content/posts/a/index.md"), when)
			commit(t, dir, "one")
		}

		// The index remembers the first commit, on both sides.
		ix, err := index.Open(dirs[0], content.DefaultRegistry())
		if err != nil {
			t.Fatalf("Open: %v", err)
		}
		if _, err := ix.Reconcile(context.Background()); err != nil {
			t.Fatalf("Reconcile: %v", err)
		}
		if err := ix.Close(); err != nil {
			t.Fatal(err)
		}
		if out, err := exec.Command(bin, "write", dirs[1]).CombinedOutput(); err != nil {
			t.Fatalf("%s write %s: %v\n%s", filepath.Base(bin), dirs[1], err, out)
		}

		// A checkout: the file has new bytes, the same length and the same
		// timestamp, and a new commit names them. The new blob is written
		// into git's index directly, because `git add` trusts git's own stat
		// cache and would miss a same-size, same-mtime rewrite -- which is
		// exactly what a checkout is allowed to leave behind, and the reason
		// the diff exists at all.
		for _, dir := range dirs {
			write(t, dir, "content/posts/a/index.md", two)
			stamp(t, filepath.Join(dir, "content/posts/a/index.md"), when)
			stageBlob(t, dir, "content/posts/a/index.md")
			commit(t, dir, "two")
		}

		ix, err = index.Open(dirs[0], content.DefaultRegistry())
		if err != nil {
			t.Fatalf("Open: %v", err)
		}
		if _, err := ix.Reconcile(context.Background()); err != nil {
			t.Fatalf("Reconcile: %v", err)
		}
		fromGo := dumpIndex(t, ix.DB())
		if err := ix.Close(); err != nil {
			t.Fatal(err)
		}

		if out, err := exec.Command(bin, "write", dirs[1]).CombinedOutput(); err != nil {
			t.Fatalf("%s write %s: %v\n%s", filepath.Base(bin), dirs[1], err, out)
		}
		fromRust := rustDump(t, bin, dirs[1])

		// The checkout has to be in the answer, or both sides would agree
		// while neither noticed it.
		want := fmt.Sprintf(`row s%q s"tags" s"Two" s"two" i0`, idA)
		if !strings.Contains(fromGo, want) {
			t.Fatalf("the go index did not re-read the checked-out file, no %s\n%s", want, fromGo)
		}
		assertSameDump(t, maskIndexedAt(t, fromGo), maskIndexedAt(t, fromRust))
	})
}

// commit records the tree as it stands, so that a later `git diff` has two
// commits to compare.
//
// The two copies this test builds have to produce the *same* commit ids, or the
// `meta` table would differ on a value neither side is allowed to invent: `git
// head` is part of the read model. A fixed author, committer and date make an
// identical history hash identically, which is how git is supposed to work.
func commit(t *testing.T, dir, message string) {
	t.Helper()
	for _, args := range [][]string{
		{"init", "-q", "-b", "main"},
		{"add", "-A"},
		{"commit", "-qm", message},
	} {
		cmd := exec.Command("git", append([]string{"-C", dir}, args...)...)
		cmd.Env = append(os.Environ(),
			"GIT_AUTHOR_NAME=Kite", "GIT_AUTHOR_EMAIL=kite@example.com",
			"GIT_COMMITTER_NAME=Kite", "GIT_COMMITTER_EMAIL=kite@example.com",
			"GIT_AUTHOR_DATE=2026-01-02T03:04:05+0000",
			"GIT_COMMITTER_DATE=2026-01-02T03:04:05+0000",
		)
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
}

// stamp gives a file one fixed mtime, so that a copy written a few milliseconds
// later turns out identical to the index's memory of it.
func stamp(t *testing.T, path string, when time.Time) {
	t.Helper()
	if err := os.Chtimes(path, when, when); err != nil {
		t.Fatalf("Chtimes %s: %v", path, err)
	}
}

// stageBlob puts the file's current bytes into git's index without asking
// git's stat cache whether anything changed.
//
// `git add` compares stat first and skips the hash, and a checkout may leave a
// file whose size and mtime are the ones git recorded. Staging the blob
// directly is what a checkout does to git's index, so the fixture reproduces a
// checkout rather than a working-tree edit.
func stageBlob(t *testing.T, dir, rel string) {
	t.Helper()
	body, err := os.ReadFile(filepath.Join(dir, filepath.FromSlash(rel)))
	if err != nil {
		t.Fatal(err)
	}
	cmd := exec.Command("git", "-C", dir, "hash-object", "-w", "--stdin")
	cmd.Stdin = bytes.NewReader(body)
	out, err := cmd.Output()
	if err != nil {
		t.Fatalf("hash-object %s: %v", rel, err)
	}
	runGit(t, dir, "update-index", "--cacheinfo", "100644,"+strings.TrimSpace(string(out))+","+rel)
}

func runGit(t *testing.T, dir string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", append([]string{"-C", dir}, args...)...)
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
}

// maskIndexedAt replaces the `files.indexed_at_ns` value of each row with `i~`.
//
// It walks the dump by table so that it cannot mask an integer that merely
// looks like the last field of some other row: the value it replaces is the
// fifth of the five columns `files` names, and no path or hash in the fixtures
// holds a space, so the last field of a `files` row is that column.
func maskIndexedAt(t *testing.T, dump string) string {
	t.Helper()
	lines := strings.Split(dump, "\n")
	table := ""
	for i, line := range lines {
		switch {
		case strings.HasPrefix(line, "table "):
			fields := strings.Fields(line)
			if len(fields) != 3 {
				t.Fatalf("cannot read table line %q", line)
			}
			table = fields[1]
		case table == "files" && strings.HasPrefix(line, "row "):
			at := strings.LastIndex(line, " ")
			if at < 0 || !strings.HasPrefix(line[at+1:], "i") {
				t.Fatalf("the last field of %q is not an integer", line)
			}
			lines[i] = line[:at] + " i~"
		}
	}
	return strings.Join(lines, "\n")
}
