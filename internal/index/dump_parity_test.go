package index_test

import (
	"context"
	"database/sql"
	"encoding/hex"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/index"
)

// The read model is the first thing two implementations can share without a
// function call between them, so the dump has to be a value both can produce
// byte for byte. This file owns the Go half of that promise; rust/crates/kite-index
// owns the other. Neither half is a contract users can depend on — it exists to
// make a disagreement loud.
func TestTheRustReaderSeesTheSameIndex(t *testing.T) {
	bin := os.Getenv("KITE_RUST_INDEX_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_INDEX_BIN=rust/target/debug/kite-index to compare readers")
	}

	t.Run("empty", func(t *testing.T) {
		root, types := newProject(t)
		ix := openIndex(t, root, types)
		want := dumpIndex(t, ix.DB())
		if err := ix.Close(); err != nil {
			t.Fatal(err)
		}
		assertSameDump(t, want, rustDump(t, bin, root))
	})

	// Terms, dates, a body with newlines and a draft all exercise the escaping
	// and the ordering at once. A dump that only ever sees empty strings would
	// pass while disagreeing about every interesting row.
	t.Run("with content", func(t *testing.T) {
		root, types := newProject(t)
		write(t, root, "content/posts/a/index.md",
			post(idA, "Alpha", "alpha", "tags: [Go, CMS]", "date: 2026-01-02T03:04:05Z"))
		write(t, root, "content/posts/b/index.md",
			post(idB, `Beta "quoted"`, "beta", "tags: [Go]", "summary: a short one"))
		write(t, root, "content/posts/c/index.md",
			post(idC, "Gamma", "gamma", "status: draft"))

		ix := openIndex(t, root, types)
		if _, err := ix.Reconcile(context.Background()); err != nil {
			t.Fatalf("Reconcile: %v", err)
		}
		want := dumpIndex(t, ix.DB())
		for _, table := range []string{"table contents 21", "table terms 5", "table files 5", "table meta 2"} {
			if !strings.Contains(want, table) {
				t.Fatalf("dump is missing %q:\n%s", table, want)
			}
		}
		// Three items, three term rows, three file rows: if the fixture stopped
		// populating terms, the two dumps would still agree and this test would
		// still pass while checking almost nothing.
		if n := strings.Count(want, "\nrows 3\n"); n != 3 {
			t.Fatalf("want three tables with 3 rows, found %d:\n%s", n, want)
		}
		if !strings.Contains(want, `row s"`+idB+`" s"post" s"beta" s"Beta \"quoted\""`) {
			t.Fatalf("the quoted title did not round-trip through the dump:\n%s", want)
		}
		if err := ix.Close(); err != nil {
			t.Fatal(err)
		}
		assertSameDump(t, want, rustDump(t, bin, root))
	})
}

func rustDump(t *testing.T, bin, root string) string {
	t.Helper()
	db := filepath.Join(root, filepath.FromSlash(index.Path))
	out, err := exec.Command(bin, "dump", db).Output()
	if err != nil {
		t.Fatalf("%s dump %s: %v", filepath.Base(bin), db, err)
	}
	return string(out)
}

func assertSameDump(t *testing.T, want, got string) {
	t.Helper()
	if got == want {
		return
	}
	wantLines, gotLines := strings.Split(want, "\n"), strings.Split(got, "\n")
	for i := 0; i < len(wantLines) || i < len(gotLines); i++ {
		var w, g string
		if i < len(wantLines) {
			w = wantLines[i]
		}
		if i < len(gotLines) {
			g = gotLines[i]
		}
		if w != g {
			t.Fatalf("dumps differ at line %d\n  go:   %q\n  rust: %q", i+1, w, g)
		}
	}
	t.Fatalf("dumps differ in length: go %d bytes, rust %d bytes", len(want), len(got))
}

type dumpColumn struct {
	name       string
	typeName   string
	notnull    bool
	defaultVal any
	pk         int64
}

// dumpIndex renders every derived table in the same shape the Rust side does.
// Ordering is by primary key because that is the only order both sides can agree
// on without inventing one; the Go driver and turso are free to return rows in
// whatever order they like.
func dumpIndex(t *testing.T, db *sql.DB) string {
	t.Helper()
	ctx := context.Background()

	var b strings.Builder
	b.WriteString("kite-index-dump v1\n")

	rows, err := db.QueryContext(ctx, `SELECT name FROM sqlite_master WHERE type = 'table'`)
	if err != nil {
		t.Fatal(err)
	}
	var tables []string
	for rows.Next() {
		var name string
		if err := rows.Scan(&name); err != nil {
			t.Fatal(err)
		}
		if !strings.HasPrefix(name, "sqlite_") {
			tables = append(tables, name)
		}
	}
	rows.Close()
	sort.Strings(tables)

	for _, table := range tables {
		cols := dumpColumns(t, db, table)
		fmt.Fprintf(&b, "table %s %d\n", table, len(cols))
		for cid, col := range cols {
			def := "~"
			if s, ok := col.defaultVal.(string); ok {
				def = encodeDumpText(s)
			}
			fmt.Fprintf(&b, "col %d %s %s notnull=%d pk=%d default=%s\n",
				cid, col.name, col.typeName, boolInt(col.notnull), col.pk, def)
		}

		var count int
		if err := db.QueryRowContext(ctx, fmt.Sprintf(`SELECT count(*) FROM "%s"`, table)).Scan(&count); err != nil {
			t.Fatal(err)
		}
		fmt.Fprintf(&b, "rows %d\n", count)

		sel, err := db.QueryContext(ctx, fmt.Sprintf(`SELECT * FROM "%s" %s`, table, dumpOrder(cols)))
		if err != nil {
			t.Fatal(err)
		}
		for sel.Next() {
			vals := make([]any, len(cols))
			ptrs := make([]any, len(cols))
			for i := range vals {
				ptrs[i] = &vals[i]
			}
			if err := sel.Scan(ptrs...); err != nil {
				t.Fatal(err)
			}
			b.WriteString("row")
			for i, v := range vals {
				b.WriteByte(' ')
				b.WriteString(encodeDumpValue(v, cols[i].typeName))
			}
			b.WriteByte('\n')
		}
		sel.Close()
	}
	return b.String()
}

func dumpColumns(t *testing.T, db *sql.DB, table string) []dumpColumn {
	t.Helper()
	rows, err := db.Query(fmt.Sprintf(`PRAGMA table_info("%s")`, table))
	if err != nil {
		t.Fatal(err)
	}
	defer rows.Close()

	var cols []dumpColumn
	for rows.Next() {
		var (
			cid, notnull, pk int
			name, typeName   string
			defaultVal       any
		)
		if err := rows.Scan(&cid, &name, &typeName, &notnull, &defaultVal, &pk); err != nil {
			t.Fatal(err)
		}
		cols = append(cols, dumpColumn{
			name:       name,
			typeName:   typeName,
			notnull:    notnull != 0,
			defaultVal: defaultVal,
			pk:         int64(pk),
		})
	}
	if err := rows.Err(); err != nil {
		t.Fatal(err)
	}
	return cols
}

func dumpOrder(cols []dumpColumn) string {
	var keys []dumpColumn
	for _, c := range cols {
		if c.pk > 0 {
			keys = append(keys, c)
		}
	}
	if len(keys) == 0 {
		return "ORDER BY rowid"
	}
	sort.Slice(keys, func(i, j int) bool { return keys[i].pk < keys[j].pk })
	names := make([]string, len(keys))
	for i, c := range keys {
		names[i] = `"` + c.name + `"`
	}
	return "ORDER BY " + strings.Join(names, ", ")
}

func encodeDumpValue(v any, typeName string) string {
	switch x := v.(type) {
	case nil:
		return "~"
	case int64:
		return "i" + strconv.FormatInt(x, 10)
	case float64:
		return "r" + strconv.FormatFloat(x, 'g', -1, 64)
	case string:
		return encodeDumpText(x)
	case []byte:
		if strings.Contains(strings.ToUpper(typeName), "TEXT") {
			return encodeDumpText(string(x))
		}
		return "b" + hex.EncodeToString(x)
	default:
		return fmt.Sprintf("?%T", v)
	}
}

// encodeDumpText mirrors encode_text in rust/crates/kite-index/src/dump.rs.
// Control characters are escaped so that a body with newlines cannot be mistaken
// for two rows, and so that a diff points at the character rather than the byte.
func encodeDumpText(s string) string {
	var b strings.Builder
	b.WriteString(`s"`)
	for _, r := range s {
		switch {
		case r == '\\':
			b.WriteString(`\\`)
		case r == '"':
			b.WriteString(`\"`)
		case r == '\n':
			b.WriteString(`\n`)
		case r == '\r':
			b.WriteString(`\r`)
		case r == '\t':
			b.WriteString(`\t`)
		case r < 0x20 || r == 0x7f:
			fmt.Fprintf(&b, `\x%02x`, r)
		default:
			b.WriteRune(r)
		}
	}
	b.WriteString(`"`)
	return b.String()
}

func boolInt(b bool) int {
	if b {
		return 1
	}
	return 0
}
