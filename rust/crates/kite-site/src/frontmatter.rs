//! Front matter, read the way the editor reads it.
//!
//! This side only reads. The Go side also edits surgically, preserving key
//! order and comments, which is what keeps a one word change a one line diff;
//! nothing here needs that, because nothing here writes a file.
//!
//! What it must agree on is the *values*: which block counts as front matter,
//! what a key's value is once YAML has had its say, and where the body starts.
//! TOML front matter (`+++`) is refused rather than half-read: a file that is
//! silently read as body text would index as an empty item, which is worse than
//! a problem worth printing.

use serde_yaml::{Mapping, Value};

const OPEN: &str = "---";
const CLOSE_ALT: &str = "...";
const TOML_OPEN: &str = "+++";
const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// A parsed source file: a mapping plus the text after it.
pub struct Document {
    map: Mapping,
    body: String,
    has_front_matter: bool,
}

impl Document {
    /// Reads a document. A file without front matter is valid: it parses with
    /// an empty mapping and the whole file as the body.
    pub fn parse(data: &[u8]) -> Result<Document, String> {
        let rest = data.strip_prefix(BOM).unwrap_or(data);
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
                body: String::from_utf8_lossy(rest).into_owned(),
                has_front_matter: false,
            });
        }

        let close = lines
            .iter()
            .skip(1)
            .position(|l| matches!(trim_cr(rest, *l), OPEN | CLOSE_ALT))
            .map(|i| i + 1)
            .ok_or_else(|| format!("frontmatter: opening {OPEN:?} has no closing delimiter"))?;

        let yaml: String = lines[1..close]
            .iter()
            .map(|l| trim_cr(rest, *l))
            .collect::<Vec<_>>()
            .join("\n");

        let map = match yaml.trim() {
            "" => Mapping::new(),
            _ => match serde_yaml::from_str::<Value>(&yaml) {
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

        Ok(Document {
            map,
            body: String::from_utf8_lossy(&rest[lines[close].end..]).into_owned(),
            has_front_matter: true,
        })
    }

    /// The text after the front matter, byte for byte.
    pub fn body(&self) -> &str {
        &self.body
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

    /// A string valued key, or "" when absent or not a string.
    pub fn string(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        }
    }

    /// A key whose value is a list, each item written the way Go's `fmt.Sprint`
    /// writes it, which is what `StringSlice` does.
    pub fn strings(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Sequence(items)) => items.iter().map(printed).collect(),
            _ => Vec::new(),
        }
    }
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
    fn crlf_lines_do_not_keep_their_carriage_returns() {
        let doc = Document::parse(b"---\r\ntitle: A\r\n---\r\nbody\r\n").unwrap();
        assert_eq!(doc.string("title"), "A");
        assert_eq!(doc.body(), "body\r\n");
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
}
