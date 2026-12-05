//! Coloured code blocks.
//!
//! The theme's stylesheet colours a block by class name, and the names are the
//! Go side's: `k` for a keyword, `s` for a string, `c1` for a comment, and so
//! on. Here the grammar comes from `syntect` and only the naming is ours, so a
//! block a theme has never heard of still comes out as plain source.
//!
//! Two things do not line up byte for byte with the Go renderer, and both are
//! in the markup rather than in the structure of a page: where one token ends
//! and the next begins, which each grammar decides for itself, and the line
//! break the Go formatter leaves off the end of a highlighted block. A run of
//! source whose grammar narrows it further than the Go one does can also be
//! named differently: a shell command the Go lexer calls a builtin comes out
//! here as plain punctuation. The page is the same page, the code the same
//! code, and a block the grammar does not know is plain text in both.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::OnceLock;

use comrak::adapters::SyntaxHighlighterAdapter;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// The one adapter a renderer shares: loaded grammars never change, and
/// loading them more than once is the only cost worth avoiding here.
pub static HIGHLIGHT: Highlight = Highlight;

/// A code fence rendered the way the theme's stylesheet expects it.
pub struct Highlight;

/// Whether a fence's language is one the highlighter can colour.
impl Highlight {
    pub fn knows(&self, language: &str) -> bool {
        syntax(language).is_some()
    }
}

impl SyntaxHighlighterAdapter for Highlight {
    fn write_highlighted(
        &self,
        output: &mut dyn Write,
        lang: Option<&str>,
        code: &str,
    ) -> io::Result<()> {
        let Some(syntax) = lang.and_then(syntax) else {
            return write_plain(output, code);
        };
        if code.is_empty() {
            return Ok(());
        }

        let mut state = ParseState::new(syntax);
        let mut stack = ScopeStack::new();
        let mut line = String::with_capacity(256);
        let syn_set = syntaxes();
        for text in code.split_inclusive('\n') {
            let ops = match state.parse_line(text, syn_set) {
                Ok(ops) => ops,
                // A grammar that gives up halfway leaves the rest of the block
                // as it was written, which is what a reader can still read.
                Err(_) => return write_plain(output, code),
            };
            line.clear();
            push_line_start(&mut line);
            let mut open: Option<&'static str> = None;
            let mut pos = 0;
            for (offset, op) in ops {
                if offset > pos {
                    write_span(&mut line, &mut open, &text[pos..offset], &stack);
                    pos = offset;
                }
                stack
                    .apply(&op)
                    .map_err(|err| io::Error::other(format!("scope: {err}")))?;
            }
            if pos < text.len() {
                write_span(&mut line, &mut open, &text[pos..], &stack);
            }
            if open.is_some() {
                line.push_str("</span>");
            }
            push_line_end(&mut line);
            output.write_all(line.as_bytes())?;
        }
        Ok(())
    }

    fn write_pre_tag(
        &self,
        output: &mut dyn Write,
        _attributes: HashMap<String, String>,
    ) -> io::Result<()> {
        // The language is named on the `code` element, one call later, and a
        // `data-lang` attribute belongs on the `pre` that is already open.
        output.write_all(b"<pre class=\"chroma\"")
    }

    fn write_code_tag(
        &self,
        output: &mut dyn Write,
        attributes: HashMap<String, String>,
    ) -> io::Result<()> {
        let lang = attributes
            .get("class")
            .and_then(|class| class.strip_prefix("language-"));
        match lang {
            Some(lang) => {
                output.write_all(b" data-lang=\"")?;
                output.write_all(escape(lang).as_bytes())?;
                output.write_all(b"\"><code>")
            }
            None => output.write_all(b"><code>"),
        }
    }
}

/// The grammars, read once from the dumps `syntect` carries.
fn syntaxes() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// The grammar for a fence's language: its name, or the extension a file of
/// that kind has, which is how the fence usually spells it.
///
/// Cached per thread as a borrowed `'static` reference so hot builds neither
/// linearly scan the syntax table nor clone `SyntaxReference` per code block.
fn syntax(lang: &str) -> Option<&'static SyntaxReference> {
    thread_local! {
        static CACHE: RefCell<HashMap<String, Option<&'static SyntaxReference>>> =
            RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        if let Some(&found) = cache.borrow().get(lang) {
            return found;
        }
        let syntaxes = syntaxes();
        let found = syntaxes
            .find_syntax_by_token(lang)
            .or_else(|| syntaxes.find_syntax_by_extension(lang));
        cache.borrow_mut().insert(lang.to_owned(), found);
        found
    })
}

/// A block the highlighter does not colour, written the way the Go renderer
/// writes one: escaped text, its own final line break, no spans.
fn write_plain(output: &mut dyn Write, code: &str) -> io::Result<()> {
    output.write_all(escape(code).as_bytes())
}

fn push_line_start(out: &mut String) {
    out.push_str("<span class=\"line\"><span class=\"cl\">");
}

fn push_line_end(out: &mut String) {
    out.push_str("</span></span>");
}

/// Streams one run of source directly into `line`, merging neighbouring runs
/// that share a class into one `<span>` without intermediate `Vec`/`String`
/// allocations.
fn write_span(line: &mut String, open: &mut Option<&'static str>, text: &str, stack: &ScopeStack) {
    if text.is_empty() {
        return;
    }
    let class = class_of(stack, text);
    if *open != Some(class) {
        if open.is_some() {
            line.push_str("</span>");
        }
        line.push_str("<span class=\"");
        line.push_str(class);
        line.push_str("\">");
        *open = Some(class);
    }
    escape_into(line, text);
}

/// Which of the theme's classes a run belongs to.
///
/// The test is on the innermost scope, because that is the one a grammar has
/// narrowed to the kind of thing it is; the outer ones only break ties.
fn class_of(stack: &ScopeStack, text: &str) -> &'static str {
    if text.bytes().all(|b| b.is_ascii_whitespace())
        || (!text.is_ascii() && text.chars().all(char::is_whitespace))
    {
        return "w";
    }
    let Some(&scope) = stack.as_slice().last() else {
        return "p";
    };
    thread_local! {
        static SCOPE_CLASSES: RefCell<HashMap<Scope, &'static str>> =
            RefCell::new(HashMap::with_capacity(64));
    }
    SCOPE_CLASSES.with(|cache| {
        if let Some(&class) = cache.borrow().get(&scope) {
            return class;
        }
        let class = classify_scope(&scope.build_string());
        cache.borrow_mut().insert(scope, class);
        class
    })
}

fn classify_scope(scope: &str) -> &'static str {
    let wrapped = |needle: &str| scope.contains(needle);
    if wrapped("comment") {
        if scope.contains("comment.line") && scope.contains("double-slash") {
            return "c1";
        }
        return "c1";
    }
    if wrapped("string") || wrapped("character") {
        return "s";
    }
    if wrapped("constant.numeric") {
        return "mi";
    }
    if wrapped("constant.language") {
        return "kc";
    }
    if wrapped("keyword.operator") {
        return "o";
    }
    if wrapped("storage.type") || wrapped("storage.modifier") || wrapped("keyword") {
        return "kd";
    }
    if wrapped("entity.name.function") || scope.ends_with("function") {
        return "nf";
    }
    if wrapped("entity.name.type") || wrapped("support.type") || wrapped("entity.name.class") {
        return "kt";
    }
    if wrapped("punctuation") {
        return "p";
    }
    if wrapped("meta.tag") || wrapped("entity.name.tag") {
        return "nt";
    }
    if wrapped("variable") || wrapped("entity.name") {
        return "nx";
    }
    "p"
}

/// Source text, escaped the way the Go formatter escapes it, quotes included:
/// the stylesheet colours the text, so a quote is a character in a page.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    escape_into(&mut out, text);
    out
}

fn escape_into(out: &mut String, text: &str) {
    let bytes = text.as_bytes();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let rep = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&#34;",
            b'\'' => "&#39;",
            _ => continue,
        };
        if start < i {
            out.push_str(&text[start..i]);
        }
        out.push_str(rep);
        start = i + 1;
    }
    if start < bytes.len() {
        out.push_str(&text[start..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(lang: &str, code: &str) -> String {
        let mut out = Vec::new();
        HIGHLIGHT.write_pre_tag(&mut out, HashMap::new()).unwrap();
        let mut attributes = HashMap::new();
        attributes.insert("class".to_owned(), format!("language-{lang}"));
        HIGHLIGHT.write_code_tag(&mut out, attributes).unwrap();
        HIGHLIGHT
            .write_highlighted(&mut out, Some(lang), code)
            .unwrap();
        out.extend_from_slice(b"</code></pre>");
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_block_is_one_span_per_line() {
        let html = rendered("go", "func main() {}\n");
        assert!(html.starts_with("<pre class=\"chroma\" data-lang=\"go\"><code>"));
        assert!(html.contains("<span class=\"line\"><span class=\"cl\">"));
        assert_eq!(html.matches("<span class=\"line\">").count(), 1);
        assert!(html.ends_with("</span></span></code></pre>"));
    }

    #[test]
    fn a_keyword_and_a_name_are_told_apart() {
        let html = rendered("go", "func main() {}\n");
        assert!(html.contains("<span class=\"kd\">func</span>"), "{html}");
        assert!(html.contains("<span class=\"w\"> </span>"), "{html}");
    }

    #[test]
    fn source_text_is_escaped_and_blank_lines_kept() {
        let html = rendered("go", "a < b\n\n");
        assert!(html.contains("&lt;"));
        assert_eq!(html.matches("<span class=\"line\">").count(), 2);
    }

    #[test]
    fn a_language_nothing_knows_is_still_source() {
        let html = rendered("xyzzy", "one <b>\n");
        assert!(html.contains("data-lang=\"xyzzy\""));
        assert!(html.contains("&lt;b&gt;"));
    }
}
