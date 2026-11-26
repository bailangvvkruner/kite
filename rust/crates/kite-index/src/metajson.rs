//! An item's front matter values as the index keeps them.
//!
//! This is `internal/index/metajson`, and it is a byte convention rather than a
//! convenience: `meta_json` is a column in a database the Go side also writes,
//! so a reader that disagrees about how a value is spelled is reading a
//! different value.
//!
//! Two things plain JSON cannot express, and which is why this is not
//! `serde_json::to_string`:
//!
//! * A date. `2026-11-24T11:25:26Z` in a YAML file is a `time.Time` once the Go
//!   side has read it, and writing it as a bare string would hand the template
//!   that formats it something it cannot format.
//! * A whole number that is not an integer. A float with no fraction keeps a
//!   `.0`, so that `8.0` and `8` do not read back as the same value.
//!
//! Keys are written in name order, because the value is a mapping and an
//! unsorted mapping would make every reconcile write a different string for the
//! same item.

use serde_yaml::Value;

/// The one key of the object a time is written as.
const TIME_KEY: &str = "$time";

/// Writes meta as JSON, keys in order.
///
/// `meta` is already sorted by name -- [`kite_site::item::Item`] sorts it when
/// it decodes -- but the sort is repeated here because this function is also
/// the one that decides the order, and a caller that built a mapping by hand
/// would otherwise get the order it happened to insert in.
pub fn write(meta: &[(String, Value)]) -> Result<String, Error> {
    let mut sorted: Vec<&(String, Value)> = meta.iter().collect();
    sorted.sort_by_key(|pair| &pair.0);

    let mut out = String::from("{");
    for (at, (key, value)) in sorted.into_iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        // A key is quoted the way JSON quotes one, which `serde_json` does and
        // a hand-written escape would get wrong for a control character.
        out.push_str(&serde_json::to_string(key).map_err(Error::Json)?);
        out.push(':');
        write_value(&mut out, value)?;
    }
    out.push('}');
    Ok(out)
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("metajson: {0}")]
    Json(serde_json::Error),

    #[error("metajson: {0:?} cannot be written as JSON")]
    Unwritable(Value),
}

fn write_value(out: &mut String, value: &Value) -> Result<(), Error> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => write_number(out, number),
        Value::String(text) => {
            // A string that is a timestamp is written as a time, because that
            // is what the Go side has by the time it gets here: YAML hands it a
            // `time.Time` for the same bytes.
            match time_of(text) {
                Some(rfc3339) => {
                    out.push_str("{\"");
                    out.push_str(TIME_KEY);
                    out.push_str("\":");
                    out.push_str(&serde_json::to_string(&rfc3339).map_err(Error::Json)?);
                    out.push('}');
                }
                None => out.push_str(&serde_json::to_string(text).map_err(Error::Json)?),
            }
        }
        Value::Sequence(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                write_value(out, item)?;
            }
            out.push(']');
        }
        Value::Mapping(map) => {
            let mut pairs: Vec<(&Value, &Value)> = map.iter().collect();
            // A nested mapping is sorted too, for the same reason the outer
            // one is: two equal mappings must write the same bytes.
            pairs.sort_by_key(|pair| key_of(pair.0));
            out.push('{');
            for (at, (key, item)) in pairs.into_iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                let name = match key {
                    Value::String(text) => text.clone(),
                    other => key_of(other),
                };
                out.push_str(&serde_json::to_string(&name).map_err(Error::Json)?);
                out.push(':');
                write_value(out, item)?;
            }
            out.push('}');
        }
        Value::Tagged(tagged) => write_value(out, &tagged.value)?,
    }
    Ok(())
}

/// A float with no fraction keeps a `.0`, so that it does not read back as an
/// integer.
fn write_number(out: &mut String, number: &serde_yaml::Number) {
    // The YAML number's own text is what the author wrote, and `1.0` must not
    // become `1`. `serde_json` would print the float canonically, which drops
    // the fraction.
    let text = number.to_string();
    if number.is_f64() && !text.contains(['.', 'e', 'E']) {
        out.push_str(&text);
        out.push_str(".0");
    } else {
        out.push_str(&text);
    }
}

fn key_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.as_str().unwrap_or_default().to_owned(),
    }
}

/// The RFC 3339 spelling of a string that is a timestamp, or none.
///
/// This is deliberately narrow. A description that happens to read like a date
/// is a description, and turning it into an object would change the value the
/// author sees in the editor. Only the spellings a front matter field actually
/// carries are read as times.
///
/// The offset is kept, not normalised to UTC. `2026-12-01T08:00:00+08:00` and
/// `2026-12-01T00:00:00Z` are the same instant but not the same string, and the
/// template that formats this value prints the wall clock the author wrote. The
/// Go side keeps it too, because a `time.Time` remembers the zone it was parsed
/// in and `RFC3339Nano` writes that zone back out.
fn time_of(text: &str) -> Option<String> {
    // A string that is not a time is left alone; `parse` is the one judge of
    // that, so this function and the rest of the crate agree on what a date is.
    let unix = kite_site::time::parse(text)?;
    // A date on its own is not RFC 3339 -- `time.Time.Format` always writes the
    // time of day -- so the bare spelling becomes midnight.
    if !text.contains('T') && !text.contains(' ') {
        return Some(kite_site::time::text(unix));
    }
    // Anything fuller is already RFC 3339: the reader of a front matter writes
    // the timestamps this accepts, and re-deriving the text from the instant
    // would only lose the zone.
    Some(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    // The three things the format exists for: order, dates, and whole floats.
    #[test]
    fn the_shape_of_the_column() {
        let written = write(&meta(&[
            ("title", Value::String("Hello".into())),
            ("draft", Value::Bool(false)),
            ("weight", Value::Number(serde_yaml::Number::from(3))),
        ]))
        .unwrap();
        assert_eq!(written, r#"{"draft":false,"title":"Hello","weight":3}"#);
    }

    #[test]
    fn keys_are_written_in_name_order() {
        let written = write(&meta(&[
            ("z", Value::String("last".into())),
            ("a", Value::String("first".into())),
            ("m", Value::String("middle".into())),
        ]))
        .unwrap();
        assert_eq!(written, r#"{"a":"first","m":"middle","z":"last"}"#);
    }

    // A float with no fraction keeps a `.0`, or `8.0` and `8` read back as the
    // same value and a template comparing a count with `8` starts matching.
    #[test]
    fn a_whole_float_keeps_its_fraction() {
        let written = write(&meta(&[
            ("f", Value::Number(serde_yaml::Number::from(8.0))),
            ("i", Value::Number(serde_yaml::Number::from(8))),
        ]))
        .unwrap();
        assert_eq!(written, r#"{"f":8.0,"i":8}"#);
    }

    // A date is written as a time, because that is what the Go side has by the
    // time it writes this column.
    #[test]
    fn a_timestamp_is_written_as_a_time() {
        let written = write(&meta(&[(
            "event",
            Value::String("2026-11-24T11:25:26Z".into()),
        )]))
        .unwrap();
        assert_eq!(written, r#"{"event":{"$time":"2026-11-24T11:25:26Z"}}"#);
    }

    // A bare date is midnight UTC, which is what the Go side's parser does.
    #[test]
    fn a_bare_date_is_midnight() {
        let written = write(&meta(&[("event", Value::String("2026-11-24".into()))])).unwrap();
        assert_eq!(written, r#"{"event":{"$time":"2026-11-24T00:00:00Z"}}"#);
    }

    // An offset is kept, not normalised: the same instant in two zones is two
    // strings, and the template prints the wall clock the author wrote.
    #[test]
    fn an_offset_is_kept() {
        let written = write(&meta(&[(
            "event",
            Value::String("2026-12-01T08:00:00+08:00".into()),
        )]))
        .unwrap();
        assert_eq!(
            written,
            r#"{"event":{"$time":"2026-12-01T08:00:00+08:00"}}"#
        );
    }

    // A fraction survives, and so does the trailing zero it does not have:
    // `RFC3339Nano` drops trailing zeros, and a second parse must not add them.
    #[test]
    fn a_fraction_is_kept_as_written() {
        let written = write(&meta(&[(
            "at",
            Value::String("2026-11-24T11:25:26.5Z".into()),
        )]))
        .unwrap();
        assert_eq!(written, r#"{"at":{"$time":"2026-11-24T11:25:26.5Z"}}"#);
    }

    // A description that reads like a date is a description. Turning it into an
    // object would change the value the author sees.
    #[test]
    fn prose_that_is_not_a_time_stays_prose() {
        let written = write(&meta(&[
            (
                "description",
                Value::String("2026-11-24 was a Tuesday".into()),
            ),
            ("note", Value::String("2026-13-45".into())),
        ]))
        .unwrap();
        assert_eq!(
            written,
            r#"{"description":"2026-11-24 was a Tuesday","note":"2026-13-45"}"#
        );
    }

    // Empty is an object and not a gap, because the column is `NOT NULL`.
    #[test]
    fn no_meta_is_an_empty_object() {
        assert_eq!(write(&[]).unwrap(), "{}");
    }

    // Nesting, lists, and the null a field can be.
    #[test]
    fn lists_and_nesting_carry_through() {
        let written = write(&meta(&[
            (
                "tags",
                Value::Sequence(vec![Value::String("b".into()), Value::String("a".into())]),
            ),
            ("cover", Value::Null),
            (
                "spec",
                Value::Mapping(
                    [
                        (Value::String("z".into()), Value::Bool(true)),
                        (Value::String("a".into()), Value::Number(1.into())),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ),
        ]))
        .unwrap();
        assert_eq!(
            written,
            r#"{"cover":null,"spec":{"a":1,"z":true},"tags":["b","a"]}"#
        );
    }
}
