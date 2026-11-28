//! Editing a YAML document without rewriting it.
//!
//! A configuration file is a person's file as much as a program's: it holds the
//! comments that explain why a value is what it is, the order the author put the
//! keys in, and the odd indentation they typed. Re-encoding a decoded map would
//! lose all three, so a save that changes one setting would arrive as a diff of
//! the whole file, and reviewing it would be exactly as much work as the change
//! was worth.
//!
//! So an edit is expressed as an operation on lines: the value of one key, or of
//! one key inside a section, replaced, added or taken away, with every other
//! line left as it was. Only the lines that carry a changed key are re-rendered,
//! which is the property that makes a one-word change a one-line diff.
//!
//! Two things follow from editing lines rather than values, and both are
//! deliberate:
//!
//! * A nested edit lifts the section out, edits it as a document of its own, and
//!   puts it back with the indentation it had. That is how `theme.settings.x`
//!   can be changed without rebuilding `theme`.
//! * A value is rendered into the style the file already used. A title that was
//!   quoted stays quoted, and a list written on one line stays on one line: the
//!   save changes the value, not the author's mind.
//!
//! Equality is by decoded value, so saving a form nobody touched writes nothing
//! at all, and git sees no change.

/// Text without a leading byte order mark.
///
/// A file written by an editor on Windows often starts with one, and it is a
/// signature on the file rather than a character in it: Go's YAML reader drops
/// it, while `serde_yaml` reads it as the end of a document. A document with two
/// top level keys then arrives as two documents and is refused, so a project
/// that builds under one implementation would not build under the other.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// A value written into the configuration file.
///
/// This is the shapes a configuration holds, not every value YAML can spell:
/// a site's settings are text, a flag, a count, a list of words, a theme's own
/// scalar, or a menu. Anything else is a value this editor refuses to guess at.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// YAML's null, as a menu param may hold.
    Null,
    Text(String),
    Flag(bool),
    /// A number as JSON carries one: every number is a `float64` until it is
    /// written, and it is written the way Go writes one (`1`, not `1.0`).
    Count(f64),
    /// An instant, which is a value type of its own in YAML: it is written bare,
    /// because quoting it would turn a time into a piece of text that no reader
    /// would take for one.
    Stamp(String),
    List(Vec<Value>),
    /// A mapping, written with its keys in order. A decoded map is sorted, as
    /// Go sorts one; a struct-like shape (a menu link) keeps its field order.
    Map(Vec<(String, Value)>),
}

impl Value {
    /// A value that is the same as another when both mean the same thing, so
    /// that rewriting a key with the value it already had changes nothing.
    fn same(&self, other: &Value) -> bool {
        self.canonical() == other.canonical()
    }

    /// One spelling per meaning: type-tagged, keys sorted, numbers as Go writes
    /// them. Two values are the same when their canonical forms are equal.
    fn canonical(&self) -> String {
        match self {
            Value::Null => "~".to_owned(),
            Value::Flag(true) => "true".to_owned(),
            Value::Flag(false) => "false".to_owned(),
            Value::Text(text) => format!("{text:?}"),
            // The same text is the same value whether it arrived as text or as
            // the timestamp it spells: a file that already says this instant is
            // not rewritten.
            Value::Stamp(text) => format!("{text:?}"),
            Value::Count(number) => format!("={}", crate::config::go_float_text(*number)),
            Value::List(items) => {
                let body: Vec<String> = items.iter().map(Value::canonical).collect();
                format!("[{}]", body.join(","))
            }
            Value::Map(entries) => {
                let mut pairs: Vec<(&String, String)> = entries
                    .iter()
                    .map(|(key, value)| (key, value.canonical()))
                    .collect();
                pairs.sort();
                let body: Vec<String> = pairs
                    .iter()
                    .map(|(key, value)| format!("{key:?}:{value}"))
                    .collect();
                format!("{{{}}}", body.join(","))
            }
        }
    }

    /// This value as one written by the JSON decoder, which is where a save's
    /// values come from.
    pub fn from_json(json: &serde_json::Value) -> Value {
        match json {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(flag) => Value::Flag(*flag),
            serde_json::Value::Number(number) => Value::Count(number.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(text) => Value::Text(text.clone()),
            serde_json::Value::Array(items) => {
                Value::List(items.iter().map(Value::from_json).collect())
            }
            // A decoded object is a map, and a map is written with its keys in
            // order rather than in the order the request happened to name them.
            serde_json::Value::Object(entries) => Value::Map(sorted(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::from_json(value)))
                    .collect(),
            )),
        }
    }

    /// This value as one a typed configuration value describes.
    ///
    /// A menu link's params are held as whatever JSON carried them and written
    /// back as they came, so that a link with a param the studio has never heard
    /// of keeps it.
    pub fn from_any(value: &crate::config::Any) -> Value {
        use crate::config::Any;
        match value {
            Any::Null => Value::Null,
            Any::Bool(flag) => Value::Flag(*flag),
            Any::Int(number) => Value::Count(*number as f64),
            Any::Float(number) => Value::Count(*number),
            Any::Str(text) => Value::Text(text.clone()),
            Any::Seq(items) => Value::List(items.iter().map(Value::from_any).collect()),
            Any::Map(entries) => Value::Map(sorted(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::from_any(value)))
                    .collect(),
            )),
        }
    }

    /// This value as one read from a document.
    pub fn from_yaml(yaml: &serde_yaml::Value) -> Value {
        match yaml {
            serde_yaml::Value::Null => Value::Null,
            serde_yaml::Value::Bool(flag) => Value::Flag(*flag),
            serde_yaml::Value::Number(number) => Value::Count(number.as_f64().unwrap_or(0.0)),
            serde_yaml::Value::String(text) => Value::Text(text.clone()),
            serde_yaml::Value::Sequence(items) => {
                Value::List(items.iter().map(Value::from_yaml).collect())
            }
            serde_yaml::Value::Mapping(entries) => Value::Map(sorted(
                entries
                    .iter()
                    .map(|(key, value)| (key_text(key), Value::from_yaml(value)))
                    .collect(),
            )),
            // A tag is not a value a settings form writes; it reads as the value
            // under it so that a save over it compares by meaning.
            serde_yaml::Value::Tagged(tagged) => Value::from_yaml(&tagged.value),
        }
    }
}

/// Entries in the order a decoded map is written: by key.
fn sorted(mut entries: Vec<(String, Value)>) -> Vec<(String, Value)> {
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    entries
}

/// A key as text. A document's keys are text; anything else is not a key this
/// editor knows how to write, and reads as its own spelling.
fn key_text(key: &serde_yaml::Value) -> String {
    match key {
        serde_yaml::Value::String(text) => text.clone(),
        other => format!("{other:?}"),
    }
}

/// How a value already in the file is written, which a replacement keeps.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// A list written on one line stays on one line.
    flow: bool,
    quote: Quote,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Quote {
    /// Nothing in particular: the value decides, the way a document with no such
    /// key would.
    Free,
    /// The file wrote this value bare, so a replacement is bare too unless it
    /// would read as something else.
    Plain,
    Single,
    Double,
}

impl Look {
    const FREE: Look = Look {
        flow: false,
        quote: Quote::Free,
    };
}

/// What a line range of the file holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Scalar,
    List,
    Map,
    /// A key with nothing under it, which is YAML's way of writing null.
    Nothing,
}

/// The style the value of a key is written in, read from the file.
#[derive(Debug, Clone, Copy)]
struct Style {
    shape: Shape,
    look: Look,
}

impl Style {
    const NONE: Style = Style {
        shape: Shape::Nothing,
        look: Look::FREE,
    };

    /// The look a replacement takes over: the old value's own, when it was the
    /// same shape. A list that was a scalar is written as the file writes a
    /// list, not as the author wrote the word it used to be.
    fn adopted(&self, shape: Shape) -> Look {
        match self.shape == shape {
            true => self.look,
            false => Look {
                flow: false,
                quote: self.look.quote,
            },
        }
    }
}

/// One top level key of the document, and the lines it owns.
#[derive(Debug, Clone)]
struct Slot {
    key: String,
    /// The line the key is written on.
    start: usize,
    /// The last line the key owns, which is where its block ends. Trailing blank
    /// lines and comments at column zero are not its own: they belong to the key
    /// that follows, and rewriting this one must not disturb it.
    end: usize,
    style: Style,
    /// The text of a comment on the key's own line, kept so that changing a
    /// value does not cost the author the note they left beside it.
    comment: String,
    value: Option<Value>,
}

/// A change waiting to be written.
#[derive(Debug, Clone)]
enum Edit {
    /// A value replacing the one a key holds, or taking the place of a key with
    /// nothing under it.
    Replace {
        value: Value,
        look: Look,
        comment: String,
    },
    /// A key the document does not have, added at the end.
    Insert { value: Value },
    /// A key taken out, with its block.
    Delete,
    /// Lines written in place of a section's own: a value inside the section was
    /// edited, and the section is put back as the editor left it.
    Lines { lines: Vec<String>, indent: String },
}

/// A change waiting to be written, named by the key it belongs to.
#[derive(Debug, Clone)]
struct Pending {
    key: String,
    edit: Edit,
}

/// A YAML document that can be edited.
pub struct Doc {
    raw: Vec<u8>,
    bom: bool,
    eol: &'static str,
    lines: Vec<String>,
    slots: Vec<Slot>,
    edits: Vec<Pending>,
}

impl Doc {
    /// Reads a document, which is a mapping of keys, with no delimiters around
    /// it. That is `kite.yaml` and a content file's front matter, which are the
    /// two things the Go side edits with this same algorithm.
    pub fn parse(data: &[u8]) -> Result<Doc, String> {
        let (bom, rest) = match data.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
            Some(rest) => (true, rest),
            None => (false, data),
        };
        let text =
            std::str::from_utf8(rest).map_err(|err| format!("frontmatter: not text: {err}"))?;
        // The line ending is the file's, not this program's: a file written on
        // Windows is edited on Windows.
        let eol = match text.contains("\r\n") {
            true => "\r\n",
            false => "\n",
        };
        let lines: Vec<String> = split_lines(text);

        // The whole block is parsed once, to know it is a mapping at all and to
        // know what each key currently means. A file that does not parse is
        // refused here rather than by the project failing to open afterwards.
        let mapping = parse_mapping(&lines.join("\n"))?;

        let mut slots = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let Some((key, rest)) = split_key(line) else {
                continue;
            };
            if slots.iter().any(|slot: &Slot| slot.key == key) {
                continue;
            }
            let value = mapping
                .iter()
                .find(|(name, _)| key_text(name) == key)
                .map(|(_, value)| Value::from_yaml(value));
            slots.push(Slot {
                key,
                start: index,
                end: index,
                style: Style {
                    shape: value.as_ref().map_or(Shape::Nothing, shape_of_value),
                    look: Look {
                        flow: rest.trim_start().starts_with('['),
                        quote: quote_of(rest.trim()),
                    },
                },
                comment: comment_of(rest),
                value,
            });
        }
        for index in 0..slots.len() {
            let limit = match slots.get(index + 1) {
                Some(next) => next.start.saturating_sub(1),
                None => lines.len().saturating_sub(1),
            };
            let mut end = slots[index].start;
            for at in (slots[index].start..=limit.min(lines.len().saturating_sub(1))).rev() {
                if !is_detached_comment(&lines[at]) {
                    end = at;
                    break;
                }
            }
            slots[index].end = end;
        }

        Ok(Doc {
            raw: data.to_vec(),
            bom,
            eol,
            lines,
            slots,
            edits: Vec::new(),
        })
    }

    /// Whether writing this document would change its bytes.
    pub fn dirty(&self) -> bool {
        !self.edits.is_empty()
    }

    /// The document as it would be written.
    pub fn bytes(&self) -> Vec<u8> {
        if !self.dirty() {
            return self.raw.clone();
        }
        let lines = self.apply();
        let mut out = Vec::with_capacity(self.raw.len());
        if self.bom {
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        for line in &lines {
            out.extend_from_slice(line.as_bytes());
            out.extend_from_slice(self.eol.as_bytes());
        }
        out
    }

    /// Schedules a top level key to hold a value.
    pub fn set(&mut self, key: &str, value: &Value) {
        match self.effective(key) {
            Some(old) if old.same(value) => {}
            Some(_) => {
                let style = self.style_of(key);
                self.edits.push(Pending {
                    key: key.to_owned(),
                    edit: Edit::Replace {
                        look: style.adopted(shape_of_value(value)),
                        comment: self.comment_of(key),
                        value: value.clone(),
                    },
                });
            }
            None => self.edits.push(Pending {
                key: key.to_owned(),
                edit: Edit::Insert {
                    value: value.clone(),
                },
            }),
        }
    }

    /// Schedules a top level key to be taken out. A key that is not there is not
    /// a change.
    pub fn delete(&mut self, key: &str) {
        if self.effective(key).is_none() {
            return;
        }
        self.edits.push(Pending {
            key: key.to_owned(),
            edit: Edit::Delete,
        });
    }

    /// Schedules a change inside a section, as `theme.settings.x` is a change
    /// inside `theme`.
    ///
    /// The section is lifted out and edited as a document of its own rather than
    /// rebuilt from a decoded map: rebuilding would reorder its keys and drop the
    /// comments inside it, which is the whole thing this module prevents.
    pub fn set_nested(&mut self, path: &[&str], key: &str, value: &Value) {
        self.edit_nested(path, key, Some(value));
    }

    /// Schedules a key inside a section to be taken out, as a theme setting goes
    /// back to the theme's default. A section the removal leaves empty goes too.
    pub fn delete_nested(&mut self, path: &[&str], key: &str) {
        self.edit_nested(path, key, None);
    }

    fn edit_nested(&mut self, path: &[&str], key: &str, value: Option<&Value>) {
        let Some((first, rest)) = path.split_first() else {
            return match value {
                Some(value) => self.set(key, value),
                None => self.delete(key),
            };
        };

        // An earlier edit in the same save wins over what is on disk: two
        // settings under one section arrive as two calls, and the second has to
        // build on the first. Reading the original block both times would
        // produce two whole-section replacements, of which only the last
        // survives.
        let lifted = self.pending_block(first).or_else(|| self.block(first));
        let Some((body, indent)) = lifted else {
            // No block to preserve: the section is missing, or written on one
            // line as a flow mapping, and is written whole with the edit in it.
            let mut section = match self.effective(first) {
                Some(Value::Map(entries)) => entries,
                _ => Vec::new(),
            };
            if !edit_map(&mut section, rest, key, value) {
                return;
            }
            self.set(first, &Value::Map(section));
            return;
        };

        let Ok(mut sub) = Doc::parse(format!("{}\n", body.join("\n")).as_bytes()) else {
            // A section this editor cannot read is left alone rather than
            // half-rewritten: the value stays as it was and the caller's write
            // is the whole document's.
            return;
        };
        sub.edit_nested(rest, key, value);
        if !sub.dirty() {
            return;
        }
        let written = sub.bytes();
        if value.is_none() && written.is_empty() {
            self.delete(first);
            return;
        }
        let written = String::from_utf8_lossy(&written);
        let mut lines = vec![self.lines[self.slot_of(first).map(|s| s.start).unwrap_or(0)].clone()];
        for line in written.trim_end_matches('\n').split('\n') {
            lines.push(match line.is_empty() {
                true => String::new(),
                false => format!("{indent}{line}"),
            });
        }
        self.edits.push(Pending {
            key: (*first).to_owned(),
            edit: Edit::Lines { lines, indent },
        });
    }

    /// A section as an edit already made in this save left it, with the indent
    /// that edit added taken back off.
    fn pending_block(&self, key: &str) -> Option<(Vec<String>, String)> {
        for pending in self.edits.iter().rev() {
            if pending.key != key {
                continue;
            }
            let Edit::Lines { lines, indent } = &pending.edit else {
                continue;
            };
            if lines.len() < 2 {
                continue;
            }
            let body = lines[1..]
                .iter()
                .map(|line| {
                    line.strip_prefix(indent.as_str())
                        .unwrap_or(line)
                        .to_owned()
                })
                .collect();
            return Some((body, indent.clone()));
        }
        None
    }

    /// The indented lines under a key, with their common indent removed, plus
    /// that indent.
    fn block(&self, key: &str) -> Option<(Vec<String>, String)> {
        let slot = self.slot_of(key)?;
        if slot.end <= slot.start {
            return None;
        }
        let body = &self.lines[slot.start + 1..=slot.end];
        let mut indent: Option<&str> = None;
        for line in body {
            if line.trim().is_empty() {
                continue;
            }
            let lead = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
            if indent.is_none_or(|had| lead.len() < had.len()) {
                indent = Some(lead);
            }
        }
        let indent = indent?;
        let out = body
            .iter()
            .map(|line| line.strip_prefix(indent).unwrap_or(line).to_owned())
            .collect();
        Some((out, indent.to_owned()))
    }

    fn slot_of(&self, key: &str) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.key == key)
    }

    /// Whether a key's value is one bare scalar on its own line.
    ///
    /// A quoted value is a string whatever it spells, and a value that runs over
    /// more than one line is not one a form could send back unchanged.
    pub fn is_plain(&self, key: &str) -> bool {
        self.slot_of(key).is_some_and(|slot| {
            slot.style.shape == Shape::Scalar
                && slot.style.look.quote == Quote::Plain
                && slot.start == slot.end
        })
    }

    fn style_of(&self, key: &str) -> Style {
        self.slot_of(key)
            .map(|slot| slot.style)
            .unwrap_or(Style::NONE)
    }

    fn comment_of(&self, key: &str) -> String {
        self.slot_of(key)
            .map(|slot| slot.comment.clone())
            .unwrap_or_default()
    }

    /// The value a key would have after the edits recorded so far, or nothing
    /// when it would not exist. Only a replaced or added value is resolved: a
    /// section edited through [Doc::edit_nested] is read back from its lines by
    /// the next edit that needs it.
    fn effective(&self, key: &str) -> Option<Value> {
        let mut current = self.slot_of(key).and_then(|slot| slot.value.clone());
        for pending in &self.edits {
            if pending.key != key {
                continue;
            }
            match &pending.edit {
                Edit::Delete => current = None,
                Edit::Replace { value, .. } | Edit::Insert { value } => {
                    current = Some(value.clone())
                }
                Edit::Lines { .. } => {}
            }
        }
        current
    }

    /// The lines of the document as the pending edits leave them.
    fn apply(&self) -> Vec<String> {
        let mut lines = self.lines.clone();

        // One edit per key: a save that sets the same key twice means the last
        // value it asked for.
        let mut final_edits: Vec<&Pending> = Vec::new();
        for pending in &self.edits {
            match final_edits.iter_mut().find(|had| had.key == pending.key) {
                Some(had) => *had = pending,
                None => final_edits.push(pending),
            }
        }

        let mut in_place: Vec<(usize, usize, Vec<String>)> = Vec::new();
        let mut appended: Vec<String> = Vec::new();
        for pending in final_edits {
            let span = self
                .slot_of(&pending.key)
                .map(|slot| (slot.start, slot.end));
            match (&pending.edit, span) {
                (Edit::Delete, Some((start, end))) => {
                    in_place.push((start, end, Vec::new()));
                }
                (Edit::Lines { lines: text, .. }, Some((start, end))) => {
                    in_place.push((start, end, text.clone()));
                }
                (
                    Edit::Replace {
                        value,
                        look,
                        comment,
                    },
                    Some((start, end)),
                ) => {
                    in_place.push((start, end, emit_pair(&pending.key, value, *look, comment)));
                }
                (_, Some(_)) => {}
                (Edit::Insert { value }, None) => {
                    appended.extend(emit_pair(&pending.key, value, Look::FREE, ""));
                }
                (Edit::Replace { value, .. }, None) => {
                    appended.extend(emit_pair(&pending.key, value, Look::FREE, ""));
                }
                (Edit::Delete | Edit::Lines { .. }, None) => {}
            }
        }

        // From the bottom up, so that the spans above stay where they were.
        in_place.sort_by_key(|edit| std::cmp::Reverse(edit.0));
        for (start, end, text) in in_place {
            if start > end || end >= lines.len() {
                continue;
            }
            lines.splice(start..=end, text);
        }
        lines.extend(appended);
        lines
    }
}

/// Applies an edit to a section already decoded, reporting whether it changed
/// anything.
fn edit_map(
    section: &mut Vec<(String, Value)>,
    path: &[&str],
    key: &str,
    value: Option<&Value>,
) -> bool {
    let Some((first, rest)) = path.split_first() else {
        let at = section.iter().position(|(name, _)| name == key);
        match (value, at) {
            (None, Some(at)) => {
                section.remove(at);
                return true;
            }
            (None, None) => return false,
            (Some(value), Some(at)) => {
                if section[at].1.same(value) {
                    return false;
                }
                section[at].1 = value.clone();
                return true;
            }
            (Some(value), None) => {
                section.push((key.to_owned(), value.clone()));
                return true;
            }
        }
    };
    let at = match section.iter().position(|(name, _)| name == first) {
        Some(at) => at,
        None => {
            if value.is_none() {
                return false;
            }
            section.push(((*first).to_owned(), Value::Map(Vec::new())));
            section.len() - 1
        }
    };
    if !matches!(section[at].1, Value::Map(_)) {
        if value.is_none() {
            return false;
        }
        section[at].1 = Value::Map(Vec::new());
    }
    let Value::Map(ref mut entries) = section[at].1 else {
        return false;
    };
    edit_map(entries, rest, key, value)
}

/// The value a section holds, as a mapping, for an edit that has to rebuild it.
fn shape_of_value(value: &Value) -> Shape {
    match value {
        Value::List(_) => Shape::List,
        Value::Map(_) => Shape::Map,
        Value::Null => Shape::Nothing,
        _ => Shape::Scalar,
    }
}

/// Whether a line is blank or a comment at column zero. An indented comment
/// inside a block is content, not a comment.
fn is_detached_comment(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty() || (trimmed.starts_with('#') && !line.starts_with([' ', '\t']))
}

/// A file's lines, without their line endings.
fn split_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect();
    // A file that ends with a line ending ends with an empty last line, which is
    // not a line: it is the ending of the one before it.
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

/// A document's keys and their values, or why the text is not a mapping.
fn parse_mapping(text: &str) -> Result<serde_yaml::Mapping, String> {
    if text.trim().is_empty() {
        return Ok(serde_yaml::Mapping::new());
    }
    match serde_yaml::from_str::<serde_yaml::Value>(text) {
        Ok(serde_yaml::Value::Mapping(mapping)) => Ok(mapping),
        Ok(serde_yaml::Value::Null) => Ok(serde_yaml::Mapping::new()),
        Ok(_) => Err("frontmatter: the document is not a mapping of keys".to_owned()),
        Err(err) => Err(format!("frontmatter: {err}")),
    }
}

/// A key written at column zero and the rest of its line.
fn split_key(line: &str) -> Option<(String, &str)> {
    let first = line.chars().next()?;
    if first.is_whitespace() || first == '#' || first == '-' || first == '[' || first == '{' {
        return None;
    }
    let at = line.find(':')?;
    let (key, rest) = line.split_at(at);
    if key.is_empty() || key.contains('#') {
        return None;
    }
    let after = rest.strip_prefix(':')?;
    match after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
        true => Some((key.trim().to_owned(), after)),
        false => None,
    }
}

/// The quotes a written value already sits in.
fn quote_of(text: &str) -> Quote {
    match text.chars().next() {
        Some('\'') => Quote::Single,
        Some('"') => Quote::Double,
        _ => Quote::Plain,
    }
}

/// A comment on a key's own line, as written.
fn comment_of(rest: &str) -> String {
    let mut chars = rest.char_indices().peekable();
    let mut quoted: Option<char> = None;
    while let Some((at, ch)) = chars.next() {
        match quoted {
            Some(quote) => {
                if ch == quote {
                    // A doubled quote inside a single quoted scalar is the quote
                    // itself, not the end of it.
                    if quote == '\'' && matches!(chars.peek(), Some((_, '\''))) {
                        chars.next();
                        continue;
                    }
                    quoted = None;
                }
            }
            None => match ch {
                '\'' | '"' => quoted = Some(ch),
                '#' if at == 0 || rest[..at].ends_with([' ', '\t']) => {
                    return rest[at..].to_owned();
                }
                _ => {}
            },
        }
    }
    String::new()
}

/// One `key: value` entry, at column zero, as the lines it is written on.
fn emit_pair(key: &str, value: &Value, look: Look, comment: &str) -> Vec<String> {
    let mut out = Vec::new();
    emit_entry(&mut out, key, value, look, comment, 0);
    out
}

/// The comment as it sits on a line, with the one space that separates it from
/// the value.
fn beside(comment: &str) -> String {
    match comment.is_empty() {
        true => String::new(),
        false => format!(" {comment}"),
    }
}

fn emit_entry(
    out: &mut Vec<String>,
    key: &str,
    value: &Value,
    look: Look,
    comment: &str,
    indent: usize,
) {
    let pad = " ".repeat(indent);
    match value {
        Value::List(items) if look.flow || items.is_empty() => {
            out.push(format!(
                "{pad}{key}: [{}]{}",
                flow_items(items, look.quote),
                beside(comment)
            ));
        }
        Value::List(items) => {
            out.push(format!("{pad}{key}:{}", beside(comment)));
            for item in items {
                emit_item(out, item, look, indent + 2);
            }
        }
        Value::Map(entries) if entries.is_empty() => {
            out.push(format!("{pad}{key}: {{}}{}", beside(comment)));
        }
        Value::Map(entries) => {
            out.push(format!("{pad}{key}:{}", beside(comment)));
            for (name, value) in entries {
                emit_entry(out, name, value, Look::FREE, "", indent + 2);
            }
        }
        _ => match block_of(value, look.quote) {
            Some((header, body)) => {
                out.push(format!("{pad}{key}: {header}{}", beside(comment)));
                emit_block_lines(out, &body, indent + 2);
            }
            None => out.push(format!(
                "{pad}{key}: {}{}",
                scalar_text(value, look.quote),
                beside(comment)
            )),
        },
    }
}

/// The body of a literal block, one line each, indented past its key.
fn emit_block_lines(out: &mut Vec<String>, body: &[&str], indent: usize) {
    let pad = " ".repeat(indent);
    for line in body {
        out.push(match line.is_empty() {
            true => String::new(),
            false => format!("{pad}{line}"),
        });
    }
}

/// A list on one line, each item as the list's own style writes one.
fn flow_items(items: &[Value], quote: Quote) -> String {
    let body: Vec<String> = items
        .iter()
        .map(|item| match item {
            Value::Text(text) => text_scalar_in(text, quote, true),
            other => scalar_text(other, quote),
        })
        .collect();
    body.join(", ")
}

/// A list item: a scalar after a dash, or a mapping whose first key shares the
/// dash's line.
fn emit_item(out: &mut Vec<String>, item: &Value, look: Look, indent: usize) {
    let pad = " ".repeat(indent);
    match item {
        Value::Map(entries) if !entries.is_empty() => {
            let mut lines = Vec::new();
            for (name, value) in entries {
                emit_entry(&mut lines, name, value, Look::FREE, "", indent + 2);
            }
            lines[0] = format!("{pad}- {}", &lines[0][(indent + 2).min(lines[0].len())..]);
            out.extend(lines);
        }
        Value::List(items) if !items.is_empty() => {
            out.push(format!("{pad}-"));
            for inner in items {
                emit_item(out, inner, look, indent + 2);
            }
        }
        Value::List(_) => out.push(format!("{pad}- []")),
        Value::Map(_) => out.push(format!("{pad}- {{}}")),
        _ => match block_of(item, look.quote) {
            Some((header, body)) => {
                out.push(format!("{pad}- {header}"));
                emit_block_lines(out, &body, indent + 2);
            }
            None => out.push(format!("{pad}- {}", scalar_text(item, look.quote))),
        },
    }
}

/// A scalar as YAML writes it, in the style the file already used.
fn scalar_text(value: &Value, quote: Quote) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Flag(true) => "true".to_owned(),
        Value::Flag(false) => "false".to_owned(),
        Value::Count(number) => crate::config::go_float_text(*number),
        Value::Text(text) => text_scalar(text, quote),
        Value::Stamp(text) => text.clone(),
        // A collection is written as lines of its own, never as one word.
        Value::List(_) => "[]".to_owned(),
        Value::Map(_) => "{}".to_owned(),
    }
}

/// Text as YAML writes it: bare when it can be, in the file's own quotes when it
/// was quoted, and in single quotes when it holds something a bare word may not.
fn text_scalar(text: &str, quote: Quote) -> String {
    text_scalar_in(text, quote, false)
}

/// [`text_scalar`] where `flow` says the value sits on a line of its own or
/// between brackets, which allows less to be written bare.
fn text_scalar_in(text: &str, quote: Quote, flow: bool) -> String {
    match quote {
        Quote::Double => double_quoted(text),
        Quote::Single if quotable(text) => single_quoted(text),
        // A value the file wrote bare stays bare: it already reads as a string,
        // and quoting it now would be a change nobody asked for. Only what would
        // read as nothing, a count, a flag or a date is forced back into quotes,
        // which is what Go's writer does with a value whose style it did not
        // choose.
        Quote::Plain if resolves_to_something_else(text) => double_quoted(text),
        Quote::Plain if plain(text, flow) => text.to_owned(),
        Quote::Plain if quotable(text) => single_quoted(text),
        // A value the document does not have yet is written by the writer's own
        // rules, which also quote the words YAML 1.1 reads as flags, and the base
        // 60 numbers it reads as counts: a front matter file is read by such
        // readers often enough (Hugo and Hexo both are) that the quotes have to
        // be there.
        Quote::Free if resolves_to_something_else(text) || is_old_form(text) => double_quoted(text),
        Quote::Free if plain(text, flow) => text.to_owned(),
        _ if plain(text, flow) => text.to_owned(),
        _ if quotable(text) => single_quoted(text),
        _ => double_quoted(text),
    }
}

fn single_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Text over several lines, as a literal block: the form that keeps each line
/// where the author put it, which is the whole point for a piece of HTML. The
/// header and body are separate because the body is indented as lines.
fn block_of(value: &Value, quote: Quote) -> Option<(String, Vec<&str>)> {
    let Value::Text(text) = value else {
        return None;
    };
    if !text.contains('\n') || quote == Quote::Double {
        return None;
    }
    let trailing = text.len() - text.trim_end_matches('\n').len();
    let (head, chomp) = match trailing {
        0 => (text.as_str(), "-"),
        1 => (&text[..text.len() - 1], ""),
        _ => (text.trim_end_matches('\n'), "+"),
    };
    // A first line that starts with a space would be read as indentation unless
    // the block says how much of it is structure.
    let indicator = match head.starts_with(' ') {
        true => "2",
        false => "",
    };
    let mut body: Vec<&str> = head.split('\n').collect();
    body.extend(std::iter::repeat_n("", trailing.saturating_sub(1)));
    Some((format!("|{indicator}{chomp}"), body))
}

/// Whether text can be written between single quotes: it needs no escape other
/// than the quote itself, which is doubled.
fn quotable(text: &str) -> bool {
    text.chars().all(|ch| !ch.is_control())
}

/// Whether text can be written bare, as the YAML writer decides it: nothing
/// ambiguous, nothing a reader would fold, nothing that reads as another type.
fn plain(text: &str, flow: bool) -> bool {
    if text.is_empty() || !quotable(text) {
        return false;
    }
    if text.starts_with(' ') || text.ends_with(' ') {
        return false;
    }
    if resolves_to_something_else(text) {
        return false;
    }
    let Some(first) = text.chars().next() else {
        return false;
    };
    if "#,[]{}&*!|>'\"%@`".contains(first) {
        return false;
    }
    for (at, ch) in text.char_indices() {
        match ch {
            // A colon is only punctuation when a space or the end follows it,
            // and a hash only starts a comment after a space. Between brackets
            // a colon is punctuation wherever it sits, which is why a keyword
            // of `1:30` is written in quotes there and bare on its own line.
            ':' if flow || text[at + 1..].is_empty() || text[at + 1..].starts_with(' ') => {
                return false;
            }
            ',' | '[' | ']' | '{' | '}' if flow => return false,
            '#' if at > 0 && text[..at].ends_with(' ') => return false,
            _ => {}
        }
    }
    true
}

/// Whether text written bare would be read as something other than a string: a
/// flag, a number, nothing at all, or a date. Those are quoted so that a title
/// that says `10` is a title and not a count.
fn resolves_to_something_else(text: &str) -> bool {
    matches!(text, "" | "~" | "null" | "Null" | "NULL")
        || matches!(text, "true" | "True" | "TRUE" | "false" | "False" | "FALSE")
        || is_number(text)
        || is_timestamp(text)
}

/// Whether text reads as something else to a reader that predates the current
/// spec: a flag, or a base 60 number.
///
/// Go quotes these only when it chooses the style itself, which is what a value
/// the document does not have yet gets. A value the file already wrote bare is
/// left as the file had it, so the two cases are separate rules rather than one.
fn is_old_form(text: &str) -> bool {
    matches!(
        text,
        "y" | "Y"
            | "yes"
            | "Yes"
            | "YES"
            | "on"
            | "On"
            | "ON"
            | "n"
            | "N"
            | "no"
            | "No"
            | "NO"
            | "off"
            | "Off"
            | "OFF"
    ) || is_base60(text)
}

/// Whether text is YAML 1.1 base 60 notation: digits, then one or more `:` groups
/// of at most two digits whose first is below six.
fn is_base60(text: &str) -> bool {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    let body = match body.split_once('.') {
        Some((head, tail)) => match tail.chars().all(|ch| ch.is_ascii_digit() || ch == '_') {
            true => head,
            false => return false,
        },
        None => body,
    };
    let mut parts = body.split(':');
    let first = parts.next().unwrap_or("");
    if !first.starts_with(|ch: char| ch.is_ascii_digit())
        || !first.chars().all(|ch| ch.is_ascii_digit() || ch == '_')
    {
        return false;
    }
    let mut groups = 0;
    for part in parts {
        let digits: Vec<char> = part.chars().collect();
        let below_sixty = match digits.len() {
            1 => digits[0].is_ascii_digit(),
            2 => digits[0].is_ascii_digit() && digits[0] < '6' && digits[1].is_ascii_digit(),
            _ => false,
        };
        if !below_sixty {
            return false;
        }
        groups += 1;
    }
    groups > 0
}

fn is_number(text: &str) -> bool {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    let lower = body.to_ascii_lowercase();
    if matches!(lower.as_str(), ".inf" | ".nan") {
        return true;
    }
    for (prefix, digits) in [
        ("0b", is_binary_digit as fn(char) -> bool),
        ("0o", is_octal_digit as fn(char) -> bool),
        ("0x", is_hex_digit as fn(char) -> bool),
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return !rest.is_empty() && rest.chars().all(|ch| digits(ch) || ch == '_');
        }
    }
    let (mantissa, exponent) = match lower.split_once('e') {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (lower.as_str(), None),
    };
    if let Some(exponent) = exponent {
        let exponent = exponent.strip_prefix(['-', '+']).unwrap_or(exponent);
        if exponent.is_empty() || !exponent.chars().all(|ch| ch.is_ascii_digit()) {
            return false;
        }
    }
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let digits = |part: &str| {
        part.starts_with(|ch: char| ch.is_ascii_digit())
            && part.chars().all(|ch| ch.is_ascii_digit() || ch == '_')
    };
    if !whole.is_empty() && !digits(whole) {
        return false;
    }
    match fraction {
        Some(fraction) => !whole.is_empty() || !fraction.is_empty(),
        None => !whole.is_empty(),
    }
}

fn is_binary_digit(ch: char) -> bool {
    matches!(ch, '0' | '1')
}

fn is_octal_digit(ch: char) -> bool {
    ('0'..='7').contains(&ch)
}

fn is_hex_digit(ch: char) -> bool {
    ch.is_ascii_hexdigit()
}

/// Whether text reads as a date or a date and a time, which YAML would turn into
/// one.
fn is_timestamp(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 8 || !bytes[..4].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let mut parts = text.split('-');
    let (Some(year), Some(month), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if year.len() != 4 || !month.chars().all(|ch| ch.is_ascii_digit()) || month.is_empty() {
        return false;
    }
    let day: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if day.is_empty() {
        return false;
    }
    matches!(
        rest[day.len()..].chars().next(),
        None | Some('T') | Some('t') | Some(' ')
    )
}

/// Text in double quotes, escaped the way the YAML writer escapes it.
fn double_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ch if ch.is_control() => out.push_str(&format!("\\x{:02x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_order_mark_is_a_signature_and_not_a_document() {
        // What the mark would otherwise do is end the document there, which
        // makes a two key file a two document one -- a parse `serde_yaml`
        // refuses and Go's reader does not.
        let marked = "\u{feff}site:\n  title: T\nbuild:\n  pageSize: 3\n";
        assert!(serde_yaml::from_str::<serde_yaml::Value>(marked).is_err());
        let tree: serde_yaml::Value =
            serde_yaml::from_str(strip_bom(marked)).expect("the document it is");
        assert_eq!(tree["build"]["pageSize"], serde_yaml::Value::from(3));
    }

    #[test]
    fn text_without_a_mark_is_left_alone() {
        assert_eq!(strip_bom("site:\n"), "site:\n");
        assert_eq!(strip_bom(""), "");
    }

    fn edited(text: &str, path: &[&str], key: &str, value: Option<&Value>) -> String {
        let mut doc = Doc::parse(text.as_bytes()).expect("the document parses");
        match value {
            Some(value) => doc.set_nested(path, key, value),
            None => doc.delete_nested(path, key),
        }
        String::from_utf8(doc.bytes()).expect("a document is text")
    }

    fn text(value: &str) -> Value {
        Value::Text(value.to_owned())
    }

    fn words(items: &[&str]) -> Value {
        Value::List(items.iter().map(|item| text(item)).collect())
    }

    #[test]
    fn a_value_is_replaced_on_its_own_line() {
        assert_eq!(
            edited(
                "site:\n  title: Plain\n",
                &["site"],
                "title",
                Some(&text("Renamed"))
            ),
            "site:\n  title: Renamed\n"
        );
    }

    #[test]
    fn a_value_that_would_be_read_as_something_else_is_quoted() {
        for (written, expected) in [
            ("true", "site:\n  title: \"true\"\n"),
            ("10", "site:\n  title: \"10\"\n"),
            ("2024-01-02", "site:\n  title: \"2024-01-02\"\n"),
            ("", "site:\n  title: \"\"\n"),
            ("A: B # C", "site:\n  title: 'A: B # C'\n"),
            (" padded ", "site:\n  title: ' padded '\n"),
            ("#fff", "site:\n  title: '#fff'\n"),
            ("中文", "site:\n  title: 中文\n"),
            ("a#b", "site:\n  title: a#b\n"),
            ("yes", "site:\n  title: yes\n"),
            // A file that wrote these bare keeps them bare; they are quoted only
            // where the writer itself picks the style, which is a key the file
            // does not have yet (see `a_new_key_is_written_by_the_writers_rules`).
            ("on", "site:\n  title: on\n"),
            ("1:30", "site:\n  title: 1:30\n"),
            ("0x1f", "site:\n  title: \"0x1f\"\n"),
            ("12e3", "site:\n  title: \"12e3\"\n"),
        ] {
            assert_eq!(
                edited(
                    "site:\n  title: seed\n",
                    &["site"],
                    "title",
                    Some(&text(written))
                ),
                expected,
                "{written:?}"
            );
        }
    }

    #[test]
    fn a_quoted_value_stays_quoted_and_keeps_its_comment() {
        assert_eq!(
            edited(
                "site:\n  title: \"Quoted\"\n",
                &["site"],
                "title",
                Some(&text("New"))
            ),
            "site:\n  title: \"New\"\n"
        );
        assert_eq!(
            edited(
                "site:\n  title: 'Quoted'\n",
                &["site"],
                "title",
                Some(&text("New"))
            ),
            "site:\n  title: 'New'\n"
        );
        assert_eq!(
            edited(
                "site:\n  title: T # the note\n",
                &["site"],
                "title",
                Some(&text("U"))
            ),
            "site:\n  title: U # the note\n"
        );
    }

    #[test]
    fn a_new_key_is_written_by_the_writers_rules() {
        // A key the document does not have yet gets the style Go's writer picks,
        // which also quotes the words a YAML 1.1 reader would take for flags and
        // the base 60 numbers it would take for counts.
        for (written, expected) in [
            ("yes", "title: \"yes\""),
            ("on", "title: \"on\""),
            ("1:30", "title: \"1:30\""),
            ("10", "title: \"10\""),
            ("plain", "title: plain"),
            ("a#b", "title: a#b"),
        ] {
            let line = emit_pair("title", &text(written), Look::FREE, "").join("\n");
            assert_eq!(line, expected, "{written}");
        }
    }

    #[test]
    fn a_list_on_one_line_quotes_a_colon_where_a_bare_word_may_not_hold_one() {
        // Between brackets a colon is punctuation wherever it sits, so `1:30` is
        // quoted there and bare on a line of its own.
        assert_eq!(
            edited(
                "site:\n  keywords: [a, b]\n",
                &["site"],
                "keywords",
                Some(&words(&["1:30", "on"]))
            ),
            "site:\n  keywords: ['1:30', on]\n"
        );
        assert_eq!(
            edited(
                "site:\n  keywords:\n    - a\n    - b\n",
                &["site"],
                "keywords",
                Some(&words(&["1:30", "on"]))
            ),
            "site:\n  keywords:\n    - 1:30\n    - on\n"
        );
    }

    #[test]
    fn a_list_keeps_the_way_it_was_written() {
        assert_eq!(
            edited(
                "site:\n  keywords: [a, b]\n",
                &["site"],
                "keywords",
                Some(&words(&["x", "y"]))
            ),
            "site:\n  keywords: [x, y]\n"
        );
        assert_eq!(
            edited(
                "site:\n  keywords:\n    - a\n    - b\n",
                &["site"],
                "keywords",
                Some(&words(&["x", "y"]))
            ),
            "site:\n  keywords:\n    - x\n    - y\n"
        );
        // A value that used to be a scalar is written as the file writes a list.
        assert_eq!(
            edited(
                "site:\n  keywords: a\n",
                &["site"],
                "keywords",
                Some(&words(&["x"]))
            ),
            "site:\n  keywords:\n    - x\n"
        );
        // And a list on one line stays on one line, however many words it holds.
        assert_eq!(
            edited(
                "site:\n  keywords: []\n",
                &["site"],
                "keywords",
                Some(&words(&["x"]))
            ),
            "site:\n  keywords: [x]\n"
        );
    }

    #[test]
    fn a_flag_and_a_count_are_written_as_themselves() {
        assert_eq!(
            edited(
                "site:\n  noindex: false\n",
                &["site"],
                "noindex",
                Some(&Value::Flag(true))
            ),
            "site:\n  noindex: true\n"
        );
        assert_eq!(
            edited(
                "build:\n  pageSize: 10\n",
                &["build"],
                "pageSize",
                Some(&Value::Count(25.0))
            ),
            "build:\n  pageSize: 25\n"
        );
        // A number is written the way Go writes one, exponent and all.
        assert_eq!(
            edited(
                "build:\n  pageSize: 10\n",
                &["build"],
                "pageSize",
                Some(&Value::Count(1e6))
            ),
            "build:\n  pageSize: 1e+06\n"
        );
    }

    #[test]
    fn text_over_several_lines_is_a_block() {
        assert_eq!(
            edited(
                "site:\n  headHTML: ''\n",
                &["site"],
                "headHTML",
                Some(&text("<a>\n<b>\n"))
            ),
            "site:\n  headHTML: |\n    <a>\n    <b>\n"
        );
        assert_eq!(
            edited(
                "site:\n  headHTML: ''\n",
                &["site"],
                "headHTML",
                Some(&text("<a>\n<b>"))
            ),
            "site:\n  headHTML: |-\n    <a>\n    <b>\n"
        );
        // A first line that starts with a space says how much of it is
        // indentation and how much is the value.
        assert_eq!(
            edited(
                "site:\n  headHTML: ''\n",
                &["site"],
                "headHTML",
                Some(&text(" one\nx\n"))
            ),
            "site:\n  headHTML: |2\n     one\n    x\n"
        );
    }

    #[test]
    fn a_key_the_document_lacks_is_added_at_the_end() {
        assert_eq!(
            edited(
                "site:\n  title: T\n",
                &["site"],
                "description",
                Some(&text("Added"))
            ),
            "site:\n  title: T\n  description: Added\n"
        );
        assert_eq!(
            edited(
                "site:\n  title: T\n",
                &["content"],
                "defaultCategory",
                Some(&text("Notes"))
            ),
            "site:\n  title: T\ncontent:\n  defaultCategory: Notes\n"
        );
    }

    #[test]
    fn a_key_is_taken_out_with_its_block() {
        assert_eq!(
            edited(
                "site:\n  title: T\n  description: D\n  noindex: false\n",
                &["site"],
                "description",
                None
            ),
            "site:\n  title: T\n  noindex: false\n"
        );
        // A section the removal leaves empty goes too.
        assert_eq!(
            edited(
                "theme:\n  name: default\n  settings:\n    accent: red\n",
                &["theme", "settings"],
                "accent",
                None
            ),
            "theme:\n  name: default\n"
        );
    }

    #[test]
    fn a_theme_setting_is_written_inside_its_section() {
        assert_eq!(
            edited(
                "theme:\n  name: default\n  settings:\n    accent: red\n",
                &["theme", "settings"],
                "accent",
                Some(&text("#fff"))
            ),
            "theme:\n  name: default\n  settings:\n    accent: '#fff'\n"
        );
    }

    #[test]
    fn a_menu_is_written_link_by_link_with_its_fields_in_order() {
        let menu = Value::List(vec![Value::Map(vec![
            ("name".to_owned(), text("Docs")),
            ("url".to_owned(), text("/docs/")),
            (
                "children".to_owned(),
                Value::List(vec![Value::Map(vec![
                    ("name".to_owned(), text("API")),
                    ("url".to_owned(), text("/api/")),
                ])]),
            ),
        ])]);
        assert_eq!(
            edited(
                "menus:\n  main:\n    - name: Home\n      url: /\n",
                &["menus"],
                "main",
                Some(&menu)
            ),
            "menus:\n  main:\n    - name: Docs\n      url: /docs/\n      children:\n        - name: API\n          url: /api/\n"
        );
    }

    #[test]
    fn a_menu_that_is_taken_out_takes_its_section_with_it() {
        assert_eq!(
            edited(
                "menus:\n  main:\n    - name: Home\n      url: /\n",
                &["menus"],
                "main",
                None
            ),
            ""
        );
    }

    #[test]
    fn saving_what_is_already_there_changes_nothing() {
        let text = "site:\n  title: T\n  keywords: [a]\n  noindex: false\n";
        for (path, key, value) in [
            (&["site"][..], "title", text_value("T")),
            (&["site"][..], "keywords", words(&["a"])),
            (&["site"][..], "noindex", Value::Flag(false)),
        ] {
            let mut doc = Doc::parse(text.as_bytes()).unwrap();
            doc.set_nested(path, key, &value);
            assert!(!doc.dirty(), "{key} was rewritten");
            assert_eq!(String::from_utf8(doc.bytes()).unwrap(), text);
        }
    }

    fn text_value(value: &str) -> Value {
        text(value)
    }

    #[test]
    fn two_settings_under_one_section_are_both_written() {
        let mut doc = Doc::parse(b"site:\n  title: T\n  description: D\n").unwrap();
        doc.set_nested(&["site"], "title", &text("U"));
        doc.set_nested(&["site"], "description", &text("E"));
        assert_eq!(
            String::from_utf8(doc.bytes()).unwrap(),
            "site:\n  title: U\n  description: E\n"
        );
    }

    #[test]
    fn a_file_with_crlf_and_a_bom_keeps_both() {
        let mut doc = Doc::parse(b"\xEF\xBB\xBFsite:\r\n  title: T\r\n").unwrap();
        doc.set_nested(&["site"], "title", &text("U"));
        assert_eq!(doc.bytes(), b"\xEF\xBB\xBFsite:\r\n  title: U\r\n".to_vec());
    }

    #[test]
    fn an_untouched_document_is_its_own_bytes() {
        let raw = b"# a comment\nsite:\n  title:   T\n";
        let doc = Doc::parse(raw).unwrap();
        assert!(!doc.dirty());
        assert_eq!(doc.bytes(), raw.to_vec());
    }

    #[test]
    fn a_section_written_on_one_line_is_rebuilt_with_the_edit_in_it() {
        assert_eq!(
            edited(
                "site: {title: T, description: D}\n",
                &["site"],
                "title",
                Some(&text("U"))
            ),
            "site:\n  description: D\n  title: U\n"
        );
    }
}
