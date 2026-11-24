package file_test

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/config"
	"github.com/kite-plus/kite/internal/content"
	"github.com/kite-plus/kite/internal/store/file"
)

// TestTheRustItemsAreTheSameItems reads two projects with two implementations
// and compares the items they find, line for line.
//
// The comparison is against `Scanner.Scan`, which is what the index reads and
// what every endpoint downstream of the index eventually shows. It is not a
// parallel reader written for the test: the test only prints what the scanner
// found.
func TestTheRustItemsAreTheSameItems(t *testing.T) {
	bin := os.Getenv("KITE_RUST_SITE_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_SITE_BIN to the built kite-site binary to compare items")
	}

	cases := []struct {
		name  string
		files map[string]string
	}{
		{
			name: "a site just written by kite init",
			files: map[string]string{
				"kite.yaml": "site:\n  title: My Site\n  baseURL: http://localhost:1717\n  language: en\n",
				"content/posts/hello-world/index.md": "" +
					"---\n" +
					"id: 01j0aaaaaaaaaaaaaaaaaaaaaa\n" +
					"title: Hello World\n" +
					"slug: hello-world\n" +
					"status: published\n" +
					"created_at: 2026-01-02T03:04:05Z\n" +
					"updated_at: 2026-01-02T03:04:05Z\n" +
					"published_at: 2026-01-02T03:04:05Z\n" +
					"tags: [welcome]\n" +
					"---\n" +
					"\n" +
					"# Hello\n" +
					"\n" +
					"The first post.\n",
				"content/pages/about.md": "" +
					"---\n" +
					"id: 01j0bbbbbbbbbbbbbbbbbbbbbb\n" +
					"title: About\n" +
					"---\n" +
					"Who we are.\n",
			},
		},
		{
			name: "what a hugo or hexo site looks like on the day it is opened",
			files: map[string]string{
				"kite.yaml":                           "site:\n  title: Old\n",
				"content/posts/legacy.md":             "---\ntitle: Legacy\ndate: 2019-05-06T07:08:09Z\nlastmod: 2020-01-02\ndraft: true\ntags: rust\ncategories: [Notes, Deep]\n---\nBody\n",
				"content/posts/bundle/index.md":       "---\nid: keep-me\ntitle: Kept\nsummary: One line\naliases: [/old, /older/]\nlocale: ja\n---\nKept body\n",
				"content/posts/_index.md":             "---\ntitle: A list page\n---\n",
				"content/posts/deep/nested/index.md":  "---\ntitle: Nested\n---\n",
				"content/posts/bundle/notes.md":       "---\ntitle: A file of the bundle\n---\n",
				"content/posts/bundle/picture.png":    "not markdown",
				"content/posts/.hidden/index.md":      "---\ntitle: Hidden\n---\n",
				"content/pages/contact.md":            "---\ntitle: Contact\nstatus: archived\ndeleted_at: 2026-02-03\n---\n",
				"content/pages/no-front-matter.md":    "Just text, no front matter.\n",
				"content/pages/deep/inside-page.md":   "---\ntitle: Deep\n---\n",
				"content/pages/closed-with-dots.md":   "---\ntitle: Dots\n...\nBody\n",
				"content/pages/windows-lines.md":      "---\r\ntitle: CRLF\r\n---\r\nBody\r\n",
				"content/pages/bom.md":                "\xEF\xBB\xBF---\ntitle: BOM\n---\n",
				"content/pages/quoted-values.md":      "---\ntitle: \"A: colon, a #hash\"\nslug: \"Kept-Case\"\n---\n",
				"content/pages/spaces.md":             "---\ntitle: Padded\n---\n\n  padded  \n\n",
				"content/posts/shapes/index.md":       "---\nid: shapes\ntags: [\"two words\", plain]\ncategories: Notes\npinned: true\nweight: 3\nrating: 4.5\ncover: /c.png\nparams: {b: 1, a: 2}\nlist: [x, 2, true]\nempty:\ndescription: Written\n---\n",
				"content/posts/shapes/sibling.md.txt": "not markdown either",
			},
		},
		{
			name: "a site that declares a kind of its own",
			files: map[string]string{
				"kite.yaml": "" +
					"site:\n  title: Declared\n" +
					"content:\n" +
					"  types:\n" +
					"    - kind: note\n      dir: notes\n      layout: single\n      taxonomies: [tags]\n" +
					"    - kind: doc\n      layout: bundle\n",
				"content/posts/a/index.md": "---\ntitle: A\n---\n",
				"content/notes/one.md":     "---\ntitle: One\ntags: [x]\n---\n",
				"content/notes/two.md":     "---\ntitle: Two\nsummary: A summary\n---\n",
				"content/doc/b/index.md":   "---\ntitle: B\n---\n",
			},
		},
		{
			name: "a file that will not be read is named, not quoted",
			files: map[string]string{
				"kite.yaml":                "site:\n  title: Broken\n",
				"content/posts/a/index.md": "---\ntitle: A\n",
				"content/posts/b/index.md": "---\ntitle: B\n---\n",
			},
		},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			root := writeProject(t, tc.files)
			want := renderItems(t, root)
			got := runRust(t, bin, "items", root)
			if got != want {
				t.Fatalf("the two readers disagree.\n%s", firstDifference(want, got))
			}
		})
	}
}

// TestTheRustReadsWhatTheScannerReads is the harness checking itself: the
// renderer must say something for every file, so a dump that silently came back
// empty cannot pass as agreement.
func TestTheRustReadsWhatTheScannerReads(t *testing.T) {
	root := writeProject(t, map[string]string{
		"kite.yaml":                "site:\n  title: T\n",
		"content/posts/a/index.md": "---\nid: a\ntitle: A\n---\n",
	})
	text := renderItems(t, root)
	for _, want := range []string{"kite-site-items v1", `items[0].id s"a"`, `items[0].title s"A"`} {
		if !strings.Contains(text, want) {
			t.Fatalf("the dump is missing %q:\n%s", want, text)
		}
	}
}

func writeProject(t *testing.T, files map[string]string) string {
	t.Helper()
	root := t.TempDir()
	for name, text := range files {
		full := filepath.Join(root, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatalf("make %s: %v", name, err)
		}
		if err := os.WriteFile(full, []byte(text), 0o644); err != nil {
			t.Fatalf("write %s: %v", name, err)
		}
	}
	return root
}

func runRust(t *testing.T, bin string, args ...string) string {
	t.Helper()
	cmd := exec.Command(bin, args...)
	var stderr strings.Builder
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		t.Fatalf("%s %v: %v\n%s", bin, args, err, stderr.String())
	}
	return string(out)
}

// renderItems prints a project's items the way the Rust side prints them.
func renderItems(t *testing.T, root string) string {
	t.Helper()
	cfg, err := config.Load(root)
	if err != nil {
		t.Fatalf("config: %v", err)
	}
	types := content.DefaultRegistry()
	if err := types.Declare(cfg.Content.ContentTypes()...); err != nil {
		t.Fatalf("declare types: %v", err)
	}
	res, err := file.NewScanner(root, types).Scan()
	if err != nil {
		t.Fatalf("scan: %v", err)
	}

	var lines []string
	for i, entry := range res.Entries {
		lines = append(lines, itemLines(fmt.Sprintf("items[%d]", i), entry)...)
	}
	for i, problem := range res.Problems {
		lines = append(lines, fmt.Sprintf("problems[%d].path s%s", i, quoted(problem.Path)))
	}
	sort.Strings(lines)
	return "kite-site-items v1\n" + strings.Join(lines, "\n") + "\n"
}

func itemLines(at string, e *file.Entry) []string {
	item := e.Item
	lines := []string{
		fmt.Sprintf("%s.path s%s", at, quoted(e.Path)),
		fmt.Sprintf("%s.locator s%s", at, quoted(string(item.Locator))),
		fmt.Sprintf("%s.kind s%s", at, quoted(string(item.Kind))),
		fmt.Sprintf("%s.id s%s", at, quoted(string(item.ID))),
		fmt.Sprintf("%s.slug s%s", at, quoted(item.Slug)),
		fmt.Sprintf("%s.title s%s", at, quoted(item.Title)),
		fmt.Sprintf("%s.status s%s", at, quoted(string(item.Status))),
		fmt.Sprintf("%s.locale s%s", at, quoted(item.Locale)),
		fmt.Sprintf("%s.revision s%s", at, quoted(string(item.Revision))),
		fmt.Sprintf("%s.body_len i%d", at, len(item.Body.Raw)),
		fmt.Sprintf("%s.created_at i%d", at, unixOrZero(item.CreatedAt)),
		fmt.Sprintf("%s.updated_at i%d", at, unixOrZero(item.UpdatedAt)),
		fmt.Sprintf("%s.published_at %s", at, timeToken(item.PublishedAt)),
		fmt.Sprintf("%s.deleted_at %s", at, timeToken(item.DeletedAt)),
		fmt.Sprintf("%s.aliases i%d", at, len(item.Aliases)),
	}
	for i, alias := range item.Aliases {
		lines = append(lines, fmt.Sprintf("%s.aliases[%d] s%s", at, i, quoted(alias)))
	}

	names := make([]string, 0, len(item.Taxonomies))
	for name := range item.Taxonomies {
		names = append(names, name)
	}
	sort.Strings(names)
	lines = append(lines, fmt.Sprintf("%s.taxonomies i%d", at, len(names)))
	for i, name := range names {
		terms := item.Taxonomies[name]
		lines = append(lines, fmt.Sprintf("%s.taxonomies[%d].name s%s", at, i, quoted(name)))
		lines = append(lines, fmt.Sprintf("%s.taxonomies[%d].terms i%d", at, i, len(terms)))
		for j, term := range terms {
			lines = append(lines, fmt.Sprintf("%s.taxonomies[%d].terms[%d] s%s", at, i, j, quoted(term)))
		}
	}

	lines = append(lines, fmt.Sprintf("%s.meta i%d", at, len(item.Meta)))
	for i, key := range metaKeys(item.Meta) {
		lines = append(lines, fmt.Sprintf("%s.meta[%d].key s%s", at, i, quoted(key)))
		lines = append(lines, fmt.Sprintf("%s.meta[%d].value %s", at, i, valueToken(item.Meta[key])))
	}
	return lines
}

// metaKeys is sorted, because a mapping prints its keys sorted: two mappings
// with the same entries are the same mapping, whatever order the file wrote.
func metaKeys(meta map[string]any) []string {
	keys := make([]string, 0, len(meta))
	for key := range meta {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	return keys
}

func timeToken(ts *time.Time) string {
	if ts == nil {
		return "~"
	}
	return fmt.Sprintf("i%d", ts.Unix())
}

func unixOrZero(ts time.Time) int64 {
	if ts.IsZero() {
		return 0
	}
	return ts.Unix()
}

// valueToken writes a value in one token, as the Rust side does.
func valueToken(v any) string {
	switch value := v.(type) {
	case nil:
		return "~"
	case bool:
		return fmt.Sprint(value)
	case int:
		return fmt.Sprintf("i%d", value)
	case int64:
		return fmt.Sprintf("i%d", value)
	case float64:
		return "f*"
	case string:
		return "s" + quoted(value)
	case []any:
		parts := make([]string, 0, len(value))
		for _, item := range value {
			parts = append(parts, valueToken(item))
		}
		return "q[" + strings.Join(parts, ",") + "]"
	case map[string]any:
		parts := make([]string, 0, len(value))
		for _, key := range metaKeys(value) {
			parts = append(parts, "s"+quoted(key)+"="+valueToken(value[key]))
		}
		return "m{" + strings.Join(parts, ",") + "}"
	case time.Time:
		// YAML turns a plain timestamp into an instant; the Rust side sees the
		// text. Kept apart so the difference is visible rather than silent.
		return fmt.Sprintf("t%d", value.Unix())
	default:
		return fmt.Sprintf("?%T", v)
	}
}

func quoted(text string) string {
	var out strings.Builder
	out.WriteByte('"')
	for _, r := range text {
		switch r {
		case '\\':
			out.WriteString(`\\`)
		case '"':
			out.WriteString(`\"`)
		case '\n':
			out.WriteString(`\n`)
		case '\r':
			out.WriteString(`\r`)
		case '\t':
			out.WriteString(`\t`)
		default:
			if r < 0x20 || r == 0x7f {
				fmt.Fprintf(&out, `\x%02x`, r)
				continue
			}
			out.WriteRune(r)
		}
	}
	out.WriteByte('"')
	return out.String()
}

func firstDifference(want, got string) string {
	wantLines, gotLines := strings.Split(want, "\n"), strings.Split(got, "\n")
	for i := 0; i < len(wantLines) && i < len(gotLines); i++ {
		if wantLines[i] != gotLines[i] {
			return fmt.Sprintf("line %d:\n  go:   %s\n  rust: %s", i+1, wantLines[i], gotLines[i])
		}
	}
	if len(wantLines) != len(gotLines) {
		return fmt.Sprintf("go has %d lines, rust has %d", len(wantLines), len(gotLines))
	}
	return "the dumps are equal"
}
