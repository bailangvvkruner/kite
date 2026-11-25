package markdown

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"strings"
	"testing"
)

// skim is what a list shows of a body, as the Rust side prints it.
type shown struct {
	Excerpt string   `json:"excerpt"`
	Words   int      `json:"words"`
	CJK     int      `json:"cjk"`
	Images  []string `json:"images"`
}

// equal says whether two answers are the same, pictures and all.
func (s shown) equal(other shown) bool {
	if s.Excerpt != other.Excerpt || s.Words != other.Words || s.CJK != other.CJK {
		return false
	}
	if len(s.Images) != len(other.Images) {
		return false
	}
	for i := range s.Images {
		if s.Images[i] != other.Images[i] {
			return false
		}
	}
	return true
}

// TestTheRustSkimsWhatTheGoSideSkims reads the same bodies with both
// implementations and compares what a list shows of each.
//
// `Skim` is where the excerpt, the word count and the pictures of an item come
// from: the index stores them, the API hands them out and a list draws them. It
// reads a body without rendering it, so the comparison is of answers, not of
// pages.
func TestTheRustSkimsWhatTheGoSideSkims(t *testing.T) {
	bin := os.Getenv("KITE_RUST_SITE_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_SITE_BIN to the built kite-site binary to compare skims")
	}

	for _, tc := range skimCases() {
		t.Run(tc.name, func(t *testing.T) {
			got := runSkim(t, bin, []string{tc.body})
			want := skimOf(tc.body)
			if len(got) != 1 {
				t.Fatalf("sent one body, read back %d", len(got))
			}
			if !got[0].equal(want) {
				t.Fatalf("the two readers disagree.\n%s", firstSkimDifference(want, got[0]))
			}
		})
	}
}

// TestTheRustSkimsEveryBodyAtOnce sends the whole corpus in one call, which is
// how the binary is used when it is faster to pay for one process than for
// fifty.
func TestTheRustSkimsEveryBodyAtOnce(t *testing.T) {
	bin := os.Getenv("KITE_RUST_SITE_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_SITE_BIN to the built kite-site binary to compare skims")
	}

	cases := skimCases()
	bodies := make([]string, 0, len(cases))
	for _, tc := range cases {
		bodies = append(bodies, tc.body)
	}
	got := runSkim(t, bin, bodies)
	if len(got) != len(bodies) {
		t.Fatalf("sent %d bodies, read back %d", len(bodies), len(got))
	}
	for i, tc := range cases {
		want := skimOf(tc.body)
		if !got[i].equal(want) {
			t.Fatalf("%s: the two readers disagree.\n%s", tc.name, firstSkimDifference(want, got[i]))
		}
	}
}

// TestTheRustSkimReadsWhatTheGoSideReads is the harness checking itself: an
// implementation that answered nothing for every body would agree with another
// that did the same.
func TestTheRustSkimReadsWhatTheGoSideReads(t *testing.T) {
	bin := os.Getenv("KITE_RUST_SITE_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_SITE_BIN to the built kite-site binary to compare skims")
	}

	got := runSkim(t, bin, []string{
		"Opening words.\n\n<!--more-->\n\nThe rest of it, which is long enough to be cut out.\n",
		"![a cherry tree](cherry.jpg)\n\nTwo words\n",
	})[0]
	if got.Excerpt != "Opening words." {
		t.Fatalf("excerpt %q", got.Excerpt)
	}
	if got.Words != 14 {
		t.Fatalf("words %d", got.Words)
	}
	second := runSkim(t, bin, []string{"![a cherry tree](cherry.jpg)\n\nTwo words\n"})[0]
	if len(second.Images) != 1 || second.Images[0] != "cherry.jpg" {
		t.Fatalf("images %q", second.Images)
	}
	if second.Words != 2 {
		t.Fatalf("words %d", second.Words)
	}
}

// skimOf is the Go side's answer for a body.
func skimOf(body string) shown {
	doc := Skim(body)
	images := doc.Images
	if images == nil {
		images = []string{}
	}
	return shown{
		Excerpt: doc.Excerpt,
		Words:   doc.WordCount,
		CJK:     doc.CJKCount,
		Images:  images,
	}
}

// runSkim asks the Rust binary to read a set of bodies.
func runSkim(t *testing.T, bin string, bodies []string) []shown {
	t.Helper()
	input, err := json.Marshal(bodies)
	if err != nil {
		t.Fatalf("marshal bodies: %v", err)
	}
	cmd := exec.Command(bin, "skim")
	cmd.Stdin = bytes.NewReader(input)
	var stderr strings.Builder
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		t.Fatalf("%s skim: %v\n%s", bin, err, stderr.String())
	}

	lines := strings.Split(strings.TrimSuffix(string(out), "\n"), "\n")
	if len(lines) == 1 && lines[0] == "" {
		return nil
	}
	got := make([]shown, 0, len(lines))
	for i, line := range lines {
		var one shown
		if err := json.Unmarshal([]byte(line), &one); err != nil {
			t.Fatalf("read answer %d: %v\n%s", i, err, line)
		}
		if one.Images == nil {
			one.Images = []string{}
		}
		got = append(got, one)
	}
	return got
}

func firstSkimDifference(want, got shown) string {
	var report strings.Builder
	if want.Excerpt != got.Excerpt {
		fmt.Fprintf(&report, "  excerpt:\n    go:   %q\n    rust: %q\n", want.Excerpt, got.Excerpt)
	}
	if want.Words != got.Words {
		fmt.Fprintf(&report, "  words: go %d, rust %d\n", want.Words, got.Words)
	}
	if want.CJK != got.CJK {
		fmt.Fprintf(&report, "  cjk: go %d, rust %d\n", want.CJK, got.CJK)
	}
	if len(want.Images) != len(got.Images) {
		fmt.Fprintf(&report, "  images: go %q, rust %q\n", want.Images, got.Images)
	} else {
		for i := range want.Images {
			if want.Images[i] != got.Images[i] {
				fmt.Fprintf(&report, "  images: go %q, rust %q\n", want.Images, got.Images)
				break
			}
		}
	}
	if report.Len() == 0 {
		return "  the answers are equal"
	}
	return report.String()
}

// skimCases is the corpus: every shape a body is written in, and every one the
// two implementations have disagreed about.
func skimCases() []struct {
	name string
	body string
} {
	return []struct {
		name string
		body string
	}{
		{"an empty body", ""},
		{"a body of blank lines", "\n\n  \n"},
		{"a line of prose", "Hello world."},
		{"two paragraphs", "First paragraph with five words.\n\nSecond paragraph here.\n"},
		{"a heading over two paragraphs", "# Heading\n\nFirst paragraph with five words.\n\nSecond paragraph here.\n"},
		{"a tight list", "- one two\n- three\n"},
		{"a loose list", "- one two\n\n- three\n"},
		{"a heading alone", "## Two words\n"},
		{"a heading with an inline span", "# H with `code` inside\n"},
		{"a table", "| a | b |\n|---|---|\n| c d | e |\n"},
		{"a table of one column", "| a |\n|:-:|\n| b |\n"},
		{"a quotation", "> quoted words here\n"},
		{"a quotation holding a list", "> quote\n>\n> - item in quote\n"},
		{"a defined term", "Term\n: Its description\n"},
		{"two descriptions of a term", "Term1\n: def one\n: def two\n"},
		{"a footnote", "Text[^1].\n\n[^1]: A note.\n"},
		{"a code span and a link", "Run `kite build` from [the root](/docs/) or https://example.com/x.\n"},
		{"a fenced block", "Two words\n\n```go\nfunc main() { fmt.Println(\"hi\") }\n```\n"},
		{"an indented block", "Two words\n\n    kite build --verify\n"},
		{"a picture", "![a cherry tree in bloom](cherry.jpg)\n\nTwo words\n"},
		{"a raw html block", "<div>\nhidden words\n</div>\n\nTwo words\n"},
		{"a block with no closing tag of its own", "<section>\nhidden words\n\nTwo words\n"},
		{"a tag alone on its line", "<x-note>\nhidden words\n</x-note>\n\nTwo words\n"},
		{"a line that opens with an inline tag", "<b>raw html</b>\n"},
		{"a line that is only an inline tag", "<span>inline</span>\n"},
		{"inline html after text", "Text\n<b>raw</b> more\n"},
		{"a tag with an angle bracket inside a value", "<a title=\"a>b\">x</a>\n"},
		{"a tag alone on its line with an angle bracket inside a value", "<a title=\"a>b\">\n\nhidden words\n\nTwo words\n"},
		{"a bare address in angle brackets", "See <https://example.test/x> for it.\n"},
		{"inline html", "Text with <span>inline html</span> around it.\n"},
		{"an html comment between paragraphs", "Text\n\n<!-- a note -->\n\nMore text.\n"},
		{"escapes and entities", "1\\. Not a list, a\\_b \\*c\\* &amp; &#169; \\&amp; `a\\_b`\n"},
		{"chinese", "湖边的桂花开了，比去年早了差不多一周。"},
		{"chinese with a word in it", "用 kite build 一条命令就能重新发布。"},
		{"japanese", "これはテストです。"},
		{"an apostrophe and a dash", "Don't count the apostrophe, or the dash - at all."},
		{"a non-breaking space and an emoji", "a\u00a0b and \U0001F600 words\n"},
		{"a divider", "Opening words.\n\n<!--more-->\n\nThe rest of it, which is long enough to be cut out.\n"},
		{"a divider with nothing before it", "<!--more-->\n\nOnly the rest.\n"},
		{"emphasis and strikethrough", "Opening **bold** and *em* and _under_ and ~~gone~~ and `code`.\n"},
		{"both kinds of emphasis at once", "***both*** and **strong** and *em*\n"},
		{"a heading over prose", "# Not in the excerpt\n\nOnly this, in it.\n"},
		{"a rule", "---\n\nAfter a rule.\n"},
		{"a soft break and an entity", "A line\nwith a soft break\n\nand another &lt;one&gt;.\n"},
		{"a hard break", "line with a hard break  \nnext line\n"},
		{"two pictures, one with a title", "![one](a.png) and ![two](b.png \"title\")\n\nText.\n"},
		{"a link on its own", "[a link](https://example.test/path)\n"},
		{"a setext heading", "Setext\n======\n\nBody.\n"},
		{"a setext heading over a rule", "Setext\n---\n\nBody\n"},
		{"an autolink", "<https://example.test/x>\n"},
		{"an email autolink", "<user@example.com>\n"},
		{"an address and a link without its scheme", "a@b.com and www.example.com\n"},
		{"a numbered list", "1. first item\n2. second item\n"},
		{"a list inside a list", "- outer\n  - inner one\n  - inner two\n- outer two\n"},
		{"a list item of two paragraphs", "1. one\n\n   more\n\n2. two\n"},
		{"a task list", "- [ ] todo\n- [x] done\n"},
		{"math", "Math $x$ and \\(a+b\\) inline.\n"},
		{"a reference link", "[text][ref]\n\n[ref]: /url \"t\"\n"},
		{"a reference picture", "![alt][ref]\n\n[ref]: pic.png\n"},
		{"brackets that name nothing", "[nothing] here\n"},
		{"a shortcode", "{{< figure src=\"a.png\" >}}\n\nTwo words.\n"},
		{"a shortcode pair", "Intro.\n\n{{< note >}}\nInside words.\n{{< /note >}}\n\nAfter.\n"},
		{"a shortcode inside a line", "Word {{< mark \"x\" >}}kept{{< /mark >}} word.\n"},
		{"a shortcode written between comment marks", "{{</* figure */>}}\n\nText after a commented-out tag.\n"},
		{"a shortcode around markup", "{{< raw >}}\n<p>not prose</p>\n{{< /raw >}}\n\nAfter.\n"},
		{"a post as one is written", "" +
			"---\n" +
			"title: A post\n" +
			"---\n" +
			"\n" +
			"# A post\n" +
			"\n" +
			"The opening paragraph says what the post is about, in a sentence or two\n" +
			"that a list can show.\n" +
			"\n" +
			"<!--more-->\n" +
			"\n" +
			"## The middle\n" +
			"\n" +
			"- a point\n" +
			"- another point\n" +
			"\n" +
			"> Quoted, and not cited.\n" +
			"\n" +
			"![a picture](p.png)\n" +
			"\n" +
			"```go\nfmt.Println(\"not prose\")\n```\n" +
			"\n" +
			"The last paragraph, which is not in the summary.\n"},
		{"a post long enough to be cut", "" +
			"Kite writes a page from a body, and reads the body back without drawing\n" +
			"it whenever a list needs the opening of it. That reading is what this\n" +
			"test compares: two implementations, one body, and an answer that has to\n" +
			"be the same on both sides, because the answer is stored in the index and\n" +
			"handed out by the API. A list draws it, a search matches it, and a reader\n" +
			"sees it in a preview card before the page is even opened. When the two\n" +
			"answers differ, a page that says one thing in a list and another thing\n" +
			"when opened is the smallest of the problems: the index would hold a body\n" +
			"that does not match the file, and every later rebuild would keep it.\n"},
	}
}
