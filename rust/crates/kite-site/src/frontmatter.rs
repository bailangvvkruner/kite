//! Front matter: the block at the top of a content file, read and edited.
//!
//! Two things have to be true of this module and they pull in opposite
//! directions. Reading must agree with the Go side on the *values*: which block
//! counts as front matter, what a key is worth once YAML has had its say, where
//! the body starts, and what a line ending means. Writing must agree on the
//! *bytes*: an edit that changes one word costs one line in the diff, so key
//! order, comments, quoting, flow style and line endings all survive.
//!
//! The editing half is `crate::yaml::Doc`, which is the same surgical editor the
//! configuration file uses: the block between the delimiters is a mapping of
//! keys at column zero, which is exactly what that module edits. This module
//! owns the delimiters, the body, and the fact that a document which needs no
//! edit is handed back byte for byte.
//!
//! TOML front matter (`+++`) is refused rather than half-read: a file silently
//! read as body text would index as an empty item, which is worse than a
//! problem worth printing.

use serde_yaml::{Mapping, Value};

use crate::yaml::{self, Value as YamlValue};

const OPEN: &str = "---";
const CLOSE_ALT: &str = "...";
const TOML_OPEN: &str = "+++";
const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// A source file: the mapping its front matter holds, the text after it, and
/// what it would take to write the file back.
pub struct Document {
    map: Mapping,
    body: String,
    has_front_matter: bool,

    raw: Vec<u8>,
    bom: bool,
    eol: &'static str,
    front: yaml::Doc,
    new_body: Option<String>,
}

impl Document {
    /// Reads a document. A file without front matter is valid: it parses with
    /// an empty mapping and the whole file as the body.
    pub fn parse(data: &[u8]) -> Result<Document, String> {
        let (bom, rest) = match data.strip_prefix(BOM) {
            Some(rest) => (true, rest),
            None => (false, data),
        };
        let text = String::from_utf8_lossy(rest).into_owned();
        // The line ending is the file's own: Go takes it from the first newline
        // in the file, and a document written on Windows is edited on Windows.
        let eol = match rest.iter().position(|byte| *byte == b'\n') {
            Some(at) if at > 0 && rest[at - 1] == b'\r' => "\r\n",
            _ => "\n",
        };

        let lines = lines(rest);
        let first = lines.first().map(|l| trim_cr(rest, *l)).unwrap_or("");

        if first == TOML_OPEN {
            return Err(
                "frontmatter: TOML front matter is not read by this implementation".to_owned(),
            );
        }
        if first != OPEN {
            return Ok(Document {
                map: Mapping::new(),
                body: text,
                has_front_matter: false,
                raw: data.to_vec(),
                bom,
                eol,
                front: yaml::Doc::parse(b"")?,
                new_body: None,
            });
        }

        let close = lines
            .iter()
            .skip(1)
            .position(|l| matches!(trim_cr(rest, *l), OPEN | CLOSE_ALT))
            .map(|i| i + 1)
            .ok_or_else(|| format!("frontmatter: opening {OPEN:?} has no closing delimiter"))?;

        let block: Vec<u8> = match close {
            1 => Vec::new(),
            _ => rest[lines[1].start..lines[close - 1].end].to_vec(),
        };
        let yaml_text = String::from_utf8_lossy(&block).into_owned();

        let map = match yaml_text.trim() {
            "" => Mapping::new(),
            _ => match serde_yaml::from_str::<Value>(&yaml_text) {
                Ok(Value::Mapping(map)) => map,
                Ok(Value::Null) => Mapping::new(),
                Ok(other) => {
                    return Err(format!(
                        "front matter must be a mapping, got {}",
                        type_name(&other)
                    ));
                }
                Err(err) => return Err(format!("frontmatter: {err}")),
            },
        };

        let region = String::from_utf8_lossy(&rest[lines[close].end..]).into_owned();
        let terminated = region.ends_with('\n');

        Ok(Document {
            map,
            body: join_lines(&region, eol, terminated),
            has_front_matter: true,
            raw: data.to_vec(),
            bom,
            eol,
            front: yaml::Doc::parse(&block)?,
            new_body: None,
        })
    }

    /// The text after the front matter, with the line endings the document is
    /// written in and no carriage returns of its own.
    ///
    /// A file with no front matter keeps the bytes it has: there is no block to
    /// say which ending the body was written in, so there is nothing to say it
    /// should change.
    pub fn body(&self) -> &str {
        match &self.new_body {
            Some(body) => body,
            None => &self.body,
        }
    }

    /// Whether the source had a front matter block.
    pub fn has_front_matter(&self) -> bool {
        self.has_front_matter
    }

    /// The top level keys in document order.
    pub fn keys(&self) -> Vec<String> {
        self.map
            .keys()
            .filter_map(|k| match k {
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    /// The value of a top level key.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.map.get(Value::String(key.to_owned()))
    }

    /// Whether the file spells this key out, whatever its value. The writer
    /// asks before maintaining `updated_at`: a value the author never kept is
    /// not introduced on their behalf.
    pub fn declares(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// A string valued key, or "" when absent or not a string.
    pub fn string(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        }
    }

    /// The text of a value the file writes bare on one line, or nothing.
    ///
    /// The writer asks this about a field a draft sends back: the Go side reads
    /// a bare scalar as the type it spells, so a timestamp that went out as a
    /// time has to go back as one rather than as a quoted string.
    pub fn bare(&self, key: &str) -> Option<String> {
        self.front.is_plain(key).then(|| self.string(key))
    }

    /// A key whose value is a list, each item written the way Go's `fmt.Sprint`
    /// writes it, which is what `StringSlice` does.
    pub fn strings(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Sequence(items)) => items.iter().map(printed).collect(),
            _ => Vec::new(),
        }
    }

    /// Schedules a top level key to hold a value, leaving the rest of the block
    /// -- order, comments, quoting -- as the author wrote it.
    pub fn set(&mut self, key: &str, value: &YamlValue) {
        self.front.set(key, value);
    }

    /// Schedules several keys in one order, which is how the writer keeps a
    /// file's keys in the order a new file would have them: a key the file does
    /// not have is added after the ones before it in this list.
    pub fn set_all(&mut self, order: &[&str], values: &[(&str, YamlValue)]) {
        for key in order {
            if let Some((_, value)) = values.iter().find(|(name, _)| name == key) {
                self.front.set(key, value);
            }
        }
    }

    /// Schedules a key to be taken out. A key that is not there is not a change.
    pub fn delete(&mut self, key: &str) {
        self.front.delete(key);
    }

    /// Replaces the text after the front matter.
    pub fn set_body(&mut self, body: &str) {
        if self.new_body.is_none() && body == self.body {
            return;
        }
        self.new_body = Some(body.to_owned());
    }

    /// Whether writing this document would change its bytes.
    pub fn dirty(&self) -> bool {
        self.new_body.is_some() || self.front.dirty()
    }

    /// The document as it would be written.
    ///
    /// With no pending edit this is the source, byte for byte, which is what
    /// makes "open and save" a no-op in git.
    pub fn bytes(&self) -> Vec<u8> {
        if !self.dirty() {
            return self.raw.clone();
        }

        let front = self.front.bytes();
        let mut out = Vec::with_capacity(self.raw.len() + front.len());
        if self.bom {
            out.extend_from_slice(BOM);
        }
        if !front.is_empty() || self.has_front_matter {
            push_line(&mut out, OPEN, self.eol);
            out.extend_from_slice(&front);
            push_line(&mut out, OPEN, self.eol);
        }
        out.extend_from_slice(self.body().as_bytes());
        out
    }
}

fn push_line(out: &mut Vec<u8>, text: &str, eol: &str) {
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(eol.as_bytes());
}

/// The body of a document with front matter, as Go's `joinLines` writes one:
/// the block's ending is the whole document's, and every line loses a carriage
/// return it carried from a file written elsewhere.
fn join_lines(region: &str, eol: &str, terminated: bool) -> String {
    let text = match terminated {
        true => &region[..region.len() - 1],
        false => region,
    };
    let parts: Vec<&str> = text.split('\n').collect();
    let mut out = String::with_capacity(region.len());
    for (index, part) in parts.iter().enumerate() {
        out.push_str(part.strip_suffix('\r').unwrap_or(part));
        if index + 1 < parts.len() || terminated {
            out.push_str(eol);
        }
    }
    out
}

/// A byte range of one line, including its newline when it had one.
#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,
    text_end: usize,
}

fn lines(data: &[u8]) -> Vec<Line> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, byte) in data.iter().enumerate() {
        if *byte == b'\n' {
            out.push(Line {
                start,
                end: i + 1,
                text_end: i,
            });
            start = i + 1;
        }
    }
    if start < data.len() {
        out.push(Line {
            start,
            end: data.len(),
            text_end: data.len(),
        });
    }
    out
}

fn trim_cr(data: &[u8], line: Line) -> &str {
    let mut end = line.text_end;
    if end > line.start && data[end - 1] == b'\r' {
        end -= 1;
    }
    std::str::from_utf8(&data[line.start..end]).unwrap_or("")
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Sequence(_) => "a list",
        Value::Mapping(_) => "a mapping",
        Value::Tagged(_) => "a tag",
    }
}

/// `fmt.Sprint`'s rendering, for the shapes a list of terms holds.
fn printed(value: &Value) -> String {
    match value {
        Value::Null => "<nil>".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(doc: &Document) -> String {
        String::from_utf8(doc.bytes()).unwrap()
    }

    #[test]
    fn front_matter_is_a_mapping_and_the_body_follows_the_delimiter() {
        let doc = Document::parse(b"---\ntitle: A\n---\n\nBody\n").unwrap();
        assert_eq!(doc.string("title"), "A");
        assert_eq!(doc.body(), "\nBody\n");
        assert!(doc.has_front_matter());
    }

    #[test]
    fn a_file_without_front_matter_is_all_body() {
        let doc = Document::parse(b"Just text\n").unwrap();
        assert_eq!(doc.keys(), Vec::<String>::new());
        assert_eq!(doc.body(), "Just text\n");
        assert!(!doc.has_front_matter());
    }

    #[test]
    fn the_dots_close_a_block_too() {
        let doc = Document::parse(b"---\ntitle: A\n...\nbody").unwrap();
        assert_eq!(doc.string("title"), "A");
        assert_eq!(doc.body(), "body");
    }

    #[test]
    fn crlf_lines_do_not_keep_their_carriage_returns_in_the_body() {
        let doc = Document::parse(b"---\r\ntitle: A\r\n---\r\nbody\r\n").unwrap();
        assert_eq!(doc.string("title"), "A");
        assert_eq!(doc.body(), "body\r\n");
    }

    #[test]
    fn a_file_with_no_front_matter_keeps_the_line_endings_it_spells() {
        let doc = Document::parse(b"one\r\ntwo\r\n").unwrap();
        assert_eq!(doc.body(), "one\r\ntwo\r\n");
    }

    #[test]
    fn an_unclosed_block_is_an_error_rather_than_a_body() {
        let err = Document::parse(b"---\ntitle: A\n").err().unwrap();
        assert!(err.contains("no closing delimiter"), "{err}");
    }

    #[test]
    fn toml_is_refused_rather_than_read_as_body() {
        assert!(Document::parse(b"+++\ntitle = \"A\"\n+++\n").is_err());
    }

    #[test]
    fn a_list_is_read_as_written() {
        let doc = Document::parse(b"---\ntags: [a, \"b c\"]\ntag: single\n---\n").unwrap();
        assert_eq!(doc.strings("tags"), vec!["a".to_owned(), "b c".to_owned()]);
        assert!(doc.strings("tag").is_empty(), "a scalar is not a list");
        assert_eq!(doc.string("tag"), "single");
    }

    #[test]
    fn a_bom_does_not_hide_the_delimiter() {
        let doc = Document::parse(b"\xEF\xBB\xBF---\ntitle: A\n---\n").unwrap();
        assert_eq!(doc.string("title"), "A");
    }

    #[test]
    fn a_document_nothing_edited_is_the_source_byte_for_byte() {
        let source =
            b"---\n# a note\ntitle:   'A'   # why not\ntags:\n  - one\n  - two\n---\n\nBody\n";
        let doc = Document::parse(source).unwrap();
        assert!(!doc.dirty());
        assert_eq!(doc.bytes(), source.to_vec());
    }

    #[test]
    fn setting_the_value_a_key_already_has_changes_nothing() {
        let source = b"---\ntitle: A\n---\n\nBody\n";
        let mut doc = Document::parse(source).unwrap();
        doc.set("title", &YamlValue::Text("A".to_owned()));
        doc.set_body("\nBody\n");
        assert!(!doc.dirty());
        assert_eq!(doc.bytes(), source.to_vec());
    }

    #[test]
    fn one_edit_costs_one_line_and_keeps_the_comment_beside_it() {
        let source = "---\nid: 01J\n# who wrote it\ntitle: Old   # keep me\ntags:\n  - one\ncreated_at: 2026-01-02T03:04:05Z\n---\n\nBody\n";
        let mut doc = Document::parse(source.as_bytes()).unwrap();
        doc.set("title", &YamlValue::Text("New".to_owned()));
        assert_eq!(
            text(&doc),
            "---\nid: 01J\n# who wrote it\ntitle: New # keep me\ntags:\n  - one\ncreated_at: 2026-01-02T03:04:05Z\n---\n\nBody\n"
        );
    }

    #[test]
    fn a_key_the_file_lacks_is_added_at_the_end_in_the_order_asked_for() {
        let source = b"---\ntitle: A\n---\n\nBody\n";
        let mut doc = Document::parse(source).unwrap();
        doc.set_all(
            &["id", "title", "slug", "status"],
            &[
                ("id", YamlValue::Text("01J".to_owned())),
                ("title", YamlValue::Text("A".to_owned())),
                ("slug", YamlValue::Text("a".to_owned())),
                ("status", YamlValue::Text("draft".to_owned())),
            ],
        );
        assert_eq!(
            text(&doc),
            "---\ntitle: A\nid: 01J\nslug: a\nstatus: draft\n---\n\nBody\n"
        );
    }

    #[test]
    fn a_deleted_key_takes_its_block_with_it() {
        let source = b"---\ntitle: A\npublished_at: 2026-01-02T00:00:00Z\n---\n\nBody\n";
        let mut doc = Document::parse(source).unwrap();
        doc.delete("published_at");
        assert_eq!(text(&doc), "---\ntitle: A\n---\n\nBody\n");
    }

    #[test]
    fn a_file_with_no_front_matter_gains_one_when_a_key_is_set() {
        let mut doc = Document::parse(b"Body\n").unwrap();
        doc.set("title", &YamlValue::Text("A".to_owned()));
        assert_eq!(text(&doc), "---\ntitle: A\n---\nBody\n");
    }

    #[test]
    fn a_new_body_replaces_what_followed_the_block() {
        let source = b"---\ntitle: A\n---\n\nOld\n";
        let mut doc = Document::parse(source).unwrap();
        doc.set_body("\nNew\n");
        assert_eq!(text(&doc), "---\ntitle: A\n---\n\nNew\n");
    }

    #[test]
    fn editing_a_crlf_file_keeps_its_line_endings() {
        let source = "---\r\ntitle: Old\r\n---\r\n\r\nBody\r\n";
        let mut doc = Document::parse(source.as_bytes()).unwrap();
        doc.set("title", &YamlValue::Text("New".to_owned()));
        doc.set_body("\nBody\n");
        assert_eq!(text(&doc), "---\r\ntitle: New\r\n---\r\n\nBody\n");
    }

    #[test]
    fn declares_answers_for_the_file_not_for_the_edit() {
        let doc = Document::parse(b"---\ntitle: A\npublished_at: null\n---\n").unwrap();
        assert!(doc.declares("published_at"));
        assert!(!doc.declares("updated_at"));
    }
}
