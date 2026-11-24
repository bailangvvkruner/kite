package markdown

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"testing"
)

// TestGenerateTheEntityTable writes the Rust side's table of entities from the
// one goldmark resolves references with, so that `&aacute;` and `&mdash;` read
// as the same characters on both sides.
//
// It is a generator, not a test: it reads the table out of goldmark's own
// generated source and writes `rust/crates/kite-site/src/entities.rs`. Run it
// when goldmark is updated, and commit what it writes:
//
//	KITE_WRITE_ENTITIES=1 go test ./internal/render/markdown/ -run GenerateTheEntityTable
func TestGenerateTheEntityTable(t *testing.T) {
	if os.Getenv("KITE_WRITE_ENTITIES") == "" {
		t.Skip("set KITE_WRITE_ENTITIES=1 to write the Rust side's table of entities")
	}

	dir := goldmarkDir(t)
	source, err := os.ReadFile(filepath.Join(dir, "util", "html5entities.gen.go"))
	if err != nil {
		t.Fatalf("read the entity table: %v", err)
	}
	table := entityTable(t, string(source))
	if len(table) == 0 {
		t.Fatal("the entity table came back empty")
	}

	var out strings.Builder
	out.WriteString("//! The entities a body may write by name.\n//!\n")
	out.WriteString("//! Generated from the table the Go side resolves references with\n")
	out.WriteString("//! (goldmark's HTML5 entity table, `util/html5entities.gen.go`), sorted by\n")
	out.WriteString("//! name, so that the two sides read `&aacute;` and `&mdash;` as the same\n")
	out.WriteString("//! characters. Regenerate it with:\n//!\n")
	out.WriteString("//! ```text\n")
	out.WriteString("//! go test ./internal/render/markdown/ -run GenerateTheEntityTable\n")
	out.WriteString("//! ```\n\n")
	out.WriteString("/// How many entities there are.\npub const COUNT: usize = ")
	out.WriteString(strconv.Itoa(len(table)))
	out.WriteString(";\n\n/// The table: a name without its `&` and `;`, and what it stands for.\n")
	out.WriteString("pub static TABLE: [(&str, &str); COUNT] = [\n")
	for _, e := range table {
		out.WriteString("    (")
		out.WriteString(rustQuote(e.name))
		out.WriteString(", ")
		out.WriteString(rustQuote(e.chars))
		out.WriteString("),\n")
	}
	out.WriteString("];\n")
	out.WriteString(entityTail)

	path := filepath.Join("..", "..", "..", "rust", "crates", "kite-site", "src", "entities.rs")
	if err := os.WriteFile(path, []byte(out.String()), 0o644); err != nil {
		t.Fatal(err)
	}
	fmt.Printf("wrote %s: %d entities, %d bytes\n", path, len(table), out.Len())
}

// goldmarkDir is the module directory of the goldmark version this build uses.
func goldmarkDir(t *testing.T) string {
	t.Helper()
	cmd := exec.Command("go", "list", "-m", "-f", "{{.Dir}}", "github.com/yuin/goldmark")
	var stderr strings.Builder
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		t.Fatalf("find goldmark: %v\n%s", err, stderr.String())
	}
	dir := strings.TrimSpace(string(out))
	if dir == "" {
		t.Fatal("goldmark has no directory, which it has when it is a replacement")
	}
	return dir
}

// entityTable reads the table `html5entities.gen.go` keeps its entities in: the
// names run together, the characters they stand for run together as UTF-8, and
// the two index arrays give the length of each entry in turn.
func entityTable(t *testing.T, source string) []struct{ name, chars string } {
	t.Helper()
	length := intOf(t, source, `_html5entitiesLength\s*=\s*(\d+)`)
	names := constString(t, source, "_html5entitiesName")
	nameIndex := constString(t, source, "_html5entitiesNameIndex")
	characters := byteArray(t, source, "_html5entitiesCharacters")
	charIndex := constString(t, source, "_html5entitiesCharactersIndex")
	if len(nameIndex) < length || len(charIndex) < length {
		t.Fatalf("the index arrays are shorter than the %d entities they index", length)
	}

	table := make([]struct{ name, chars string }, 0, length)
	fromName, fromChar := 0, 0
	for i := 0; i < length; i++ {
		name := names[fromName : fromName+int(nameIndex[i])]
		fromName += int(nameIndex[i])
		chars := characters[fromChar : fromChar+int(charIndex[i])]
		fromChar += int(charIndex[i])
		table = append(table, struct{ name, chars string }{name, string(chars)})
	}
	if fromName != len(names) || fromChar != len(characters) {
		t.Fatalf("read %d of %d name bytes and %d of %d character bytes",
			fromName, len(names), fromChar, len(characters))
	}
	sort.Slice(table, func(i, j int) bool { return table[i].name < table[j].name })

	seen := make(map[string]bool, len(table))
	for _, e := range table {
		if seen[e.name] {
			t.Fatalf("%q is in the table twice", e.name)
		}
		seen[e.name] = true
	}
	return table
}

// constString reads one of the table's string constants, whose bytes are the
// names and the lengths it is read with.
func constString(t *testing.T, source, name string) string {
	t.Helper()
	pattern := name + `\s+(?:string\s+)?=\s*"((?:[^"\\]|\\.)*)"`
	m := regexp.MustCompile(pattern).FindStringSubmatch(source)
	if m == nil {
		t.Fatalf("nothing matches %s", pattern)
	}
	value, err := strconv.Unquote(`"` + m[1] + `"`)
	if err != nil {
		t.Fatalf("%s: %v", name, err)
	}
	return value
}

// byteArray reads the bytes of an array literal such as `[...]byte{0xc3, 0x86}`.
func byteArray(t *testing.T, source, name string) []byte {
	t.Helper()
	pattern := name + `\s*=\s*\[\.\.\.\]byte\{([^}]*)\}`
	m := regexp.MustCompile(pattern).FindStringSubmatch(source)
	if m == nil {
		t.Fatalf("nothing matches %s", pattern)
	}
	var out []byte
	for _, field := range strings.Split(m[1], ",") {
		field = strings.TrimSpace(field)
		if field == "" {
			continue
		}
		n, err := strconv.ParseUint(strings.TrimPrefix(field, "0x"), 16, 8)
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		out = append(out, byte(n))
	}
	return out
}

func intOf(t *testing.T, source, pattern string) int {
	t.Helper()
	m := regexp.MustCompile(pattern).FindStringSubmatch(source)
	if m == nil {
		t.Fatalf("nothing matches %s", pattern)
	}
	n, err := strconv.Atoi(m[1])
	if err != nil {
		t.Fatalf("%s: %v", pattern, err)
	}
	return n
}

// rustQuote writes a string as a Rust literal: printable text as it stands, and
// everything else as an escape Rust reads, so that the table is plain ASCII
// whatever it holds.
func rustQuote(s string) string {
	var out strings.Builder
	out.WriteByte('"')
	for _, r := range s {
		switch r {
		case '"':
			out.WriteString(`\"`)
		case '\\':
			out.WriteString(`\\`)
		default:
			if r < 0x20 || r > 0x7e {
				fmt.Fprintf(&out, `\u{%x}`, r)
				continue
			}
			out.WriteRune(r)
		}
	}
	out.WriteByte('"')
	return out.String()
}

// entityTail is what the generated file holds after the table: the search that
// reads it, and the tests that keep it honest.
const entityTail = `
/// What an entity stands for, by the name between its "&" and its ";".
///
/// This part is written by hand: the table above is generated, the search is
/// not.
pub fn lookup(name: &str) -> Option<&'static str> {
    match TABLE.binary_search_by(|(known, _)| (*known).cmp(name)) {
        Ok(at) => Some(TABLE[at].1),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_finds_what_it_stands_for() {
        assert_eq!(lookup("amp"), Some("&"));
        assert_eq!(lookup("mdash"), Some("\u{2014}"));
        assert_eq!(lookup("AElig"), Some("\u{c6}"));
        assert_eq!(lookup("nope"), None);
        assert_eq!(lookup(""), None);
    }

    #[test]
    fn the_table_is_sorted_and_unique() {
        for pair in TABLE.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{:?} then {:?}", pair[0].0, pair[1].0);
        }
        assert_eq!(TABLE.len(), COUNT);
    }
}
`
