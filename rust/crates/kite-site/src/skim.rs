//! What a list shows of an item's body, read without rendering it: the excerpt,
//! how long it is and the pictures it shows.
//!
//! This is `markdown.Skim` on the Go side, and the excerpt and the pictures have
//! to agree with it byte for byte, because both end up in the index and the
//! excerpt comes back out of the API. It is not the renderer: it knows which
//! blocks a reader reads and which of them an excerpt keeps, and nothing about
//! how a page draws them.
//!
//! The rules, as the Go side states them:
//!
//! - An excerpt is the prose a body opens with: its paragraphs and list items in
//!   order, without the headings, quotations, tables, code and raw HTML between
//!   them, cut at a word near [`EXCERPT_LIMIT`]. A top level `<!--more-->` says
//!   where the summary ends, so what comes before it is kept whole.
//! - A word is what a reader reads: paragraphs, list items, the text of a
//!   heading, a table cell or a defined term. Code, pictures and markup are not
//!   read. A CJK character counts one word of its own, since those scripts put
//!   no spaces between words.
//! - Pictures are listed as written, in the order the body shows them.
//!
//! A shortcode is markup here: a tag on a line of its own is skipped, an inline
//! tag is left out of the text it sits in, and the words a pair of tags encloses
//! are read like any others. What a tag draws -- which the Go side learns from
//! the theme's template, and which may not even be words -- is a question for
//! the renderer, not for a list.

use std::collections::HashMap;
use std::rc::Rc;

use crate::entities;

/// About how many characters an excerpt keeps.
pub const EXCERPT_LIMIT: usize = 220;

/// What a list shows of a body.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Skim {
    pub excerpt: String,
    pub words: i64,
    pub cjk: i64,
    pub images: Vec<String>,
}

/// Reads a body the way a listing does.
pub fn skim(body: &str) -> Skim {
    let mut scan = Scan::new(body);
    scan.run();
    let pieces = scan.pieces;
    let more = scan.more;

    let mut words = 0;
    let mut cjk = 0;
    for piece in &pieces {
        let (read_words, read_cjk) = count_words(&piece.read);
        words += read_words;
        cjk += read_cjk;
    }

    let excerpt = match more {
        Some(at) => {
            let before = prose(&pieces[..at], None);
            match before.is_empty() {
                // A divider with no prose before it says nothing, so the whole
                // body stands in for the summary.
                true => prose(&pieces, Some(EXCERPT_LIMIT)),
                false => before,
            }
        }
        None => prose(&pieces, Some(EXCERPT_LIMIT)),
    };

    Skim {
        excerpt,
        words,
        cjk,
        images: scan.images,
    }
}

/// The excerpt of a body, which is what a description becomes when an author
/// has not written one.
pub fn excerpt(body: &str) -> String {
    skim(body).excerpt
}

/// One run of text the body reads, and whether an excerpt keeps it.
struct Piece {
    read: String,
    excerpt: bool,
}

/// The prose an excerpt keeps, joined by a space and cut near the limit.
fn prose(pieces: &[Piece], limit: Option<usize>) -> String {
    let mut parts = Vec::new();
    let mut length = 0usize;
    for piece in pieces.iter().filter(|piece| piece.excerpt) {
        let text = piece.read.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        length += text.chars().count() + 1;
        parts.push(text);
        if limit.is_some_and(|limit| length > limit) {
            break;
        }
    }
    let joined = parts.join(" ");
    match limit {
        Some(limit) => truncate(&joined, limit),
        None => joined,
    }
}

/// Counts words, and how many of them are CJK characters.
///
/// Punctuation neither starts a word nor ends one: it is skipped without
/// clearing the run that is open, so `https://example.com/x` is one word and
/// `don't` is one. A CJK character is a word of its own.
fn count_words(text: &str) -> (i64, i64) {
    let mut words = 0;
    let mut cjk = 0;
    let mut in_word = false;
    for ch in text.chars() {
        if is_cjk(ch) {
            cjk += 1;
            in_word = false;
        } else if ch.is_whitespace() {
            in_word = false;
        } else if (is_letter(ch) || is_digit(ch)) && !in_word {
            words += 1;
            in_word = true;
        }
    }
    (words + cjk, cjk)
}

/// A letter, as the Go side counts one: a character in a letter category, not a
/// number written as a letter. Rust's own test also takes letter numerals such
/// as `Ⅳ`, which Go does not, so those are taken back out.
fn is_letter(ch: char) -> bool {
    ch.is_alphabetic() && !is_letter_number(ch)
}

/// The scripts that write without spaces between words, character for
/// character as Go's Unicode tables name them.
fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        // Han
        0x2E80..=0x2E99
            | 0x2E9B..=0x2EF3
            | 0x2F00..=0x2FD5
            | 0x3005..=0x3005
            | 0x3007..=0x3007
            | 0x3021..=0x3029
            | 0x3038..=0x303B
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFA6D
            | 0xFA70..=0xFAD9
            | 0x16FE2..=0x16FE3
            | 0x16FF0..=0x16FF6
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B81D
            | 0x2B820..=0x2CEAD
            | 0x2CEB0..=0x2EBE0
            | 0x2EBF0..=0x2EE5D
            | 0x2F800..=0x2FA1D
            | 0x30000..=0x3134A
            | 0x31350..=0x33479
            // Hiragana
            | 0x3041..=0x3096
            | 0x309D..=0x309F
            | 0x1B001..=0x1B11F
            | 0x1B132..=0x1B132
            | 0x1B150..=0x1B152
            | 0x1F200..=0x1F200
            // Katakana
            | 0x30A1..=0x30FA
            | 0x30FD..=0x30FF
            | 0x31F0..=0x31FF
            | 0x32D0..=0x32FE
            | 0x3300..=0x3357
            | 0xFF66..=0xFF6F
            | 0xFF71..=0xFF9D
            | 0x1AFF0..=0x1AFF3
            | 0x1AFF5..=0x1AFFB
            | 0x1AFFD..=0x1AFFE
            | 0x1B000..=0x1B000
            | 0x1B120..=0x1B122
            | 0x1B155..=0x1B155
            | 0x1B164..=0x1B167
            // Hangul
            | 0x1100..=0x11FF
            | 0x302E..=0x302F
            | 0x3131..=0x318E
            | 0x3200..=0x321E
            | 0x3260..=0x327E
            | 0xA960..=0xA97C
            | 0xAC00..=0xD7A3
            | 0xD7B0..=0xD7C6
            | 0xD7CB..=0xD7FB
            | 0xFFA0..=0xFFBE
            | 0xFFC2..=0xFFC7
            | 0xFFCA..=0xFFCF
            | 0xFFD2..=0xFFD7
            | 0xFFDA..=0xFFDC
    )
}

/// A digit, as the Go side counts one: `unicode.IsDigit` is the decimal digits
/// of every script, and no other number.
fn is_digit(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0030..=0x0039
            | 0x0660..=0x0669
            | 0x06F0..=0x06F9
            | 0x07C0..=0x07C9
            | 0x0966..=0x096F
            | 0x09E6..=0x09EF
            | 0x0A66..=0x0A6F
            | 0x0AE6..=0x0AEF
            | 0x0B66..=0x0B6F
            | 0x0BE6..=0x0BEF
            | 0x0C66..=0x0C6F
            | 0x0CE6..=0x0CEF
            | 0x0D66..=0x0D6F
            | 0x0DE6..=0x0DEF
            | 0x0E50..=0x0E59
            | 0x0ED0..=0x0ED9
            | 0x0F20..=0x0F29
            | 0x1040..=0x1049
            | 0x1090..=0x1099
            | 0x17E0..=0x17E9
            | 0x1810..=0x1819
            | 0x1946..=0x194F
            | 0x19D0..=0x19D9
            | 0x1A80..=0x1A89
            | 0x1A90..=0x1A99
            | 0x1B50..=0x1B59
            | 0x1BB0..=0x1BB9
            | 0x1C40..=0x1C49
            | 0x1C50..=0x1C59
            | 0xA620..=0xA629
            | 0xA8D0..=0xA8D9
            | 0xA900..=0xA909
            | 0xA9D0..=0xA9D9
            | 0xA9F0..=0xA9F9
            | 0xAA50..=0xAA59
            | 0xABF0..=0xABF9
            | 0xFF10..=0xFF19
            | 0x104A0..=0x104A9
            | 0x10D30..=0x10D39
            | 0x10D40..=0x10D49
            | 0x11066..=0x1106F
            | 0x110F0..=0x110F9
            | 0x11136..=0x1113F
            | 0x111D0..=0x111D9
            | 0x112F0..=0x112F9
            | 0x11450..=0x11459
            | 0x114D0..=0x114D9
            | 0x11650..=0x11659
            | 0x116C0..=0x116C9
            | 0x116D0..=0x116E3
            | 0x11730..=0x11739
            | 0x118E0..=0x118E9
            | 0x11950..=0x11959
            | 0x11BF0..=0x11BF9
            | 0x11C50..=0x11C59
            | 0x11D50..=0x11D59
            | 0x11DA0..=0x11DA9
            | 0x11DE0..=0x11DE9
            | 0x11F50..=0x11F59
            | 0x16130..=0x16139
            | 0x16A60..=0x16A69
            | 0x16AC0..=0x16AC9
            | 0x16B50..=0x16B59
            | 0x16D70..=0x16D79
            | 0x1CCF0..=0x1CCF9
            | 0x1D7CE..=0x1D7FF
            | 0x1E140..=0x1E149
            | 0x1E2F0..=0x1E2F9
            | 0x1E4F0..=0x1E4F9
            | 0x1E5F1..=0x1E5FA
            | 0x1E950..=0x1E959
            | 0x1FBF0..=0x1FBF9
    )
}

/// A number written as a letter, as `Ⅰ` and `〇` are: Go counts these as neither
/// a letter nor a digit, so they make no word.
fn is_letter_number(ch: char) -> bool {
    matches!(
        ch as u32,
        0x16EE..=0x16F0
            | 0x2160..=0x2182
            | 0x2185..=0x2188
            | 0x3007..=0x3007
            | 0x3021..=0x3029
            | 0x3038..=0x303A
            | 0xA6E6..=0xA6EF
            | 0x10140..=0x10174
            | 0x10341..=0x10341
            | 0x1034A..=0x1034A
            | 0x103D1..=0x103D5
            | 0x12400..=0x1246E
            | 0x16FF4..=0x16FF6
    )
}

/// Cuts at a word near the limit and marks the cut, so that an excerpt does not
/// end mid-word where it can help it. Text with no spaces to cut at, as Chinese
/// has, is cut at the limit.
fn truncate(text: &str, limit: usize) -> String {
    let runes: Vec<char> = text.chars().collect();
    if runes.len() <= limit {
        return text.to_owned();
    }
    let mut cut: String = runes[..limit].iter().collect();
    if let Some(at) = cut.rfind(' ')
        && at > cut.len() / 2
    {
        cut.truncate(at);
    }
    // Cut inside math between \( and \), or \[ and \], the reader would get the
    // source rather than a formula, so the excerpt stops before it.
    for (open, close) in [("\u{5c}(", "\u{5c})"), ("\u{5c}[", "\u{5c}]")] {
        if let Some(at) = cut.rfind(open)
            && Some(at) > cut.rfind(close)
        {
            cut.truncate(at);
        }
    }
    let cut = cut.trim_end_matches([
        ' ', ',', '.', ';', ':', '\u{ff0c}', '\u{3001}', '\u{ff1b}', '\u{ff1a}',
    ]);
    format!("{cut}\u{2026}")
}

/// A body being read one block at a time.
struct Scan<'a> {
    lines: Vec<&'a str>,
    at: usize,
    pieces: Vec<Piece>,
    images: Vec<String>,
    /// Where the divider fell in `pieces`, when the body has one.
    more: Option<usize>,
    /// The shortcodes whose tag opened a pair and whose closing tag has not
    /// come yet. What a pair encloses is read for its words, but it is a
    /// shortcode's, so an excerpt leaves it out.
    open_tags: Vec<String>,
    /// The addresses of the links and pictures a body refers to by name.
    refs: Rc<HashMap<String, String>>,
}

/// A shortcode tag standing on a line of its own.
struct Tag {
    name: String,
    closing: bool,
    self_closed: bool,
}

impl<'a> Scan<'a> {
    fn new(body: &'a str) -> Self {
        let lines: Vec<&'a str> = body.lines().collect();
        let refs = references(&lines);
        Scan {
            lines,
            at: 0,
            pieces: Vec::new(),
            images: Vec::new(),
            more: None,
            open_tags: Vec::new(),
            refs: Rc::new(refs),
        }
    }

    fn peek(&self) -> Option<&'a str> {
        self.lines.get(self.at).copied()
    }

    fn run(&mut self) {
        while let Some(line) = self.peek() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                self.at += 1;
                continue;
            }
            if let Some(tag) = tag(trimmed) {
                self.shortcode(tag);
                continue;
            }
            if is_more(trimmed) {
                if self.open_tags.is_empty() {
                    self.more = Some(self.pieces.len());
                }
                self.at += 1;
                continue;
            }
            if fence(line).is_some() {
                self.skip_fence();
                continue;
            }
            if let Some(text) = heading(line) {
                self.at += 1;
                self.push(&[text], false);
                continue;
            }
            if is_rule(trimmed) {
                self.at += 1;
                continue;
            }
            if quote(line).is_some() {
                self.quote();
                continue;
            }
            if is_html(line) {
                self.skip_html();
                continue;
            }
            if let Some((_, rest)) = footnote(line) {
                self.at += 1;
                self.push(&[rest], false);
                self.skip_continuation();
                continue;
            }
            if is_table_start(&self.lines, self.at) {
                self.table();
                continue;
            }
            // A reference definition says where a name points and is not itself
            // part of the prose, so it is read for nothing.
            if reference_definition(line).is_some() {
                self.at += 1;
                continue;
            }
            if indented(line) {
                self.skip_indented();
                continue;
            }
            if list_marker(line).is_some() {
                self.list();
                continue;
            }
            self.paragraph();
        }
    }

    /// Takes a tag on a line of its own: a closing tag ends the pair it names, an
    /// opening tag that has a closing tag somewhere below opens one, and a tag
    /// with nothing inside is markup and nothing else.
    fn shortcode(&mut self, tag: Tag) {
        self.at += 1;
        if tag.closing {
            if let Some(at) = self.open_tags.iter().rposition(|name| *name == tag.name) {
                self.open_tags.truncate(at);
            }
            return;
        }
        if tag.self_closed || !self.has_closing_tag(&tag.name) {
            return;
        }
        self.open_tags.push(tag.name);
    }

    /// Whether a closing tag for this shortcode stands on a line of its own
    /// somewhere below, which is what makes the opening one a pair.
    fn has_closing_tag(&self, name: &str) -> bool {
        self.lines[self.at.min(self.lines.len())..]
            .iter()
            .any(|line| match tag(line.trim()) {
                Some(tag) => tag.closing && tag.name == name,
                None => false,
            })
    }

    /// Adds one block of text: its lines are read as one run of prose, since a
    /// soft line break is a space to a reader.
    fn push(&mut self, lines: &[String], excerpt: bool) {
        let refs = Rc::clone(&self.refs);
        let mut images = Vec::new();
        let read = read_inline(&lines.join("\n"), &mut images, &refs);
        self.images.extend(images);
        if read.trim().is_empty() {
            return;
        }
        self.pieces.push(Piece {
            read,
            excerpt: excerpt && self.open_tags.is_empty(),
        });
    }

    fn skip_continuation(&mut self) {
        while let Some(line) = self.peek() {
            if line.trim().is_empty() || !line.starts_with(' ') && !line.starts_with('\t') {
                return;
            }
            self.at += 1;
        }
    }

    fn skip_fence(&mut self) {
        let open = fence(self.peek().unwrap_or_default()).unwrap_or_default();
        self.at += 1;
        while let Some(line) = self.peek() {
            self.at += 1;
            if fence(line)
                .is_some_and(|close| close.len() >= open.len() && close.starts_with(&open[..1]))
            {
                return;
            }
        }
    }

    fn skip_indented(&mut self) {
        while let Some(line) = self.peek() {
            if line.trim().is_empty() {
                self.at += 1;
                continue;
            }
            if !indented(line) {
                return;
            }
            self.at += 1;
        }
    }

    fn skip_html(&mut self) {
        // Markup that closes itself stands alone; a block that opens a tag runs
        // until the line that closes it, or until a blank line.
        if closes_on(self.peek().unwrap_or_default().trim()) {
            self.at += 1;
            return;
        }
        self.at += 1;
        while let Some(line) = self.peek() {
            if line.trim().is_empty() {
                return;
            }
            let done = closes_on(line.trim());
            self.at += 1;
            if done {
                return;
            }
        }
    }

    fn quote(&mut self) {
        let mut inner = Vec::new();
        while let Some(line) = self.peek() {
            match quote(line) {
                Some(rest) => {
                    inner.push(rest);
                    self.at += 1;
                }
                // A lazy continuation belongs to the quotation's paragraph.
                None if !line.trim().is_empty() && !starts_block(line) => {
                    inner.push(line.trim().to_owned());
                    self.at += 1;
                }
                None => break,
            }
        }
        // A quotation is read for its words but never for the excerpt.
        let body = inner.join("\n");
        let mut nested = Scan {
            refs: Rc::clone(&self.refs),
            ..Scan::new(&body)
        };
        nested.run();
        for mut piece in nested.pieces {
            piece.excerpt = false;
            self.pieces.push(piece);
        }
        self.images.extend(nested.images);
    }

    fn table(&mut self) {
        // A header row, a delimiter row, then rows until the table ends.
        for cell in cells(self.peek().unwrap_or_default()) {
            self.push(&[cell], false);
        }
        self.at += 2;
        while let Some(line) = self.peek() {
            if line.trim().is_empty() || !line.contains('|') {
                return;
            }
            for cell in cells(line) {
                self.push(&[cell], false);
            }
            self.at += 1;
        }
    }

    fn list(&mut self) {
        let mut item: Vec<String> = Vec::new();
        while let Some(line) = self.peek() {
            if line.trim().is_empty() {
                self.flush_item(&mut item);
                self.at += 1;
                continue;
            }
            if let Some(rest) = list_marker(line) {
                self.flush_item(&mut item);
                item.push(task_box(rest).to_owned());
                self.at += 1;
                continue;
            }
            // A fenced block inside an item is code, and a nested list is a list
            // of its own: both end the text this item reads.
            if fence(line).is_some() {
                self.flush_item(&mut item);
                self.skip_fence();
                continue;
            }
            if !line.starts_with(' ') && !line.starts_with('\t') && starts_block(line) {
                self.flush_item(&mut item);
                return;
            }
            item.push(line.trim().to_owned());
            self.at += 1;
        }
        self.flush_item(&mut item);
    }

    fn flush_item(&mut self, item: &mut Vec<String>) {
        if item.is_empty() {
            return;
        }
        self.push(item, true);
        item.clear();
    }

    fn paragraph(&mut self) {
        let mut lines = vec![self.peek().unwrap_or_default().trim().to_owned()];
        self.at += 1;
        // A setext underline makes the paragraph a heading, which is read for
        // its words and left out of the excerpt.
        let mut setext = false;
        while let Some(line) = self.peek() {
            if line.trim().is_empty() {
                break;
            }
            if is_setext(line) {
                setext = true;
                self.at += 1;
                break;
            }
            if fence(line).is_some()
                || heading(line).is_some()
                || starts_block(line)
                || definition(line).is_some()
                || reference_definition(line).is_some()
            {
                break;
            }
            lines.push(line.trim().to_owned());
            self.at += 1;
        }
        // `Term\n: Its description` reads the term and its description apart:
        // both are words, only the descriptions are prose, and a term may have
        // more than one of them.
        if self.peek().and_then(definition).is_some() {
            self.push(&lines, false);
            while let Some(text) = self.peek().and_then(definition) {
                self.at += 1;
                let mut description = vec![text];
                while let Some(line) = self.peek() {
                    if line.trim().is_empty() || starts_block(line) || definition(line).is_some() {
                        break;
                    }
                    description.push(line.trim().to_owned());
                    self.at += 1;
                }
                self.push(&description, true);
            }
            return;
        }
        self.push(&lines, !setext);
    }
}

/// `<!--more-->`, spaced or not, in any case.
fn is_more(line: &str) -> bool {
    match line
        .strip_prefix("<!--")
        .and_then(|rest| rest.strip_suffix("-->"))
    {
        Some(inner) => inner.trim().eq_ignore_ascii_case("more"),
        None => false,
    }
}

/// The fence a line opens or closes, if it is one.
fn fence(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let marks: String = trimmed
        .chars()
        .take_while(|ch| *ch == '`' || *ch == '~')
        .collect();
    if marks.len() < 3 {
        return None;
    }
    // A backtick fence's info string may not hold a backtick of its own.
    if marks.starts_with('`') && trimmed[marks.len()..].contains('`') {
        return None;
    }
    Some(marks)
}

/// The text of an ATX heading.
fn heading(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let hashes: String = trimmed.chars().take_while(|ch| *ch == '#').collect();
    if hashes.is_empty() || hashes.len() > 6 {
        return None;
    }
    let rest = &trimmed[hashes.len()..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    Some(rest.trim().trim_end_matches('#').trim_end().to_owned())
}

/// The underline that turns the paragraph above it into a heading.
fn is_setext(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty()
        && (trimmed.chars().all(|ch| ch == '=') || trimmed.chars().all(|ch| ch == '-'))
}

fn is_rule(trimmed: &str) -> bool {
    let marks: Vec<char> = trimmed.chars().filter(|ch| !ch.is_whitespace()).collect();
    match marks.first() {
        Some(first @ ('-' | '*' | '_')) => marks.len() >= 3 && marks.iter().all(|ch| ch == first),
        _ => false,
    }
}

/// The rest of a quotation line.
fn quote(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    trimmed
        .strip_prefix('>')
        .map(|rest| rest.strip_prefix(' ').unwrap_or(rest).to_owned())
}

/// The tags CommonMark reads as block markup: opening one of these starts an
/// html block whatever else the line says.
const BLOCK_TAGS: [&str; 62] = [
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// Whether this line opens an html block.
///
/// A tag can be block markup for two reasons and no more: it is one of the tags
/// CommonMark lists, or the tag is the whole line. `<b>raw html</b>` is neither
/// -- `b` is an inline tag and the line says more than the tag -- so it is a
/// paragraph with markup in it, and its words are read like any others.
fn is_html(line: &str) -> bool {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix('<') else {
        return false;
    };
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    match rest.chars().next() {
        Some('!') | Some('?') => true,
        Some(ch) if ch.is_ascii_alphabetic() => {
            // A tag's name is letters, digits and hyphens; anything else after it
            // is not a tag, which keeps `<https://example.test>` an autolink.
            let name = rest
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
                .count();
            let (name, after) = rest.split_at(name);
            match after.chars().next() {
                Some(ch) if ch.is_whitespace() || ch == '>' || ch == '/' => {
                    BLOCK_TAGS.iter().any(|tag| tag.eq_ignore_ascii_case(name))
                        || whole_line_tag(rest)
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// Whether the line is one tag and nothing else.
fn whole_line_tag(tag: &str) -> bool {
    // The tag ends at a `>` outside quotes: an attribute may spell one.
    let mut quote = None;
    for (at, ch) in tag.char_indices() {
        match quote {
            Some(open) => {
                if ch == open {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '<' => return false,
                '>' => return tag[at + 1..].trim().is_empty(),
                _ => {}
            },
        }
    }
    false
}

/// Whether this line of markup carries its own closing.
fn closes_on(line: &str) -> bool {
    if line.contains("-->") || line.ends_with("/>") {
        return true;
    }
    let open = line
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .and_then(|(name, _)| name.split_whitespace().next())
        .map(|name| name.trim_end_matches('/').to_owned());
    match open {
        Some(name) if !name.is_empty() => line.contains(&format!("</{name}>")),
        _ => line.contains("</"),
    }
}

/// A footnote definition: its label, and the text of its first line.
fn footnote(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    let (label, rest) = trimmed.strip_prefix("[^")?.split_once("]:")?;
    Some((label.to_owned(), rest.trim().to_owned()))
}

/// A definition's description: the text after its colon.
fn definition(line: &str) -> Option<String> {
    Some(line.trim_start().strip_prefix(':')?.trim().to_owned())
}

fn indented(line: &str) -> bool {
    line.starts_with("    ") || line.starts_with('\t')
}

/// The text of a list item, after its marker.
fn list_marker(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 6 {
        return None;
    }
    let rest = match trimmed.chars().next()? {
        '-' | '+' | '*' => &trimmed[1..],
        ch if ch.is_ascii_digit() => {
            let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
            if digits > 9 {
                return None;
            }
            match trimmed[digits..].chars().next() {
                Some('.') | Some(')') => &trimmed[digits + 1..],
                _ => return None,
            }
        }
        _ => return None,
    };
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    Some(rest.trim_start())
}

/// The cells of one table row, read as text.
fn cells(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let trimmed = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix('|').unwrap_or(trimmed);
    trimmed
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

/// Whether a table starts here: a row with a cell in it, then a delimiter row.
fn is_table_start(lines: &[&str], at: usize) -> bool {
    let (Some(header), Some(delimiter)) = (lines.get(at), lines.get(at + 1)) else {
        return false;
    };
    if !header.contains('|') || !delimiter.contains('-') {
        return false;
    }
    let cells = cells(delimiter);
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let cell = cell.strip_prefix(':').unwrap_or(cell);
            let cell = cell.strip_suffix(':').unwrap_or(cell);
            !cell.is_empty() && cell.chars().all(|ch| ch == '-')
        })
}

/// Whether this line starts a block of its own, which ends a paragraph.
fn starts_block(line: &str) -> bool {
    let trimmed = line.trim();
    fence(line).is_some()
        || heading(line).is_some()
        || is_rule(trimmed)
        || quote(line).is_some()
        || is_html(line)
        || is_more(trimmed)
        || tag(trimmed).is_some()
        || list_marker(line).is_some()
        || footnote(line).is_some()
}

/// A shortcode tag that stands on a line of its own, with nothing but its own
/// name: what its parameters are is the renderer's business.
fn tag(line: &str) -> Option<Tag> {
    let (open, shut) = if line.starts_with("{{<") {
        ("{{<", ">}}")
    } else if line.starts_with("{{%") {
        ("{{%", "%}}")
    } else {
        return None;
    };
    let inside = line.strip_suffix(shut)?.strip_prefix(open)?;
    // `{{</* name */>}}` stands for the text of a tag rather than a call to one.
    if inside.trim_start().starts_with("/*") {
        return None;
    }
    let inside = inside.trim();
    let (closing, inside) = match inside.strip_prefix('/') {
        Some(rest) => (true, rest.trim()),
        None => (false, inside),
    };
    let (self_closed, inside) = match inside.strip_suffix('/') {
        Some(rest) => (true, rest.trim()),
        None => (false, inside),
    };
    let name: String = inside
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '/'))
        .collect();
    match name.is_empty() || name.ends_with('/') {
        true => None,
        false => Some(Tag {
            name,
            closing,
            self_closed,
        }),
    }
}

/// The text a reader reads, with the markup resolved: an escape stands for the
/// character it escapes, an entity for its character, a link and an emphasis
/// for what they wrap, and a picture for nothing at all -- it is seen, and it is
/// listed instead.
fn read_inline(text: &str, images: &mut Vec<String>, refs: &HashMap<String, String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            '\\' => match chars.get(at + 1) {
                Some(next) if next.is_ascii_punctuation() => {
                    out.push(*next);
                    at += 2;
                }
                _ => {
                    out.push('\\');
                    at += 1;
                }
            },
            '&' => match entity(&chars[at..]) {
                Some((decoded, width)) => {
                    out.push_str(&decoded);
                    at += width;
                }
                None => {
                    out.push('&');
                    at += 1;
                }
            },
            '!' if chars.get(at + 1) == Some(&'[') => match picture(&chars[at..], refs) {
                Some((destination, width)) => {
                    images.push(destination);
                    at += width;
                }
                None => {
                    out.push('!');
                    at += 1;
                }
            },
            '[' if chars.get(at + 1) == Some(&'^') => {
                // A footnote reference stands for the note below, not for a word
                // of the sentence it is in.
                match chars[at..].iter().position(|ch| *ch == ']') {
                    Some(close) => at += close + 1,
                    None => {
                        out.push('[');
                        at += 1;
                    }
                }
            }
            '[' => match link(&chars[at..], refs) {
                Some((inner, width)) => {
                    out.push_str(&read_inline(&inner, images, refs));
                    at += width;
                }
                None => {
                    out.push('[');
                    at += 1;
                }
            },
            '`' => match code_span(&chars[at..]) {
                Some((inner, width)) => {
                    out.push_str(&inner);
                    at += width;
                }
                None => {
                    out.push('`');
                    at += 1;
                }
            },
            // A shortcode inside a line draws whatever the theme says, so the
            // tag itself is not read; what it wraps is. A tag written between
            // comment marks stands for the text of a tag instead.
            '{' if chars.get(at + 1) == Some(&'{') => {
                if let Some((shown, width)) = escaped_tag(&chars[at..]) {
                    out.push_str(&shown);
                    at += width;
                } else if let Some(width) = tag_inside(&chars[at..]) {
                    at += width;
                } else {
                    out.push('{');
                    at += 1;
                }
            }
            '*' | '~' => {
                // Emphasis and strikethrough are markup around words.
                at += run_of(&chars, at, chars[at]);
            }
            '_' => {
                // An underscore inside a word is part of it: `a_b` is a name,
                // not emphasis of `b`.
                let width = run_of(&chars, at, '_');
                let before = at > 0 && is_letter(chars[at - 1]);
                let after = chars.get(at + width).is_some_and(|ch| is_letter(*ch));
                if before && after {
                    out.push('_');
                    at += 1;
                } else {
                    at += width;
                }
            }
            // A link written without its scheme is still shown with one.
            'w' if chars[at..].starts_with(&['w', 'w', 'w', '.'])
                && (at == 0 || !is_word_char(chars[at - 1])) =>
            {
                out.push_str("http://www.");
                at += 4;
            }
            '<' => match angle(&chars[at..]) {
                Some((text, width)) => {
                    out.push_str(&text);
                    at += width;
                }
                None => {
                    out.push('<');
                    at += 1;
                }
            },
            '\n' => {
                // A soft line break is a space to a reader.
                out.push(' ');
                at += 1;
            }
            ch => {
                out.push(ch);
                at += 1;
            }
        }
    }
    out
}

/// How many of the same character run from `at`.
fn run_of(chars: &[char], at: usize, ch: char) -> usize {
    chars[at..].iter().take_while(|c| **c == ch).count()
}

/// Decodes an entity at the start of `chars`, and says how wide it was.
fn entity(chars: &[char]) -> Option<(String, usize)> {
    if chars.first() != Some(&'&') {
        return None;
    }
    let rest: String = chars.iter().take(34).collect();
    let end = rest.find(';')?;
    let name = &rest[1..end];
    if name.is_empty() {
        return None;
    }
    let decoded = match name.strip_prefix('#') {
        Some(digits) => {
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse::<u32>().ok()?,
            };
            char::from_u32(code)?.to_string()
        }
        None => entities::lookup(name)?.to_owned(),
    };
    Some((decoded, end + 1))
}

/// The destination of a picture, and how wide the whole thing was.
fn picture(chars: &[char], refs: &HashMap<String, String>) -> Option<(String, usize)> {
    let (alt, width) = bracketed(chars)?;
    let (destination, tail) = destination(&chars[width..], &alt, refs)?;
    Some((destination, width + tail))
}

/// The text of a link, and how wide the whole thing was.
fn link(chars: &[char], refs: &HashMap<String, String>) -> Option<(String, usize)> {
    let (inner, width) = bracketed(chars)?;
    let (_, tail) = destination(&chars[width..], &inner, refs)?;
    Some((inner, width + tail))
}

/// The text between the brackets at the start of `chars`, and how wide the
/// whole group is.
fn bracketed(chars: &[char]) -> Option<(String, usize)> {
    let mut depth = 0usize;
    for (at, ch) in chars.iter().enumerate() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some((chars[1..at].iter().collect(), at + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// The address a link or picture points at, and how wide that part was: an
/// inline address is in parentheses, a reference names one below the body, and a
/// shortcut reference is the text itself.
///
/// `None` means the brackets name nothing, so they are the text they are written
/// as rather than a link.
fn destination(
    chars: &[char],
    text: &str,
    refs: &HashMap<String, String>,
) -> Option<(String, usize)> {
    match chars.first()? {
        '(' => {
            let mut depth = 1usize;
            for (at, ch) in chars.iter().enumerate().skip(1) {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            let inner: String = chars[1..at].iter().collect();
                            return Some((destination_text(&inner), at + 1));
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        '[' => {
            let close = chars.iter().position(|ch| *ch == ']')?;
            let named: String = chars[1..close].iter().collect();
            // `[text][]` names the text itself.
            let named = match named.trim().is_empty() {
                true => text.to_owned(),
                false => named,
            };
            refs.get(&label(&named))
                .map(|address| (address.clone(), close + 1))
        }
        _ => refs.get(&label(text)).map(|address| (address.clone(), 0)),
    }
}

/// A reference's name, as CommonMark folds it: its case does not matter, nor how
/// much space it is written with.
fn label(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The rest of a definition line naming an address, and the address it gives.
fn reference_definition(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let rest = trimmed.strip_prefix('[')?;
    let (name, rest) = rest.split_once("]:")?;
    let address = destination_text(rest);
    match address.is_empty() {
        true => None,
        false => Some((name.to_owned(), address)),
    }
}

/// The addresses a body defines for its links and pictures to name.
fn references(lines: &[&str]) -> HashMap<String, String> {
    let mut refs = HashMap::new();
    for line in lines {
        if let Some((name, address)) = reference_definition(line) {
            refs.entry(label(&name)).or_insert(address);
        }
    }
    refs
}

/// The address itself: up to the title, and out of angle brackets when it stands
/// in them.
fn destination_text(inner: &str) -> String {
    let trimmed = inner.trim();
    if let Some(rest) = trimmed.strip_prefix('<')
        && let Some((address, _)) = rest.split_once('>')
    {
        return address.to_owned();
    }
    match trimmed.find(char::is_whitespace) {
        Some(at) => trimmed[..at].to_owned(),
        None => trimmed.to_owned(),
    }
}

/// A code span's text, and how wide the whole span was.
fn code_span(chars: &[char]) -> Option<(String, usize)> {
    let open = run_of(chars, 0, '`');
    let mut at = open;
    while at < chars.len() {
        if chars[at] != '`' {
            at += 1;
            continue;
        }
        let run = run_of(chars, at, '`');
        if run == open {
            let inner: String = chars[open..at].iter().collect();
            // A span keeps one space at each end only for its own sake, so that
            // `` ` a ` `` reads as `a` and `` `a ` `` keeps its space.
            let trimmed = match (inner.starts_with(' '), inner.ends_with(' ')) {
                (true, true) if inner.trim().is_empty() => "",
                (true, true) => &inner[1..inner.len() - 1],
                _ => inner.as_str(),
            };
            return Some((trimmed.replace('\n', " "), at + run));
        }
        at += run;
    }
    None
}

/// An autolink's address, kept; an inline tag is markup, and dropped.
fn angle(chars: &[char]) -> Option<(String, usize)> {
    let close = closing_angle(chars)?;
    if close == 0 {
        return None;
    }
    let inner: String = chars[1..close].iter().collect();
    let address = match inner.split_once(':') {
        Some((scheme, _))
            if !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || matches!(ch, '+' | '.' | '-')) =>
        {
            Some(inner)
        }
        // An email address is an autolink too, and stands for itself.
        _ if inner.contains('@') && !inner.contains(char::is_whitespace) => Some(inner),
        _ => None,
    };
    match address {
        Some(address) => Some((address, close + 1)),
        None => Some((String::new(), close + 1)),
    }
}

/// Where the tag opens at `chars[0] == '<'` ends: a `>` outside quotes.
fn closing_angle(chars: &[char]) -> Option<usize> {
    let mut quote = None;
    for (at, ch) in chars.iter().enumerate().skip(1) {
        match quote {
            Some(open) => {
                if *ch == open {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(*ch),
                '>' => return Some(at),
                '<' => return None,
                _ => {}
            },
        }
    }
    None
}

/// How wide the shortcode tag at the start of `chars` is.
fn tag_inside(chars: &[char]) -> Option<usize> {
    let head: String = chars.iter().take(3).collect();
    let shut = match head.as_str() {
        "{{<" => [Some('>'), Some('}'), Some('}')],
        "{{%" => [Some('%'), Some('}'), Some('}')],
        _ => return None,
    };
    let mut at = 3;
    while at + 2 < chars.len() {
        if [Some(chars[at]), Some(chars[at + 1]), Some(chars[at + 2])] == shut {
            return Some(at + 3);
        }
        at += 1;
    }
    None
}

/// A tag written between comment marks, which stands for the text of a tag the
/// page shows rather than for a call to one: `{{</* note */>}}` reads `{{< note
/// >}}`.
fn escaped_tag(chars: &[char]) -> Option<(String, usize)> {
    let head: String = chars.iter().take(5).collect();
    let (open, shut) = match head.strip_suffix("/*")? {
        "{{<" => ("{{<", ">}}"),
        "{{%" => ("{{%", "%}}"),
        _ => return None,
    };
    let rest: String = chars[5..].iter().collect();
    let (inner, tail) = rest.split_once("*/")?;
    tail.strip_prefix(shut)?;
    Some((
        format!("{open}{inner}{shut}"),
        5 + inner.chars().count() + 2 + 3,
    ))
}

/// Whether a character is part of a word, which says where a link written
/// without its scheme may begin.
fn is_word_char(ch: char) -> bool {
    is_letter(ch) || is_digit(ch) || ch == '_'
}

/// A list item's text without the box that marks it done or to do: a box is a
/// control, not a word.
fn task_box(text: &str) -> &str {
    for boxed in ["[ ] ", "[x] ", "[X] "] {
        if let Some(rest) = text.strip_prefix(boxed) {
            return rest;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// These answers are the Go side's, from its own reading of the same bodies.
    fn read(body: &str) -> (String, i64, i64) {
        let skim = skim(body);
        (skim.excerpt, skim.words, skim.cjk)
    }

    #[test]
    fn an_excerpt_is_the_prose_a_body_opens_with() {
        let (excerpt, words, _) =
            read("# Heading\n\nFirst paragraph with five words.\n\nSecond paragraph here.\n");
        assert_eq!(
            excerpt,
            "First paragraph with five words. Second paragraph here."
        );
        assert_eq!(words, 9, "a heading is read even though it is not cited");
    }

    #[test]
    fn a_list_is_read_and_cited() {
        assert_eq!(
            read("- one two\n- three\n"),
            ("one two three".to_owned(), 3, 0)
        );
        assert_eq!(
            read("- one two\n\n- three\n"),
            ("one two three".to_owned(), 3, 0)
        );
        assert_eq!(
            read("- outer\n  - inner one\n  - inner two\n- outer two\n"),
            ("outer inner one inner two outer two".to_owned(), 7, 0)
        );
        assert_eq!(
            read("1. first item\n2. second item\n"),
            ("first item second item".to_owned(), 4, 0)
        );
    }

    #[test]
    fn a_heading_is_read_but_not_cited() {
        assert_eq!(read("## Two words\n"), (String::new(), 2, 0));
        assert_eq!(
            read("# Not in the excerpt\n\nOnly this, in it.\n"),
            ("Only this, in it.".to_owned(), 8, 0)
        );
        assert_eq!(
            read("Setext\n======\n\nBody.\n"),
            ("Body.".to_owned(), 2, 0)
        );
    }

    #[test]
    fn a_table_and_a_quotation_are_read_but_not_cited() {
        assert_eq!(
            read("| a | b |\n|---|---|\n| c d | e |\n"),
            (String::new(), 5, 0)
        );
        assert_eq!(read("> quoted words here\n"), (String::new(), 3, 0));
        assert_eq!(
            read("Text[^1].\n\n[^1]: A note.\n"),
            ("Text.".to_owned(), 3, 0)
        );
        assert_eq!(
            read("Term\n: Its description\n"),
            ("Its description".to_owned(), 3, 0)
        );
    }

    #[test]
    fn code_and_pictures_and_markup_are_not_read() {
        for body in [
            "Two words\n\n```go\nfunc main() { fmt.Println(\"hi\") }\n```\n",
            "Two words\n\n    kite build --verify\n",
            "![a cherry tree in bloom](cherry.jpg)\n\nTwo words\n",
            "<div>\nhidden words\n</div>\n\nTwo words\n",
        ] {
            let (excerpt, words, _) = read(body);
            assert_eq!(words, 2, "{body:?}");
            assert!(excerpt.starts_with("Two words"), "{excerpt:?}");
        }
    }

    #[test]
    fn a_line_that_opens_with_an_inline_tag_is_a_paragraph() {
        assert_eq!(read("<b>raw html</b>\n"), ("raw html".to_owned(), 2, 0));
        assert_eq!(read("<span>inline</span>\n"), ("inline".to_owned(), 1, 0));
        assert_eq!(
            read("Text\n<b>raw</b> more\n"),
            ("Text raw more".to_owned(), 3, 0)
        );
    }

    #[test]
    fn a_line_of_one_tag_is_markup_even_with_an_angle_in_a_value() {
        // `>` inside a quoted attribute does not end the tag.
        assert_eq!(
            read("<a title=\"a>b\">\n\nText.\n"),
            ("Text.".to_owned(), 1, 0)
        );
        // …but a tag followed by text is a paragraph again.
        assert_eq!(read("<a title=\"a>b\">x</a>\n"), ("x".to_owned(), 1, 0));
    }

    #[test]
    fn a_picture_is_listed_as_written() {
        let skim = skim("![one](a.png) and ![two](b.png \"title\")\n\nText.\n");
        assert_eq!(skim.images, ["a.png", "b.png"]);
        assert_eq!(skim.excerpt, "and Text.");
        assert_eq!(skim.words, 2);
    }

    #[test]
    fn escapes_and_entities_are_what_a_reader_sees() {
        let (excerpt, words, _) =
            read("1\\. Not a list, a\\_b \\*c\\* &amp; &#169; \\&amp; `a\\_b`\n");
        assert_eq!(excerpt, "1. Not a list, a_b *c* & \u{a9} &amp; a\\_b");
        assert_eq!(words, 8);
        assert_eq!(
            read("&mdash; &aacute; &nope;\n").0,
            "\u{2014} \u{e1} &nope;"
        );
    }

    #[test]
    fn markup_costs_nothing_to_read() {
        let (excerpt, words, _) =
            read("Opening **bold** and *em* and _under_ and ~~gone~~ and `code`.\n");
        assert_eq!(excerpt, "Opening bold and em and under and gone and code.");
        assert_eq!(words, 10);
    }

    #[test]
    fn a_link_is_read_for_its_text() {
        assert_eq!(read("[a link](https://example.test/path)\n").0, "a link");
        assert_eq!(
            read("Run `kite build` from [the root](/docs/) or https://example.com/x.\n"),
            (
                "Run kite build from the root or https://example.com/x.".to_owned(),
                8,
                0
            )
        );
        assert_eq!(
            read("<https://example.test/x>\n"),
            ("https://example.test/x".to_owned(), 1, 0)
        );
        assert_eq!(
            read("<user@example.com>\n"),
            ("user@example.com".to_owned(), 1, 0)
        );
        // A link written without its scheme is shown with one, and an address
        // written on its own is just text.
        assert_eq!(
            read("a@b.com and www.example.com\n"),
            ("a@b.com and http://www.example.com".to_owned(), 3, 0)
        );
    }

    #[test]
    fn a_reference_names_its_address_below_the_body() {
        assert_eq!(
            read("[text][ref]\n\n[ref]: /url \"title\"\n"),
            ("text".to_owned(), 1, 0)
        );
        assert_eq!(read("[text][]\n\n[text]: /url\n").0, "text");
        let skim = skim("![alt][ref]\n\n[ref]: pic.png\n");
        assert_eq!(skim.images, ["pic.png"]);
        // Brackets that name nothing are the text they are written as.
        assert_eq!(
            read("[nothing] here\n"),
            ("[nothing] here".to_owned(), 2, 0)
        );
    }

    #[test]
    fn a_task_box_is_a_control_not_a_word() {
        assert_eq!(
            read("- [ ] todo\n- [x] done\n"),
            ("todo done".to_owned(), 2, 0)
        );
    }

    #[test]
    fn a_character_counts_one_character_a_word() {
        assert_eq!(
            read("湖边的桂花开了，比去年早了差不多一周。"),
            ("湖边的桂花开了，比去年早了差不多一周。".to_owned(), 17, 17)
        );
        assert_eq!(
            read("用 kite build 一条命令就能重新发布。"),
            ("用 kite build 一条命令就能重新发布。".to_owned(), 13, 11)
        );
        assert_eq!(
            read("これはテストです。"),
            ("これはテストです。".to_owned(), 8, 8)
        );
        assert_eq!(
            read("Don't count the apostrophe, or the dash - at all."),
            (
                "Don't count the apostrophe, or the dash - at all.".to_owned(),
                9,
                0
            )
        );
    }

    #[test]
    fn a_description_is_read_as_markdown() {
        // A description is written by the same hand as a body. It is read the
        // way a body is read, and what a listing shows of it is plain text.
        assert_eq!(
            excerpt("Written to stand *alone*."),
            "Written to stand alone."
        );
        assert_eq!(excerpt("A **bold** claim."), "A bold claim.");
        assert_eq!(excerpt("Struck ~~out~~ words."), "Struck out words.");
        assert_eq!(
            excerpt("Read the [docs](https://example.com/docs) now."),
            "Read the docs now."
        );
        // A code span keeps what it holds, and loses its own marks.
        assert_eq!(
            excerpt("Call `kite build` first."),
            "Call kite build first."
        );
        // An entity is one character to a reader. What an excerpt hands back
        // is text, not HTML: the theme escapes it at the point of writing, so
        // an ampersand arrives here as an ampersand.
        assert_eq!(
            excerpt("Fish &amp; chips and a &quot;quote&quot;."),
            "Fish & chips and a \"quote\"."
        );
        // An escaped mark is a mark, not markup.
        assert_eq!(excerpt(r"A literal \* star."), "A literal * star.");
    }

    #[test]
    fn a_divider_says_where_the_summary_ends() {
        let (excerpt, words, _) = read(
            "Opening words.\n\n<!--more-->\n\nThe rest of it, which is long enough to be cut out.\n",
        );
        assert_eq!(excerpt, "Opening words.");
        assert_eq!(words, 14, "the words after the divider are still read");
        // A divider with nothing before it leaves the whole body as the summary.
        assert_eq!(read("<!--more-->\n\nOnly the rest.\n").0, "Only the rest.");
    }

    #[test]
    fn a_soft_break_is_a_space() {
        assert_eq!(
            read("A line\nwith a soft break\n\nand another &lt;one&gt;.\n").0,
            "A line with a soft break and another <one>."
        );
        assert_eq!(read("---\n\nAfter a rule.\n").0, "After a rule.");
    }

    #[test]
    fn an_excerpt_stops_at_a_word() {
        let excerpt = skim(&format!("{} tail\n", "word ".repeat(60))).excerpt;
        assert!(excerpt.ends_with('\u{2026}'), "{excerpt:?}");
        assert!(excerpt.chars().count() <= EXCERPT_LIMIT + 1);
        assert!(!excerpt.contains("wor\u{2026}"), "{excerpt:?}");
        // Text with no spaces to cut at is cut at the limit.
        let cjk = skim(&"湖".repeat(300)).excerpt;
        assert_eq!(cjk.chars().count(), EXCERPT_LIMIT + 1, "{cjk:?}");
    }

    #[test]
    fn an_empty_body_reads_as_nothing() {
        for body in ["", "\n\n  \n"] {
            assert_eq!(skim(body), Skim::default(), "{body:?}");
        }
    }

    #[test]
    fn a_definition_may_describe_more_than_one_way() {
        assert_eq!(
            read("Term1\n: def one\n: def two\n"),
            ("def one def two".to_owned(), 5, 0)
        );
    }

    #[test]
    fn a_shortcode_is_markup() {
        // A tag on a line of its own is not prose, and what it draws is not
        // read; the words between a pair are.
        let single = skim("{{< figure src=\"a.png\" >}}\n\nTwo words.\n");
        assert_eq!(single.excerpt, "Two words.");
        assert_eq!(single.words, 2);
        let pair = skim("Intro.\n\n{{< note >}}\nInside words.\n{{< /note >}}\n\nAfter.\n");
        assert_eq!(pair.excerpt, "Intro. After.");
        assert_eq!(pair.words, 4);
        // A tag in the middle of a line is not read either.
        let inline = skim("Word {{< mark \"x\" >}}kept{{< /mark >}} word.\n");
        assert_eq!(inline.excerpt, "Word kept word.");
        // A tag written between comment marks stands for its own text.
        let shown = skim("{{</* figure */>}}\n\nText after a commented-out tag.\n");
        assert_eq!(
            shown.excerpt,
            "{{< figure >}} Text after a commented-out tag."
        );
    }
}
