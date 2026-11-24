//! The field schema a content type or a theme declares.
//!
//! A schema is an ordered list of fields — the order is what the studio renders
//! forms in, so it is carried rather than sorted away — and a field is a key, a
//! type, and whatever that type needs to be drawn and checked.
//!
//! [`validate`] is the same set of rules the Go side applies when a site opens,
//! and it is applied for the same reason: a schema is a promise a form keeps to
//! a file. A key that collides, a select with nothing to choose from, or a
//! default its own field would refuse are all reasons to refuse the config
//! rather than draw a form that cannot be filled in.
//!
//! What is *not* here: reading stored values back as their declared type, and
//! the default of every field. Those are what a renderer and a writer need, and
//! they belong with the code that writes and draws, not with the shape.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::Any;

/// The types a field can declare.
///
/// They are strings rather than an enum on purpose: a schema written for a
/// newer Kite should say "unknown type" — the thing the author can act on —
/// rather than fail at the parser with a message about a token.
pub mod field_type {
    pub const STRING: &str = "string";
    pub const TEXT: &str = "text";
    pub const NUMBER: &str = "number";
    pub const BOOLEAN: &str = "boolean";
    pub const COLOR: &str = "color";
    pub const SELECT: &str = "select";
    pub const MULTI_SELECT: &str = "multiselect";
    pub const IMAGE: &str = "image";
    pub const URL: &str = "url";
    pub const DATE: &str = "date";
    pub const CODE: &str = "code";
    pub const GROUP: &str = "group";
    pub const REPEAT: &str = "repeat";

    /// A heading in the studio's form. It holds no value: the fields in it are
    /// stored beside it, as if it were not there, so a theme can arrange its
    /// form without changing the keys it reads.
    pub const SECTION: &str = "section";

    /// Every type a schema may name, in the order the Go side lists them.
    pub const KNOWN: [&str; 14] = [
        STRING,
        TEXT,
        NUMBER,
        BOOLEAN,
        COLOR,
        SELECT,
        MULTI_SELECT,
        IMAGE,
        URL,
        DATE,
        CODE,
        GROUP,
        REPEAT,
        SECTION,
    ];

    /// The types that hold a set of nested fields.
    pub const NESTING: [&str; 2] = [GROUP, REPEAT];
}

/// The pages a section can ask to be previewed on. A closed list on purpose:
/// the studio draws one of these and nothing else.
pub const PREVIEW_PAGES: [&str; 4] = ["home", "post", "page", "posts"];

/// One choice offered by a select field.
///
/// On a colour field the options are suggestions rather than a limit, which is
/// why they are not checked against the value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// One entry in a [`Schema`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Field {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// The value a new item starts with. Kept as written, so a number stays a
    /// number and a list stays a list.
    ///
    /// `null` is not a default: it is the absence of one, which is why it is
    /// read as `None` rather than kept as [`Any::Null`].
    #[serde(
        default,
        deserialize_with = "default_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub default: Option<Any>,
    #[serde(skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,

    // A bound is written the way `encoding/json` writes a `float64`: a whole
    // number without a fractional part, so `min: 1` reads as `1` rather than
    // `1.0` and a client comparing two answers sees the same number.
    #[serde(
        default,
        deserialize_with = "optional_number",
        serialize_with = "bound",
        skip_serializing_if = "Option::is_none"
    )]
    pub min: Option<f64>,
    #[serde(
        default,
        deserialize_with = "optional_number",
        serialize_with = "bound",
        skip_serializing_if = "Option::is_none"
    )]
    pub max: Option<f64>,
    #[serde(
        default,
        deserialize_with = "optional_number",
        serialize_with = "bound",
        skip_serializing_if = "Option::is_none"
    )]
    pub step: Option<f64>,

    /// The syntax a code field highlights.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,

    /// The nested schema of a group, a repeat or a section.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Schema,

    /// Hides the field until every listed key holds the given value.
    #[serde(rename = "showIf", skip_serializing_if = "BTreeMap::is_empty")]
    pub show_if: BTreeMap<String, Any>,

    /// The page a section is previewed on, one of [`PREVIEW_PAGES`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preview: String,
}

/// An ordered list of fields.
pub type Schema = Vec<Field>;

/// Reports whether a schema is well formed, in the words the author can act on.
pub fn validate(schema: &[Field]) -> Result<(), String> {
    let mut seen = BTreeMap::new();
    level(schema, &mut seen, true)
}

/// Checks one level of a schema.
///
/// A section's fields are stored on the level the section sits on, so they share
/// its keys; a group or a repeat is a value of its own, so its fields start a new
/// set. That is the whole reason `seen` is a parameter.
fn level(schema: &[Field], seen: &mut BTreeMap<String, ()>, top: bool) -> Result<(), String> {
    for (i, field) in schema.iter().enumerate() {
        let at = format!("field {i} ({:?})", field.key);
        if field.key.is_empty() {
            return Err(format!("{at}: key is required"));
        }
        if seen.insert(field.key.clone(), ()).is_some() {
            return Err(format!("{at}: duplicate key"));
        }
        if !field_type::KNOWN.contains(&field.kind.as_str()) {
            return Err(format!("{at}: unknown type {:?}", field.kind));
        }

        if field.kind == field_type::SECTION {
            if !top {
                return Err(format!(
                    "{at}: a section can only sit at the top of a schema"
                ));
            }
            if !field.preview.is_empty() && !PREVIEW_PAGES.contains(&field.preview.as_str()) {
                return Err(format!(
                    "{at}: preview {:?} is not one of {}",
                    field.preview,
                    PREVIEW_PAGES.join(", ")
                ));
            }
            if field.fields.is_empty() {
                return Err(format!(
                    "{at}: type {:?} requires nested fields",
                    field.kind
                ));
            }
            if field.default.is_some() || field.required {
                return Err(format!(
                    "{at}: a section holds no value, so it takes no default and cannot be required"
                ));
            }
            level(&field.fields, seen, false).map_err(|err| format!("{at}: {err}"))?;
            continue;
        }

        if !field.preview.is_empty() {
            return Err(format!("{at}: only a section names a page to preview"));
        }
        if (field.kind == field_type::SELECT || field.kind == field_type::MULTI_SELECT)
            && field.options.is_empty()
        {
            return Err(format!("{at}: type {:?} requires options", field.kind));
        }
        if field_type::NESTING.contains(&field.kind.as_str()) {
            if field.fields.is_empty() {
                return Err(format!(
                    "{at}: type {:?} requires nested fields",
                    field.kind
                ));
            }
            level(&field.fields, &mut BTreeMap::new(), false)
                .map_err(|err| format!("{at}: {err}"))?;
        } else if !field.fields.is_empty() {
            return Err(format!(
                "{at}: type {:?} cannot have nested fields",
                field.kind
            ));
        }
        if let Some(value) = &field.default {
            let problem = field.check(value);
            if !problem.is_empty() {
                return Err(format!("{at}: default: {problem}"));
            }
        }
    }
    Ok(())
}

impl Field {
    /// Reports why a value cannot be stored in this field, or "" when it can.
    ///
    /// Stricter than reading a stored value back, which makes the best of
    /// whatever a file holds: a form that writes a setting learns what was wrong
    /// with it, rather than seeing the value quietly ignored when a page is
    /// drawn.
    pub fn check_required(&self, value: Option<&Any>) -> String {
        if self.required && value.is_none_or(blank) {
            return "a value is required".to_owned();
        }
        match value {
            None => String::new(),
            Some(value) => self.check(value),
        }
    }

    fn check(&self, value: &Any) -> String {
        match self.kind.as_str() {
            field_type::SECTION => "a section holds no value".to_owned(),
            field_type::BOOLEAN => match value {
                Any::Bool(_) => String::new(),
                _ => "want true or false".to_owned(),
            },
            field_type::NUMBER => {
                let Some(number) = number(value) else {
                    return "want a number".to_owned();
                };
                match self.min {
                    Some(min) if number < min => return format!("want at least {min}"),
                    _ => {}
                }
                match self.max {
                    Some(max) if number > max => return format!("want at most {max}"),
                    _ => {}
                }
                String::new()
            }
            field_type::SELECT => match value {
                Any::Str(text) if self.offers(text) => String::new(),
                _ => format!("want one of {}", self.choices()),
            },
            field_type::MULTI_SELECT => {
                let Any::Seq(items) = value else {
                    return format!("want a list of {}", self.choices());
                };
                for item in items {
                    if !matches!(item, Any::Str(text) if self.offers(text)) {
                        return format!("want a list of {}", self.choices());
                    }
                }
                String::new()
            }
            field_type::COLOR => match value {
                Any::Str(text) if text.is_empty() || is_hex_color(text) => String::new(),
                _ => "want a color written as #rrggbb, such as #7d5c3c".to_owned(),
            },
            field_type::URL => match value {
                Any::Str(text) => check_link(text),
                _ => "want a link".to_owned(),
            },
            field_type::DATE => match value {
                Any::Str(text) if text.is_empty() || is_date(text) => String::new(),
                _ => "want a date such as 2026-09-01 or 2026-09-01T10:00".to_owned(),
            },
            field_type::GROUP => {
                let Any::Map(values) = value else {
                    return "want a set of fields".to_owned();
                };
                check_values(&self.fields, values)
            }
            field_type::REPEAT => {
                let Any::Seq(items) = value else {
                    return "want a list".to_owned();
                };
                for (i, item) in items.iter().enumerate() {
                    let Any::Map(values) = item else {
                        return format!("entry {}: want a set of fields", i + 1);
                    };
                    let problem = check_values(&self.fields, values);
                    if !problem.is_empty() {
                        return format!("entry {}: {problem}", i + 1);
                    }
                }
                String::new()
            }
            _ => match value {
                Any::Str(_) => String::new(),
                _ => "want text".to_owned(),
            },
        }
    }

    fn choices(&self) -> String {
        let values: Vec<String> = self
            .options
            .iter()
            .map(|choice| format!("{:?}", choice.value))
            .collect();
        values.join(", ")
    }

    fn offers(&self, value: &str) -> bool {
        self.options.iter().any(|choice| choice.value == value)
    }
}

/// Checks the values of a group, or of one entry of a repeat.
fn check_values(schema: &[Field], values: &BTreeMap<String, Any>) -> String {
    for field in values_of(schema) {
        let problem = field.check_required(values.get(&field.key));
        if !problem.is_empty() {
            return format!("{}: {problem}", field.key);
        }
    }
    String::new()
}

/// The fields that hold values at this level, with the fields of each section in
/// its place and the section itself left out.
fn values_of(schema: &[Field]) -> Vec<&Field> {
    let mut out = Vec::new();
    for field in schema {
        if field.kind == field_type::SECTION {
            out.extend(values_of(&field.fields));
            continue;
        }
        out.push(field);
    }
    out
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Reads a bound, which YAML may write as a whole number.
fn optional_number<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Integer(i64),
        Float(f64),
    }
    Ok(match Option::<Number>::deserialize(deserializer)? {
        None => None,
        Some(Number::Integer(value)) => Some(value as f64),
        Some(Number::Float(value)) => Some(value),
    })
}

/// Writes a bound the way `encoding/json` writes a `float64`.
fn bound<S: serde::Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    match value {
        None => serializer.serialize_none(),
        Some(value) => crate::config::go_f64(*value, serializer),
    }
}

/// Reads a declared default, keeping `null` out of it.
fn default_value<'de, D>(deserializer: D) -> Result<Option<Any>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Any>::deserialize(deserializer)?;
    Ok(value.filter(|value| !matches!(value, Any::Null)))
}

fn blank(value: &Any) -> bool {
    match value {
        Any::Null => true,
        Any::Str(text) => text.trim().is_empty(),
        Any::Seq(items) => items.is_empty(),
        _ => false,
    }
}

fn number(value: &Any) -> Option<f64> {
    match value {
        Any::Int(number) => Some(*number as f64),
        Any::Float(number) => Some(*number),
        _ => None,
    }
}

/// `#rrggbb`, and the shorter and longer forms a browser also understands.
fn is_hex_color(text: &str) -> bool {
    let Some(digits) = text.strip_prefix('#') else {
        return false;
    };
    matches!(digits.len(), 3 | 4 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// Accepts an address on the web, a mail or phone link, and a path within the
/// site. Anything else — a `javascript:` link above all — is refused before it
/// can reach a page.
///
/// The Go side asks `url.Parse` first and refuses what it cannot read; this asks
/// the two questions that make `url.Parse` say no to text a form can hold — a
/// control character where a character belongs, and a `%` that does not escape
/// anything — and refuses those in the same words, so a form shows the author the
/// same message either way.
fn check_link(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    if text.chars().any(|c| c.is_control() || c == ' ') || has_invalid_escape(text) {
        return "not a link".to_owned();
    }
    let Some((scheme, rest)) = split_scheme(text) else {
        // No scheme at all is a path, which is what a link within the site is.
        return String::new();
    };
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => match host_of(rest) {
            Some(host) if !host.is_empty() => String::new(),
            _ => "a web address needs a host, such as https://example.com".to_owned(),
        },
        "mailto" | "tel" => String::new(),
        _ => "want a link starting with https://, http://, mailto:, tel: or /".to_owned(),
    }
}

/// Whether a `%` is followed by the two digits a percent escape needs.
fn has_invalid_escape(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'%' {
            at += 1;
            continue;
        }
        let two = bytes.get(at + 1).zip(bytes.get(at + 2));
        match two {
            Some((high, low)) if high.is_ascii_hexdigit() && low.is_ascii_hexdigit() => at += 3,
            _ => return true,
        }
    }
    false
}

/// Splits `scheme:rest` the way `url.Parse` does: letters, digits, `+`, `-` and
/// `.`, then a colon, and never past the first `/`, `?` or `#` — past those the
/// text is a path, not a scheme.
fn split_scheme(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find([':', '/', '?', '#'])
        .filter(|at| text.as_bytes()[*at] == b':')?;
    let scheme = &text[..end];
    let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then(|| (scheme, &text[end + 1..]))
}

/// The authority of a `//host/path` remainder, without its user info and port.
fn host_of(rest: &str) -> Option<&str> {
    let rest = rest.strip_prefix("//")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host);
    Some(host)
}

/// The date shapes the Go side accepts, in its order: a date, the same with
/// minutes, with seconds, and a full RFC 3339 instant.
///
/// The calendar is checked by [`crate::time::parse`], which is the reader the
/// rest of this crate already trusts, so there is one idea of what a day is.
fn is_date(text: &str) -> bool {
    // The space-separated form is a timestamp in a source file, not a date a
    // form writes: the Go side's list does not have it.
    if text.contains(' ') {
        return false;
    }
    if crate::time::parse(text).is_some() {
        return true;
    }
    // `2006-01-02T15:04` is the one shape the shared reader does not take,
    // because an instant needs seconds. Adding them asks the same question.
    crate::time::parse(&format!("{text}:00")).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(yaml: &str) -> Schema {
        serde_yaml::from_str(yaml).expect("parses")
    }

    #[test]
    fn a_post_accesses_its_fields_in_declaration_order() {
        let schema = fields(
            "- key: description\n  type: text\n  label: Description\n- key: cover\n  type: image\n",
        );
        assert_eq!(schema.len(), 2);
        assert_eq!(schema[0].key, "description");
        assert_eq!(schema[0].kind, field_type::TEXT);
        assert!(validate(&schema).is_ok());
    }

    #[test]
    fn a_null_default_is_no_default() {
        let schema = fields("- key: a\n  type: string\n  default: null\n");
        assert_eq!(schema[0].default, None, "null means there is no default");
    }

    #[test]
    fn a_default_stays_the_shape_it_was_written_in() {
        let schema = fields("- key: a\n  type: number\n  default: 3\n");
        assert_eq!(schema[0].default, Some(Any::Int(3)));
        let schema = fields("- key: a\n  type: text\n  default: a line\n");
        assert_eq!(schema[0].default, Some(Any::Str("a line".to_owned())));
    }

    #[test]
    fn a_section_shares_its_levels_keys_and_a_group_does_not() {
        let shared = fields(
            "- key: a\n  type: string\n- key: s\n  type: section\n  fields:\n    - key: a\n      type: string\n",
        );
        assert_eq!(
            validate(&shared),
            Err("field 1 (\"s\"): field 0 (\"a\"): duplicate key".to_owned())
        );

        let apart =
            fields("- key: g\n  type: group\n  fields:\n    - key: g\n      type: string\n");
        assert!(validate(&apart).is_ok(), "a group's keys are its own");
    }

    #[test]
    fn a_schema_is_refused_for_the_same_reasons_the_go_side_refuses_it() {
        for (yaml, want) in [
            ("- type: string\n", "field 0 (\"\"): key is required"),
            (
                "- key: a\n  type: strin\n",
                "field 0 (\"a\"): unknown type \"strin\"",
            ),
            (
                "- key: a\n  type: select\n",
                "field 0 (\"a\"): type \"select\" requires options",
            ),
            (
                "- key: a\n  type: string\n  fields:\n    - key: b\n      type: string\n",
                "field 0 (\"a\"): type \"string\" cannot have nested fields",
            ),
            (
                "- key: a\n  type: number\n  min: 3\n  default: 1\n",
                "field 0 (\"a\"): default: want at least 3",
            ),
            (
                "- key: a\n  type: url\n  default: \"javascript:alert(1)\"\n",
                "field 0 (\"a\"): default: want a link starting with https://, http://, mailto:, tel: or /",
            ),
            (
                "- key: a\n  type: section\n  preview: nowhere\n  fields:\n    - key: b\n      type: string\n",
                "field 0 (\"a\"): preview \"nowhere\" is not one of home, post, page, posts",
            ),
        ] {
            assert_eq!(validate(&fields(yaml)), Err(want.to_owned()), "{yaml}");
        }
    }

    #[test]
    fn a_section_can_only_sit_at_the_top() {
        let schema = fields(
            "- key: g\n  type: group\n  fields:\n    - key: s\n      type: section\n      fields:\n        - key: a\n          type: string\n",
        );
        assert_eq!(
            validate(&schema),
            Err(
                "field 0 (\"g\"): field 0 (\"s\"): a section can only sit at the top of a schema"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_link_is_read_the_way_a_browser_would_read_it() {
        for (text, want) in [
            ("", ""),
            ("/about", ""),
            ("about/me", ""),
            ("https://example.com/a?b=1", ""),
            ("mailto:a@b.test", ""),
            ("tel:+1234", ""),
            (
                "https://",
                "a web address needs a host, such as https://example.com",
            ),
            (
                "javascript:alert(1)",
                "want a link starting with https://, http://, mailto:, tel: or /",
            ),
            ("javascript: alert(1)", "not a link"),
            ("a%zz", "not a link"),
            ("https://example.com/a%20b", ""),
            ("a b", "not a link"),
            ("https://a b.test", "not a link"),
        ] {
            assert_eq!(check_link(text), want, "{text:?}");
        }
    }

    #[test]
    fn a_date_is_a_day_or_an_instant() {
        for text in [
            "2026-09-01",
            "2026-09-01T10:00",
            "2026-09-01T10:00:00",
            "2026-09-01T10:00:00Z",
        ] {
            assert!(is_date(text), "{text}");
        }
        for text in ["2026-02-30", "2026-9-1", "2026-09-01 10:00", "10:00", ""] {
            assert!(!is_date(text), "{text}");
        }
    }

    #[test]
    fn a_colour_is_the_short_and_the_long_form() {
        for text in ["#abc", "#abcd", "#aabbcc", "#aabbccdd"] {
            assert!(is_hex_color(text), "{text}");
        }
        for text in ["", "#ab", "#abcde", "abc", "#gggggg"] {
            assert!(!is_hex_color(text), "{text}");
        }
    }
}
