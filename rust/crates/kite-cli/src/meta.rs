//! An item's metadata, as the two readers hand it to a client.
//!
//! The index stores `meta_json` with two conventions `metajson` documents: a
//! timestamp is an object `{"$time": "..."}`, and a whole float keeps a `.0` so
//! that it reads back as a `float64` rather than an integer. Both have to be
//! undone before the value leaves this program, and the second one cannot be
//! undone by `serde_json` alone: `encoding/json` writes a `float64` as the
//! shortest text that round-trips, so Go's `8.0` goes out as `8` and its
//! `1e20` as `100000000000000000000`, while a `serde_json::Number` built from
//! the same digits prints `8.0` and `1e+20`.
//!
//! So the value is kept as the shape it is and written by hand. There are only
//! seven of them, and the number is the only one with a rule worth writing.

use serde::ser::{Serialize, SerializeMap, Serializer};

/// One value from an item's front matter.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// An integer, as the digits the column held.
    Integer(String),
    /// A float, which `encoding/json` writes as its shortest round-trip text.
    Float(f64),
    Text(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl Value {
    /// Whether the author pinned the item, which is what `meta.pinned` means.
    pub fn pins(&self) -> bool {
        match self {
            Value::Map(pairs) => pairs
                .iter()
                .any(|(key, value)| key == "pinned" && matches!(value, Value::Bool(true))),
            _ => false,
        }
    }

    /// Reads a `serde_json` value into this one, which is what a front matter
    /// value is before it has been through the column.
    pub fn from_json(value: &serde_json::Value) -> Self {
        of_json(value)
    }
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Null => serializer.serialize_unit(),
            Value::Bool(flag) => serializer.serialize_bool(*flag),
            // An integer larger than an `i64` is still an integer, and it has
            // to reach a client as the digits it was stored with; a float has to
            // reach it the way `encoding/json` writes one. Serde has no number
            // form that spans both, so the text goes through the door
            // `serde_json` keeps for a number it is handed as a string.
            Value::Integer(digits) => bare_number(serializer, digits),
            Value::Float(float) => bare_number(serializer, &go_float(*float)),
            Value::Text(text) => serializer.serialize_str(text),
            Value::List(items) => items.serialize(serializer),
            Value::Map(pairs) => {
                let mut map = serializer.serialize_map(Some(pairs.len()))?;
                for (key, value) in pairs {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
        }
    }
}

/// Writes a number as the text it already is.
///
/// `serde_json` keeps one door for this: a struct whose single field is named
/// [`DIGITS`] is written as that field's text, unquoted. It is the only way a
/// number this program has already decided the spelling of reaches the output
/// without a serializer deciding it again -- and `serde_json`'s decision is not
/// `encoding/json`'s.
fn bare_number<S: Serializer>(serializer: S, text: &str) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeStruct;
    let mut number = serializer.serialize_struct(DIGITS, 1)?;
    number.serialize_field(DIGITS, text)?;
    number.end()
}

/// The one struct name a serializer is told to write bare.
///
/// `serde_json` writes a struct with this one field as the number its text
/// names, which is how an integer wider than 64 bits reaches a client.
pub const DIGITS: &str = "$serde_json::private::Number";

/// Reads a stored `meta_json` into the values a client sees.
///
/// An unreadable column is an item with no metadata: the indexer cannot have
/// written one, and a reader that failed the whole listing over it would answer
/// nothing for a file somebody else edited.
pub fn of(meta_json: &str) -> Value {
    match serde_json::from_str::<serde_json::Value>(meta_json) {
        Ok(value) => of_json(&value),
        Err(_) => Value::Map(Vec::new()),
    }
}

fn of_json(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(flag) => Value::Bool(*flag),
        serde_json::Value::Number(number) => number_of(number),
        serde_json::Value::String(text) => Value::Text(text.clone()),
        serde_json::Value::Array(items) => Value::List(items.iter().map(of_json).collect()),
        serde_json::Value::Object(map) => {
            // A time was written as an object with exactly this one key, and
            // reading it back as a string is what the Go side's `restore`
            // does. Any other object keeps its keys in the order it had them.
            if map.len() == 1
                && let Some(serde_json::Value::String(time)) = map.get(TIME_KEY)
            {
                return Value::Text(time.clone());
            }
            Value::Map(
                map.iter()
                    .map(|(key, value)| (key.clone(), of_json(value)))
                    .collect(),
            )
        }
    }
}

/// The one key of the object a time is written as.
const TIME_KEY: &str = "$time";

fn number_of(number: &serde_json::Number) -> Value {
    let text = number.to_string();
    // The column already says which numbers are floats: `metajson.Marshal`
    // gives one a `.0` when it would otherwise look whole, and YAML's own floats
    // keep their exponent. A number whose text carries neither is an integer.
    if !text.contains(['.', 'e', 'E']) {
        return Value::Integer(text);
    }
    match number.as_f64() {
        Some(float) => Value::Float(float),
        // A float no `f64` can hold is not something the column can carry
        // either, and the digits are the closest answer there is.
        None => Value::Integer(text),
    }
}

/// A `float64` as `encoding/json` writes one.
///
/// The shortest digits that round-trip, in decimal form while the magnitude sits
/// between 1e-4 and 1e21 and in exponent form outside that -- which is what
/// `strconv.AppendFloat` chooses for the 'g' format `encoding/json` asks for.
pub fn go_float(float: f64) -> String {
    if float == 0.0 {
        return if float.is_sign_negative() {
            "-0".to_owned()
        } else {
            "0".to_owned()
        };
    }
    if (1e-4..1e21).contains(&float.abs()) {
        // Rust's own Display is that algorithm, and inside this range it is
        // already decimal: `1e20` prints as its twenty-one digits.
        return format!("{float}");
    }
    // Outside it, Go keeps the exponent with a sign and no padding: `1e+21`,
    // `1e-7`. Rust writes `1e21` and `1e-7`, so only the sign is added.
    let text = format!("{float:e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{mantissa}e{sign}{}", exponent.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(column: &str) -> String {
        serde_json::to_string(&of(column)).unwrap()
    }

    // A float as `encoding/json` writes one: the shortest digits that round-trip,
    // in decimal form while its magnitude sits between 1e-4 and 1e21 and in
    // exponent form outside that. Measured against `strconv`, one value at a
    // time.
    #[test]
    fn go_writes_a_float_this_way() {
        let cases = [
            (8.0, "8"),
            (8.5, "8.5"),
            (0.0001, "0.0001"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
        ];
        for (float, want) in cases {
            assert_eq!(go_float(float), want, "{float}");
        }
    }

    // Every one of these is what `json.Marshal` said about the same stored
    // column, measured against the Go types the reader restores.
    #[test]
    fn a_float_is_written_the_way_encoding_json_writes_one() {
        let columns = [
            (r#"{"weight":8.0}"#, r#"{"weight":8}"#),
            (r#"{"weight":8}"#, r#"{"weight":8}"#),
            (r#"{"weight":8.5}"#, r#"{"weight":8.5}"#),
            (r#"{"ratio":0.0001}"#, r#"{"ratio":0.0001}"#),
            (r#"{"big":1e20}"#, r#"{"big":100000000000000000000}"#),
            (r#"{"huge":1e21}"#, r#"{"huge":1e+21}"#),
            (r#"{"small":1e-7}"#, r#"{"small":1e-7}"#),
            (
                r#"{"nested":{"a":8.0},"list":[1.0,2]}"#,
                r#"{"list":[1,2],"nested":{"a":8}}"#,
            ),
        ];
        for (stored, want) in columns {
            assert_eq!(written(stored), want, "{stored}");
        }
    }

    // A date is an object in the column and a string on the wire.
    #[test]
    fn a_stored_time_is_a_string_again() {
        assert_eq!(
            written(r#"{"date":{"$time":"2026-11-24T11:25:26Z"}}"#),
            r#"{"date":"2026-11-24T11:25:26Z"}"#
        );
    }

    // The key `$time` does not make every object a time: an object with it and
    // something else is an object, which is what the Go side's `restore` says
    // too.
    #[test]
    fn an_object_with_a_time_and_something_else_is_an_object() {
        assert_eq!(
            written(r#"{"event":{"$time":"2026-11-24T11:25:26Z","note":"x"}}"#),
            r#"{"event":{"$time":"2026-11-24T11:25:26Z","note":"x"}}"#
        );
    }

    // An empty column is an object, not a gap: the column is `NOT NULL`, so a
    // item with no metadata has `{}` in it.
    #[test]
    fn an_empty_column_is_an_empty_object() {
        assert!(!of("{}").pins());
        assert_eq!(serde_json::to_string(&of("{}")).unwrap(), "{}");
    }

    #[test]
    fn the_pin_is_read_off_the_metadata() {
        assert!(of(r#"{"pinned":true}"#).pins());
        assert!(!of(r#"{"pinned":"true"}"#).pins());
        assert!(!of(r#"{"pinned":1}"#).pins());
    }
}
