//! A body of markdown, rendered as the page that shows it.
//!
//! The grammar is CommonMark plus GitHub's extensions, which is what the Go
//! side's goldmark reads. `comrak` keeps the tree it parsed, so the headings a
//! page offers as a table of contents come from the same parse as its HTML
//! rather than from a second walk over the text.

use comrak::nodes::{AstNode, NodeValue};
use comrak::{Arena, Options, Plugins, parse_document};

use crate::render::highlight::HIGHLIGHT;
use crate::render::time;

/// One page's body, rendered once and read many times.
pub struct Rendered {
    /// The body as HTML, ready to be put inside a page.
    pub html: String,
    /// The headings a page has, in the order it has them. A theme lists the
    /// first two levels of these.
    pub toc: Vec<Heading>,
}

/// A heading, as a link into the page needs it.
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub id: String,
}

/// Strips a summary divider: an author who ends the summary with `<!--more-->`
/// has said where it ends, and the divider is markup about the body, not part
/// of it, so the page shows nothing where it stood. The Go renderer swaps the
/// node for one that draws nothing, which is this, on the tree.
fn undivided<'a>(root: &'a AstNode<'a>) -> &'a AstNode<'a> {
    let mut at = root.first_child();
    while let Some(node) = at {
        at = node.next_sibling();
        if let NodeValue::HtmlBlock(block) = &node.data.borrow().value
            && divider(&block.literal)
        {
            node.detach();
        }
    }
    root
}

/// Whether a block of markup is the divider: `<!--more-->`, spaced or not, in
/// any case.
fn divider(literal: &str) -> bool {
    let Some(rest) = literal.trim().strip_prefix("<!--") else {
        return false;
    };
    let Some(rest) = rest.strip_suffix("-->") else {
        return false;
    };
    rest.trim().eq_ignore_ascii_case("more")
}

/// Renders `body` under the site's markdown settings.
pub fn render(body: &str, markdown: &kite_site::config::Markdown) -> Rendered {
    let options = options(markdown);
    let arena = Arena::new();
    let root = parse_document(&arena, body, &options);
    let root = undivided(root);

    let toc = headings(root);

    let mut bytes = Vec::new();
    let mut plugins = Plugins::default();
    plugins.render.codefence_syntax_highlighter = Some(&HIGHLIGHT);
    if let Err(err) =
        comrak::html::format_document_with_plugins(root, &options, &mut bytes, &plugins)
    {
        // Nothing to fall back to: a document the formatter would not write
        // means a page without a body, which the page itself still shows.
        let _ = err;
    }
    let html = String::from_utf8_lossy(&bytes).into_owned();
    // Three shapes `comrak` writes differently from the Go renderer: a table's
    // alignment, a task list's box, and a footnote's furniture. They are
    // rewritten here, once, rather than in every theme that would show them.
    let html = goldmark(html);
    // The formatter closes every block with a line break. A highlighted block
    // the Go renderer writes closes without one, so the page that follows it
    // starts on the same line, and this is where that is put back.
    let html = closed(html);
    // The renderer writes headings without ids; the ids a link reaches them by
    // are this side's own, computed from the text the way the Go side does.
    let html = named(&html, &toc);
    Rendered { html, toc }
}

/// The options a site's `markdown:` section asks for.
///
/// Only the ones the Go side reads are set; anything else stays off, so a body
/// that could mean two things in two renderers is the one thing this does not
/// let a site decide.
fn options(markdown: &kite_site::config::Markdown) -> Options {
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.footnotes = true;
    options.extension.description_lists = true;
    options.render.unsafe_ = markdown.unsafe_html;
    options.render.hardbreaks = markdown.hard_wraps;
    options.parse.smart = markdown.typographer;
    options
}

/// Closes highlighted blocks without a line break before what follows them.
///
/// Only a block the highlighter wrote can be found here: an unadorned one is
/// the formatter's own, and keeps the break it has always had.
fn closed(html: String) -> String {
    const OPEN: &str = "<pre class=\"chroma\"";
    const END: &str = "</code></pre>";
    let mut out = String::with_capacity(html.len());
    let mut rest = html.as_str();
    while let Some(at) = rest.find(OPEN) {
        let from = at + OPEN.len();
        let Some(head) = rest[from..].find('>').map(|end| from + end) else {
            break;
        };
        let Some(close) = rest[head..].find(END).map(|end| head + end) else {
            break;
        };
        let after = close + END.len();
        let content = head + 1 + "<code>".len();
        match language(&rest[from..head]) {
            // A fence the lexer does not know is not code it may colour: the
            // Go renderer leaves it as plain escaped text, so this does too.
            Some(language) if HIGHLIGHT.knows(language) => {
                out.push_str(&rest[..after]);
                rest = rest[after..].strip_prefix('\n').unwrap_or(&rest[after..]);
            }
            known => {
                out.push_str(&rest[..at]);
                match known {
                    Some(language) => {
                        out.push_str(&format!("<pre><code class=\"language-{language}\">"))
                    }
                    None => out.push_str("<pre><code>"),
                }
                out.push_str(&rest[content..after]);
                rest = &rest[after..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The language a code block was opened as, if it named one.
fn language(head: &str) -> Option<&str> {
    head.strip_prefix(" data-lang=\"")
        .and_then(|head| head.strip_suffix('"'))
}

/// The three places `comrak` writes markup of its own rather than the markup
/// the Go renderer writes: a table's alignment, a task list's box, and a
/// footnote's references and back links.
fn goldmark(html: String) -> String {
    if !html.contains("footnote")
        && !html.contains(" align=")
        && !html.contains("checkbox")
        && !html.contains(" />")
    {
        return html;
    }
    let mut out = footnotes(&html);
    for (from, to) in [
        ("<th align=\"left\">", "<th style=\"text-align:left\">"),
        ("<th align=\"right\">", "<th style=\"text-align:right\">"),
        ("<th align=\"center\">", "<th style=\"text-align:center\">"),
        ("<td align=\"left\">", "<td style=\"text-align:left\">"),
        ("<td align=\"right\">", "<td style=\"text-align:right\">"),
        ("<td align=\"center\">", "<td style=\"text-align:center\">"),
        (
            "<input type=\"checkbox\" disabled=\"\" />",
            "<input disabled=\"\" type=\"checkbox\">",
        ),
        (
            "<input type=\"checkbox\" checked=\"\" disabled=\"\" />",
            "<input checked=\"\" disabled=\"\" type=\"checkbox\">",
        ),
        (
            "<section class=\"footnotes\" data-footnotes>\n<ol>",
            "<div class=\"footnotes\" role=\"doc-endnotes\">\n<hr>\n<ol>",
        ),
        ("</section>", "</div>"),
    ] {
        out = out.replace(from, to);
    }
    void_tags(out)
}

/// Writes an element that holds nothing the way the Go renderer writes one,
/// without the sliding slash the CommonMark formatter puts before the `>`.
fn void_tags(html: String) -> String {
    const VOID: [&str; 12] = [
        "area", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
        "wbr",
    ];
    let mut out = String::with_capacity(html.len());
    let mut rest = html.as_str();
    while let Some(at) = rest.find(" />") {
        let name = rest[..at]
            .rfind('<')
            .map(|start| {
                rest[start + 1..at]
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        out.push_str(&rest[..at]);
        out.push_str(if VOID.contains(&name) { ">" } else { " />" });
        rest = &rest[at + 3..];
    }
    out.push_str(rest);
    out
}

/// Rewrites footnotes from `comrak`'s labels and text ids to the numbered
/// ones the Go renderer addresses them by: a reference is numbered where it is
/// read, and its definition links back to it.
fn footnotes(html: &str) -> String {
    const SUP: &str = "<sup class=\"footnote-ref\">";
    const END: &str = "</sup>";
    let mut numbered: Vec<(String, String)> = Vec::new();
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find(SUP) {
        out.push_str(&rest[..at]);
        let tail = &rest[at + SUP.len()..];
        let Some(end) = tail.find(END) else {
            out.push_str(SUP);
            rest = tail;
            continue;
        };
        let label = tail.find("href=\"#fn-").and_then(|found| {
            let start = found + "href=\"#fn-".len();
            tail[start..].find('"').map(|len| &tail[start..start + len])
        });
        let number = tail.find("data-footnote-ref>").and_then(|found| {
            let start = found + "data-footnote-ref>".len();
            tail[start..].find('<').map(|len| &tail[start..start + len])
        });
        match (label, number) {
            (Some(label), Some(number)) => {
                out.push_str(&format!(
                    "<sup id=\"fnref:{number}\"><a href=\"#fn:{number}\" class=\"footnote-ref\" role=\"doc-noteref\">{number}</a></sup>"
                ));
                numbered.push((label.to_owned(), number.to_owned()));
            }
            _ => out.push_str(&tail[..end + END.len()]),
        }
        rest = &tail[end + END.len()..];
    }
    out.push_str(rest);

    for (label, number) in numbered {
        out = out.replace(
            &format!("<li id=\"fn-{label}\">"),
            &format!("<li id=\"fn:{number}\">"),
        );
        let changed = format!("<a href=\"#fnref-{label}\" class=\"footnote-backref\"");
        while let Some(at) = out.find(&changed) {
            let Some(end) = out[at..].find("</a>").map(|len| at + len + "</a>".len()) else {
                break;
            };
            out.replace_range(
                at..end,
                &format!(
                    "<a href=\"#fnref:{number}\" class=\"footnote-backref\" role=\"doc-backlink\">&#x21a9;&#xfe0e;</a>"
                ),
            );
        }
        // A back link follows the words it answers with a hard space, which is
        // how a reader tells it from the sentence.
        out = out.replace(" <a href=\"#fnref:", "&#160;<a href=\"#fnref:");
    }
    out.replace("</section>", "</div>")
}

/// The headings a page has, with the ids the page's HTML carries.
fn headings<'a>(root: &'a AstNode<'a>) -> Vec<Heading> {
    let mut taken: Vec<String> = Vec::new();
    let mut toc = Vec::new();
    for node in root.descendants() {
        let NodeValue::Heading(ref heading) = node.data.borrow().value else {
            continue;
        };
        let text = text_of(node);
        let base = match anchor(&text) {
            id if id.is_empty() => "heading".to_owned(),
            id => id,
        };
        let mut id = base.clone();
        // A second heading with the same words is reached by the same id plus
        // how many came before it, so every heading stays addressable.
        let mut repeat = 1;
        while taken.contains(&id) {
            id = format!("{base}-{repeat}");
            repeat += 1;
        }
        taken.push(id.clone());
        toc.push(Heading {
            level: heading.level,
            text,
            id,
        });
    }
    toc
}

/// Turns a heading's text into the id a link reaches it by, the way GitHub
/// does: in lower case, letters and digits of any script kept along with `-`
/// and `_`, a space made a `-`, and other punctuation dropped. So 近况 stays
/// 近况 and says which section a link points at.
fn anchor(text: &str) -> String {
    let mut out = String::new();
    for ch in text.to_lowercase().chars() {
        match ch {
            ' ' => out.push('-'),
            ch if ch.is_alphanumeric() || ch == '-' || ch == '_' => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Puts the ids into the headings of the rendered page.
///
/// The renderer emits each heading as `<h2>` with no attributes, and a heading
/// may sit inside a quotation or a list, so the tags are taken in the order
/// they appear. A body that writes a heading itself, with raw HTML, is where
/// this reads the two apart badly; the count is the guard: a page whose tags do
/// not line up is left without ids rather than given the wrong ones.
fn named(html: &str, toc: &[Heading]) -> String {
    // A body that writes a heading itself, with raw HTML, is where tag order
    // stops being heading order. The count is the guard: a page whose tags do
    // not line up is left without ids rather than given the wrong ones.
    if headings_in(html).count() != toc.len() {
        return html.to_owned();
    }

    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut next = 0;
    while let Some(at) = rest.find("<h") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let level = rest.as_bytes().get(2).copied().unwrap_or(b'0');
        let heading = (b'1'..=b'6').contains(&level) && rest.as_bytes().get(3) == Some(&b'>');
        match toc.get(next).filter(|_| heading) {
            Some(heading) if heading.level == level - b'0' => {
                out.push_str(&format!("<h{} id=\"{}\">", level - b'0', heading.id));
                rest = &rest[4..];
                next += 1;
            }
            _ => {
                out.push_str("<h");
                rest = &rest[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The heading tags a rendered page has, in the order it has them.
fn headings_in(html: &str) -> impl Iterator<Item = (u8, usize)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(found) = html[at..].find("<h") {
            let start = at + found;
            let bytes = html.as_bytes();
            at = start + 2;
            let level = bytes.get(start + 2).copied()?;
            if (b'1'..=b'6').contains(&level) && bytes.get(start + 3) == Some(&b'>') {
                return Some((level, start));
            }
        }
        None
    })
}

/// What a heading says, as its own text: the words inside it, with markup
/// dropped and a line break read as the space it is to a reader.
fn text_of<'a>(node: &'a AstNode<'a>) -> String {
    let mut out = String::new();
    collect(node, &mut out);
    out.trim().to_owned()
}

fn collect<'a>(node: &'a AstNode<'a>, out: &mut String) {
    for child in node.children() {
        match &child.data.borrow().value {
            NodeValue::Text(text) => out.push_str(text),
            NodeValue::Code(code) => out.push_str(&code.literal),
            NodeValue::SoftBreak | NodeValue::LineBreak => out.push(' '),
            _ => collect(child, out),
        }
    }
}

/// The date a page shows, in the words its language pack uses.
///
/// The layouts are Go's, because a theme's language pack writes them: `Jan 2` is
/// a layout, not a string, and a pattern this reader does not know is printed as
/// written rather than guessed at.
pub fn date(unix: i64, short: &str, long: &str, build_year: i32) -> time::Date {
    let at = time::instant(unix);
    let year = time::year(&at);
    time::Date {
        iso: time::format(&at, "2006-01-02"),
        short: time::format(&at, short),
        long: time::format(&at, long),
        year,
        // A date without a year reads as this year, so an older one says which.
        show_year: year != build_year,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(yaml: &str) -> kite_site::config::Markdown {
        serde_yaml::from_str(yaml).expect("the section's defaults")
    }

    #[test]
    fn a_heading_opens_a_fragment_a_contents_line_can_reach() {
        let rendered = render("## One\n\ntext\n\n## Two words\n", &site("{}"));
        assert!(
            rendered.html.contains(r#"<h2 id="one">One</h2>"#),
            "{}",
            rendered.html
        );
        let ids: Vec<&str> = rendered.toc.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, ["one", "two-words"]);
    }

    #[test]
    fn a_heading_keeps_the_words_it_is_made_of() {
        let rendered = render("# The *good* `code`\n", &site("{}"));
        assert_eq!(rendered.toc[0].text, "The good code");
        assert_eq!(rendered.toc[0].id, "the-good-code");
    }

    #[test]
    fn a_repeated_heading_is_still_told_apart() {
        let rendered = render("# One\n\n# One\n\n# One\n", &site("{}"));
        let ids: Vec<&str> = rendered.toc.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, ["one", "one-1", "one-2"]);
    }

    #[test]
    fn a_heading_that_says_nothing_is_called_heading() {
        let rendered = render("# !!!\n", &site("{}"));
        assert_eq!(rendered.toc[0].id, "heading");
    }

    #[test]
    fn githubs_extensions_are_read() {
        let rendered = render("| a | b |\n|---|---|\n| c | d |\n\n~~no~~\n", &site("{}"));
        assert!(rendered.html.contains("<table>"), "{}", rendered.html);
        assert!(rendered.html.contains("<del>no</del>"), "{}", rendered.html);
    }

    #[test]
    fn a_table_says_where_its_cells_stand_the_way_the_go_renderer_says_it() {
        let rendered = render("| a | b |\n|:--|--:|\n| c | d |\n", &site("{}"));
        assert!(
            rendered
                .html
                .contains("<th style=\"text-align:left\">a</th>"),
            "{}",
            rendered.html
        );
        assert!(
            rendered
                .html
                .contains("<td style=\"text-align:right\">d</td>"),
            "{}",
            rendered.html
        );
    }

    #[test]
    fn a_task_list_says_which_boxes_are_ticked() {
        let rendered = render("- [x] done\n- [ ] not\n", &site("{}"));
        assert!(
            rendered
                .html
                .contains("<input checked=\"\" disabled=\"\" type=\"checkbox\">"),
            "{}",
            rendered.html
        );
        assert!(
            rendered
                .html
                .contains("<input disabled=\"\" type=\"checkbox\">"),
            "{}",
            rendered.html
        );
    }

    #[test]
    fn a_footnote_is_numbered_and_linked_back_the_way_the_go_renderer_links_it() {
        let rendered = render("A note.[^one]\n\n[^one]: The note itself.\n", &site("{}"));
        assert!(
            rendered.html.contains(
                "<sup id=\"fnref:1\"><a href=\"#fn:1\" class=\"footnote-ref\" role=\"doc-noteref\">1</a></sup>"
            ),
            "{}",
            rendered.html
        );
        assert!(
            rendered
                .html
                .contains("<div class=\"footnotes\" role=\"doc-endnotes\">\n<hr>\n<ol>"),
            "{}",
            rendered.html
        );
        assert!(
            rendered.html.contains("<li id=\"fn:1\">"),
            "{}",
            rendered.html
        );
        assert!(
            rendered.html.contains(
                "The note itself.&#160;<a href=\"#fnref:1\" class=\"footnote-backref\" role=\"doc-backlink\">&#x21a9;&#xfe0e;</a>"
            ),
            "{}",
            rendered.html
        );
    }

    #[test]
    fn a_fence_without_a_language_is_text_and_not_code_to_colour() {
        let rendered = render("```\nplain <b>\n```\n", &site("{}"));
        assert!(
            rendered
                .html
                .contains("<pre><code>plain &lt;b&gt;\n</code></pre>\n"),
            "{}",
            rendered.html
        );

        let rendered = render("```nothing\nwhatever <b>\n```\n", &site("{}"));
        assert!(
            rendered.html.contains(
                "<pre><code class=\"language-nothing\">whatever &lt;b&gt;\n</code></pre>"
            ),
            "{}",
            rendered.html
        );
    }

    #[test]
    fn an_element_that_holds_nothing_is_written_without_a_slash() {
        let rendered = render("![alt](/one.png)\n", &site("{}"));
        assert!(
            rendered.html.contains("<img src=\"/one.png\" alt=\"alt\">"),
            "{}",
            rendered.html
        );
    }

    #[test]
    fn html_in_a_body_is_left_out_unless_the_site_says_otherwise() {
        // Both renderers, Go and Rust, stand raw HTML aside the same way: a
        // comment where the tag was, which no reader sees and no script runs.
        let rendered = render("<b>bold</b>\n", &site("{}"));
        assert!(
            rendered.html.contains("<!-- raw HTML omitted -->"),
            "{}",
            rendered.html
        );

        let rendered = render("<b>bold</b>\n", &site("unsafeHTML: true"));
        assert!(rendered.html.contains("<b>bold</b>"), "{}", rendered.html);
    }

    #[test]
    fn a_body_that_writes_its_own_headings_keeps_the_ids_it_was_given() {
        let rendered = render("<h2>raw</h2>\n\n## Real\n", &site("unsafeHTML: true"));
        // The raw tag comes first and is not one of the headings read, so the
        // count no longer lines up and the page keeps what the renderer wrote.
        assert!(rendered.html.contains("<h2>raw</h2>"), "{}", rendered.html);
        assert!(rendered.html.contains("<h2>Real</h2>"), "{}", rendered.html);
    }
}
