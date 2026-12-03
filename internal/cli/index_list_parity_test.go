package cli

// The command line's own two commands over the index: the pass that writes it,
// and the listing that reads it back.
//
// These are the first parity checks that run in a project rather than at the
// repository root, and the first ones that have to do the same sequence twice:
// a listing is only worth comparing when both sides have the same cache under
// it, so each binary walks the same script -- a first pass, a second that finds
// nothing, an add, a delete, a page and its continuation -- in its own copy of
// one project.

import (
	"bytes"
	"database/sql"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	_ "modernc.org/sqlite"
)

// indexDuration matches the one field of an index report that two runs cannot
// share: how long the pass took.
var indexDuration = regexp.MustCompile(`\((\d+(?:\.\d+)?(?:ns|碌s|ms|s))\)`)

// aListingProject writes a project to `dir`: a config, a theme, and three items
// whose dates, tags and bodies differ enough that a listing has something to
// sort and something to page.
func aListingProject(t *testing.T, dir string) {
	t.Helper()

	putFile(t, dir, "kite.yaml", `site:
  title: Listing
  baseURL: http://localhost:1717
  language: en

content:
  store: file
  dir: content

build:
  output: public
`)
	putFile(t, dir, "themes/default/theme.yaml", "name: default\n")
	putFile(t, dir, "themes/default/single.html",
		"<!doctype html><title>{{ page.title }}</title>{{ page.content }}\n")
	putFile(t, dir, "themes/default/list.html",
		"<!doctype html><title>{{ page.title }}</title>\n")
	putFile(t, dir, "themes/default/home.html", "<!doctype html><title>{{ site.title }}</title>\n")

	putFile(t, dir, "content/pages/about.md", `---
id: 01J8KQ2P3R4S5T6V7W8X9YZ900
title: About
date: 2026-12-01T13:49:02Z
---

About this site.
`)
	putFile(t, dir, "content/posts/first/index.md", `---
id: 01J8KQ2P3R4S5T6V7W8X9YZ901
title: First
date: 2026-12-01T13:49:02Z
tags: [alpha, beta]
---

The first post, which has a body.
`)
	putFile(t, dir, "content/posts/second/index.md", `---
id: 01J8KQ2P3R4S5T6V7W8X9YZ902
title: Second
date: 2026-11-20T10:00:00Z
tags: [beta]
cover: /uploads/cover.png
pinned: true
weight: 8.0
---

The second post.
`)
}

func putFile(t *testing.T, root, name, body string) {
	t.Helper()
	path := filepath.Join(root, filepath.FromSlash(name))
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatalf("mkdir for %s: %v", name, err)
	}
	if err := os.WriteFile(path, []byte(body), 0o644); err != nil {
		t.Fatalf("writing %s: %v", name, err)
	}
}

// runIn runs one binary in a directory, which is what makes a command that
// reads the project it is standing in comparable at all.
func runInProject(t *testing.T, bin, dir string, args ...string) result {
	t.Helper()

	var stdout, stderr bytes.Buffer
	cmd := exec.Command(bin, args...)
	cmd.Dir = dir
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr

	exit := 0
	if err := cmd.Run(); err != nil {
		var exitErr *exec.ExitError
		if !errors.As(err, &exitErr) {
			t.Fatalf("running %s %v in %s: %v", bin, args, dir, err)
		}
		exit = exitErr.ExitCode()
	}
	return result{stdout: stdout.String(), stderr: stderr.String(), exit: exit}
}

// bothBinaries are the two builds this file compares, or a skip.
func bothBinaries(t *testing.T) (goBin, rustBin string) {
	t.Helper()
	goBin, rustBin = os.Getenv("KITE_GO_BIN"), os.Getenv("KITE_RUST_BIN")
	if goBin == "" || rustBin == "" {
		t.Skip("KITE_GO_BIN and KITE_RUST_BIN must both be set; run `make parity`")
	}
	return goBin, rustBin
}

// script is the sequence both binaries run, recorded as one log of answers.
//
// The sequence is the test: a second pass over an unchanged tree, an add, a
// delete, and a page that continues another are each a way an indexer can be
// wrong that one call over a fresh project would not show.
func script(t *testing.T, bin, dir string) []string {
	t.Helper()

	var log []string
	say := func(step string, r result) {
		log = append(log,
			"== "+step,
			fmt.Sprintf("exit %d", r.exit),
			strings.TrimRight(r.stdout, "\n"),
			strings.TrimRight(r.stderr, "\n"),
		)
	}

	say("first index", runInProject(t, bin, dir, "index"))
	say("index again", runInProject(t, bin, dir, "index"))

	putFile(t, dir, "content/posts/third/index.md", `---
id: 01J8KQ2P3R4S5T6V7W8X9YZ903
title: Third
date: 2026-10-01T09:30:00Z
tags: [alpha]
---

The third post, added between two passes.
`)
	say("index after an add", runInProject(t, bin, dir, "index"))

	say("list", runInProject(t, bin, dir, "list"))
	say("list json", runInProject(t, bin, dir, "list", "--json"))
	say("list by kind", runInProject(t, bin, dir, "list", "--kind", "post"))
	say("list by tag", runInProject(t, bin, dir, "list", "--tag", "alpha"))
	say("list by an absent tag", runInProject(t, bin, dir, "list", "--tag", "nothing"))
	say("list by an absent kind", runInProject(t, bin, dir, "list", "--kind", "gadget"))

	first := runInProject(t, bin, dir, "list", "--limit", "2")
	say("list page one", first)
	// The cursor is on a line of its own, after the blank line a page with
	// more puts before the sentence that says so.
	var cursor string
	for _, line := range strings.Split(first.stdout, "\n") {
		if at := strings.Index(line, "--cursor "); at >= 0 {
			cursor = strings.TrimSpace(line[at+len("--cursor "):])
		}
	}
	if cursor == "" {
		t.Fatalf("the first page carried no cursor, so there is nothing to continue:\n%s", first.stdout)
	}
	say("list page two", runInProject(t, bin, dir, "list", "--limit", "2", "--cursor", cursor))

	say("list with a cursor of the wrong shape",
		runInProject(t, bin, dir, "list", "--cursor", "eyJ2IjpbIjEiXX0"))
	say("list with a cursor that is not one",
		// The sentence this side prints is its own base64 decoder's, so a bad
		// cursor is compared by exit code and by the prefix both sides share;
		// the text after it is this language's, and would not be Go's even in
		// a Go implementation rebuilt from this source.
		startsWith(runInProject(t, bin, dir, "list", "--cursor", "not-a-cursor"),
			"kite: content: malformed cursor: "))

	if err := os.Remove(filepath.Join(dir, "content/pages/about.md")); err != nil {
		t.Fatalf("removing about.md: %v", err)
	}
	say("index after a delete", runInProject(t, bin, dir, "index"))
	say("list after a delete", runInProject(t, bin, dir, "list"))
	say("rebuild", runInProject(t, bin, dir, "index", "--rebuild"))
	say("list after a rebuild", runInProject(t, bin, dir, "list", "--json"))

	return log
}

// maskedDurations removes the one thing two runs cannot share, so that the rest
// of a report is compared word for word. A modification time is masked too: it
// is when a file this test wrote happened to be written, and the two copies
// are written a moment apart.
var modifiedAt = regexp.MustCompile(`"ModifiedAt": "[^"]*"`)

func maskedDurations(lines []string) []string {
	out := make([]string, len(lines))
	for at, line := range lines {
		line = indexDuration.ReplaceAllString(line, "(took)")
		out[at] = modifiedAt.ReplaceAllString(line, `"ModifiedAt": "(when)"`)
	}
	return out
}

// startsWith keeps the one answer whose body is a decoder's own message: the
// prefix is the contract, and the rest is whatever that decoder says about the
// bytes it refused.
func startsWith(r result, prefix string) result {
	for _, line := range []*string{&r.stdout, &r.stderr} {
		var kept []string
		for _, one := range strings.Split(*line, "\n") {
			if at := strings.Index(one, prefix); at >= 0 {
				one = one[:at+len(prefix)] + "<rest>"
			}
			kept = append(kept, one)
		}
		*line = strings.Join(kept, "\n")
	}
	return r
}

func TestTheRustCommandWritesTheIndexTheGoOneWrites(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	// One project, copied: each binary walks it in its own copy, so that a
	// cache written by one is never read by the other. The copies are made from
	// the same bytes, so what either side could have answered is the same.
	base := t.TempDir()
	seed := filepath.Join(base, "seed")
	if err := os.MkdirAll(seed, 0o755); err != nil {
		t.Fatalf("mkdir seed: %v", err)
	}
	aListingProject(t, seed)

	clone := func(name string) string {
		dir := filepath.Join(base, name)
		copyDir(t, seed, dir)
		return dir
	}

	said := script(t, goBin, clone("go"))
	got := script(t, rustBin, clone("rust"))

	if len(said) != len(got) {
		t.Fatalf("the two logs are not the same length: go %d, rust %d", len(said), len(got))
	}
	same := maskedDurations(said)
	other := maskedDurations(got)
	for at := range same {
		if same[at] != other[at] {
			t.Errorf("log line %d differs\n--- go ---\n%s\n--- rust ---\n%s", at+1, same[at], other[at])
		}
	}

	// And the caches the two passes wrote describe the same project. A listing
	// is the product of the pass, so this is the column a printout cannot show.
	sameIndex(t, filepath.Join(base, "go"), filepath.Join(base, "rust"))
}

// sameIndex compares the two caches row by row. The only column masked is the
// one that says when the pass ran rather than what it found: two binaries run
// a moment apart, so `files.indexed_at_ns` cannot be the same number.
func sameIndex(t *testing.T, goRoot, rustRoot string) {
	t.Helper()

	want, got := cacheRows(t, goRoot), cacheRows(t, rustRoot)
	if len(want) != len(got) {
		t.Fatalf("the two caches hold %d and %d rows", len(want), len(got))
	}
	for at := range want {
		if want[at] != got[at] {
			t.Errorf("row %d differs\n--- go ---\n%s\n--- rust ---\n%s", at, want[at], got[at])
		}
	}
}

// cacheRows renders the two derived tables as one line each, in a fixed order.
//
// The rows are what a listing is made of, so a pass that printed the right
// sentence over a different set of rows has not passed. The dump is the whole
// column, not a summary of it: a field left out of a listing is still a field
// the next reader would have found.
func cacheRows(t *testing.T, root string) []string {
	t.Helper()

	db, err := sql.Open("sqlite", filepath.Join(root, filepath.FromSlash(".kite/cache/index.db")))
	if err != nil {
		t.Fatalf("opening the cache in %s: %v", root, err)
	}
	defer func() { _ = db.Close() }()

	// `indexed_at_ns` is when the pass happened, and the two passes did not
	// happen at the same nanosecond.
	queries := []string{
		`SELECT id, kind, slug, title, status, locale, locator, path, revision, excerpt,
			word_count, cjk_count, images_json, meta_json, aliases_json,
			created_at, updated_at, published_at, deleted_at
			 FROM contents ORDER BY id`,
		`SELECT content_id, taxonomy, term, position FROM terms ORDER BY content_id, taxonomy, position`,
	}
	var rows []string
	for _, query := range queries {
		out, err := db.Query(query)
		if err != nil {
			t.Fatalf("querying the cache in %s: %v", root, err)
		}
		columns, err := out.Columns()
		if err != nil {
			t.Fatalf("columns: %v", err)
		}
		for out.Next() {
			values := make([]any, len(columns))
			targets := make([]any, len(columns))
			for at := range values {
				targets[at] = &values[at]
			}
			if err := out.Scan(targets...); err != nil {
				t.Fatalf("scanning: %v", err)
			}
			var line strings.Builder
			for at, column := range columns {
				if at > 0 {
					line.WriteByte('\t')
				}
				fmt.Fprintf(&line, "%s=%v", column, values[at])
			}
			rows = append(rows, line.String())
		}
		if err := out.Err(); err != nil {
			t.Fatalf("reading rows: %v", err)
		}
		_ = out.Close()
	}
	return rows
}

func copyDir(t *testing.T, from, to string) {
	t.Helper()
	err := filepath.WalkDir(from, func(path string, entry fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(from, path)
		if err != nil {
			return err
		}
		goal := filepath.Join(to, rel)
		if entry.IsDir() {
			return os.MkdirAll(goal, 0o755)
		}
		body, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		return os.WriteFile(goal, body, 0o644)
	})
	if err != nil {
		t.Fatalf("copying %s to %s: %v", from, to, err)
	}
}

func TestTheRustListSaysWhatTheGoListSaysOfEachItem(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	dir := filepath.Join(t.TempDir(), "one")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatalf("mkdir: %v", err)
	}
	aListingProject(t, dir)

	// One index, built by the Go binary and read by both: the listing is a
	// reader, and a reader is compared against the same rows rather than
	// against its own writer's rows.
	runInProject(t, goBin, dir, "index")

	for _, args := range [][]string{
		{"list"},
		{"list", "--json"},
		{"list", "--kind", "page"},
		{"list", "--limit", "1"},
		{"list", "--tag", "beta"},
	} {
		want := runInProject(t, goBin, dir, args...)
		got := runInProject(t, rustBin, dir, args...)
		if got.exit != want.exit {
			t.Errorf("%v: exit %d, want %d", args, got.exit, want.exit)
		}
		// `--json` carries a modification time per item, which is the same for
		// both here -- they read one file -- so the answers are compared whole.
		if got.stdout != want.stdout {
			t.Errorf("%v: stdout differs\n--- go ---\n%s\n--- rust ---\n%s", args, want.stdout, got.stdout)
		}
		if got.stderr != want.stderr {
			t.Errorf("%v: stderr differs\n--- go ---\n%s\n--- rust ---\n%s", args, want.stderr, got.stderr)
		}
	}
}
