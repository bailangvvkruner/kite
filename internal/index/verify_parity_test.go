package index_test

import (
	"context"
	"database/sql"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/index"
)

// The dump test proves the two implementations read the same rows. This one
// proves they agree about *when a row is out of date*, which is the decision that
// decides what gets re-read on every `kite index` — and the one place where a
// disagreement would be invisible: the index would still be correct, just
// rebuilt more often, until the day it was rebuilt less often than it should be.
//
// Rust is asked which files it considers stale; Go is then actually run, and the
// rows whose indexed_at_ns moved are the files it re-read. The two sets have to
// match, including the empty case.
func TestTheRustReaderAgreesAboutWhatIsStale(t *testing.T) {
	bin := os.Getenv("KITE_RUST_INDEX_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_INDEX_BIN=rust/target/debug/kite-index to compare readers")
	}

	root, types := newProject(t)
	alpha := filepath.Join(root, filepath.FromSlash("content/posts/a/index.md"))
	beta := filepath.Join(root, filepath.FromSlash("content/posts/b/index.md"))
	write(t, root, "content/posts/a/index.md", post(idA, "Alpha", "alpha", "tags: [Go]"))
	write(t, root, "content/posts/b/index.md", post(idB, "Beta", "beta"))

	// Freshly written files are inside the racy window, so the first index would
	// re-read everything and the empty case would prove nothing. Ageing them
	// first makes the opening move a real no-op.
	older := time.Now().Add(-2 * time.Hour)
	for _, path := range []string{alpha, beta} {
		if err := os.Chtimes(path, older, older); err != nil {
			t.Fatal(err)
		}
	}

	ix := openIndex(t, root, types)
	t.Cleanup(func() { _ = ix.Close() })
	if _, err := ix.Reconcile(context.Background()); err != nil {
		t.Fatalf("Reconcile: %v", err)
	}

	// Each step leaves the index settled, so the next one starts from a state
	// where "nothing changed" really means nothing changed.
	steps := []struct {
		name     string
		wantNoOp bool
		mutate   func(t *testing.T)
	}{
		{"nothing changed", true, func(*testing.T) {}},

		{"a file was touched but not edited", false, func(t *testing.T) {
			older := time.Now().Add(-3 * time.Hour)
			if err := os.Chtimes(alpha, older, older); err != nil {
				t.Fatal(err)
			}
		}},

		{"a file gained content", false, func(t *testing.T) {
			write(t, root, "content/posts/a/index.md", post(idA, "Alpha", "alpha", "tags: [Go]", "summary: now with a summary"))
		}},

		{"a file was written too recently to trust", false, func(t *testing.T) {
			now := time.Now()
			if err := os.Chtimes(beta, now, now); err != nil {
				t.Fatal(err)
			}
		}},

		{"a file is gone", false, func(t *testing.T) {
			if err := os.Remove(beta); err != nil {
				t.Fatal(err)
			}
		}},
	}

	for _, step := range steps {
		t.Run(step.name, func(t *testing.T) {
			step.mutate(t)
			reread, _ := assertReadsAgree(t, ix, bin, root)
			if step.wantNoOp && reread != 0 {
				t.Fatalf("nothing changed, yet Go re-read %d file(s)", reread)
			}
			if !step.wantNoOp && reread == 0 {
				t.Fatalf("something changed, yet Go re-read nothing")
			}
		})
	}
}

// assertReadsAgree compares Rust's verdicts against what Go's reconcile actually
// does, in one pass: stat the rows, ask Rust, snapshot, reconcile, snapshot. It
// returns how many rows Go re-read and how many it dropped.
func assertReadsAgree(t *testing.T, ix *index.Index, bin, root string) (reread, removed int) {
	t.Helper()
	verdicts := rustVerdicts(t, bin, root)

	before := indexedAt(t, ix.DB())
	if _, err := ix.Reconcile(context.Background()); err != nil {
		t.Fatalf("Reconcile: %v", err)
	}
	after := indexedAt(t, ix.DB())

	var wantReread, wantRemoved []string
	for path, verdict := range verdicts {
		switch verdict {
		case "missing":
			wantRemoved = append(wantRemoved, path)
		case "current":
			// Nothing to assert beyond "Go must not touch it", below.
		default:
			wantReread = append(wantReread, path)
		}
	}
	for path := range verdicts {
		if verdicts[path] == "current" {
			if _, reread := changed(path, before, after); reread {
				t.Fatalf("rust says %s is current, Go re-read it", path)
			}
		}
	}

	var gotReread, gotRemoved []string
	for path, was := range before {
		now, stillThere := after[path]
		switch {
		case !stillThere:
			gotRemoved = append(gotRemoved, path)
		case now != was:
			gotReread = append(gotReread, path)
		}
	}

	slices.Sort(wantReread)
	slices.Sort(gotReread)
	slices.Sort(wantRemoved)
	slices.Sort(gotRemoved)

	if !slices.Equal(wantReread, gotReread) {
		t.Fatalf("re-read set differs\n  rust: %v %v\n  go:   %v %v", wantReread, verdicts, gotReread, after)
	}
	if !slices.Equal(wantRemoved, gotRemoved) {
		t.Fatalf("removed set differs\n  rust: %v\n  go:   %v", wantRemoved, gotRemoved)
	}
	t.Logf("agree: %d re-read, %d removed, %d untouched", len(gotReread), len(gotRemoved), len(verdicts)-len(gotReread)-len(gotRemoved))
	return len(gotReread), len(gotRemoved)
}

func changed(path string, before, after map[string]int64) (int64, bool) {
	was, ok := before[path]
	if !ok {
		return 0, false
	}
	now, stillThere := after[path]
	return now, stillThere && now != was
}

// rustVerdicts runs the Rust reader and returns its one-word verdict per path.
func rustVerdicts(t *testing.T, bin, root string) map[string]string {
	t.Helper()
	out, err := exec.Command(bin, "verify", root).Output()
	if err != nil {
		var stderr string
		// errors.As, not a type assertion: an *exec.ExitError that comes
		// wrapped still carries the stderr, and a type assertion would quietly
		// drop it -- errorlint says so, and it is right.
		var exit *exec.ExitError
		if errors.As(err, &exit) {
			stderr = string(exit.Stderr)
		}
		t.Fatalf("%s verify %s: %v\n%s", filepath.Base(bin), root, err, stderr)
	}

	verdicts := make(map[string]string)
	for _, line := range strings.Split(strings.TrimSpace(string(out)), "\n") {
		if line == "" {
			continue
		}
		verdict, path, ok := strings.Cut(line, " ")
		if !ok {
			t.Fatalf("cannot read verdict line %q", line)
		}
		switch verdict {
		case "current", "size", "mtime", "racy", "missing":
		default:
			t.Fatalf("unknown verdict %q in line %q", verdict, line)
		}
		verdicts[filepath.FromSlash(path)] = verdict
	}
	return verdicts
}

func indexedAt(t *testing.T, db *sql.DB) map[string]int64 {
	t.Helper()
	rows, err := db.Query(`SELECT path, indexed_at_ns FROM files`)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = rows.Close() }()

	out := make(map[string]int64)
	for rows.Next() {
		var (
			path string
			at   int64
		)
		if err := rows.Scan(&path, &at); err != nil {
			t.Fatal(err)
		}
		out[filepath.FromSlash(path)] = at
	}
	if err := rows.Err(); err != nil {
		t.Fatal(err)
	}
	return out
}
