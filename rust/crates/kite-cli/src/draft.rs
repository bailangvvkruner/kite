//! The draft a save carries, and what Go says about one the editor spoilt.
//!
//! This is the request body of every route that stores a page: `POST
//! /wordcount` counts one, and the writes that follow take the same document.
//! It is therefore read here, once, with the words Go uses, because a client
//! that is told why a draft was refused has to be told the same thing whichever
//! implementation answered.
//!
//! Two decisions are worth naming. The keys are read in the order they were
//! written rather than sorted, because Go's decoder refuses the first fault it
//! meets and two faults in one body would otherwise be reported differently.
//! And `published_at` is read by a reader of its own, which refuses the shapes
//! Go's `time.Parse` refuses and accepts the ones it accepts (a day beyond the
//! month's end is a refusal; a zone offset of twenty-four hours is not).

use std::collections::BTreeMap;
use std::fmt;

use axum::body::Body;
use axum::http::StatusCode;
use serde::Deserialize;
use serde::de::{self, Error as _, MapAccess, Visitor};
use serde_json::{Map, Value};

use crate::wire::json_kind;

/// The most a draft may be. A page is text, and anything this large is not one.
pub const MAX_BODY: usize = 8 << 20;

/// Why a body was refused: the status, and the sentence the answer carries.
pub type Refusal = (StatusCode, String);

/// One draft, as an editor sends it.
///
/// Absent and empty are the same value here, exactly as on the Go side: a
/// missing key leaves the zero value in place, and neither side can tell it from
/// a key that was sent empty.
#[derive(Debug, Default, PartialEq)]
pub struct Draft {
    pub kind: String,
    pub title: String,
    pub slug: String,
    pub status: String,
    pub body: String,
    pub meta: Map<String, Value>,
    pub taxonomies: BTreeMap<String, Vec<String>>,
    pub aliases: Vec<String>,
    pub locale: String,
    pub published_at: Option<Instant>,
}

/// A moment, as an RFC 3339 timestamp names it.
///
/// The fraction is kept apart from the second rather than folded into it: the
/// Go side stores a `time.Time`, and a file written back from one says the
/// fraction it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instant {
    pub unix: i64,
    pub nanos: u32,
}

/// The layout Go parses `published_at` with, spelled as Go spells it: it is part
/// of every refusal's sentence.
const RFC3339: &str = "2006-01-02T15:04:05Z07:00";

/// Reads the body of a save, or says why it cannot be read.
///
/// A refusal is a status and a sentence rather than a response, so that a caller
/// that has an answer of its own keeps it cheap.
pub async fn read(body: Body) -> Result<Draft, Refusal> {
    let malformed = |message: String| (StatusCode::BAD_REQUEST, message);
    let bytes = axum::body::to_bytes(body, MAX_BODY).await.map_err(|_| {
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            "the body is too large".to_owned(),
        )
    })?;
    // An empty body reaches Go's decoder as an end of file before anything else
    // can be said about it, and so does one of nothing but spaces.
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(malformed("malformed body: EOF".to_owned()));
    }
    match serde_json::from_slice::<Draft>(&bytes) {
        Ok(draft) => Ok(draft),
        // A second document after the first is refused in the same words,
        // whatever it is: Go has already read what it came for.
        Err(err) if err.to_string().starts_with("trailing characters") => Err(malformed(
            "the body carries more than one document".to_owned(),
        )),
        Err(err) => Err(malformed(format!(
            "malformed body: {}",
            without_position(&err)
        ))),
    }
}

/// A decoder's message without where in the line it happened.
///
/// Go's messages name the field and the type and no position, because the
/// position of the fault is not what a client can act on: the sentence is.
pub(crate) fn without_position(err: &serde_json::Error) -> String {
    let text = err.to_string();
    match text.find(" at line ") {
        Some(at) => text[..at].to_owned(),
        None => text,
    }
}

impl<'de> Deserialize<'de> for Draft {
    fn deserialize<D>(deserializer: D) -> Result<Draft, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Any rather than map: `null` is a draft with nothing in it on the Go
        // side, and a map-only reader would refuse it before this sees it.
        deserializer.deserialize_any(Shape)
    }
}

/// The one reader of a draft's JSON, in the order the keys were written.
struct Shape;

impl<'de> Visitor<'de> for Shape {
    type Value = Draft;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a draft")
    }

    /// `null` is the zero draft: Go reads it as "no field was set".
    fn visit_unit<E: de::Error>(self) -> Result<Draft, E> {
        Ok(Draft::default())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Draft, A::Error> {
        let mut draft = Draft::default();
        while let Some(key) = map.next_key::<String>()? {
            // The value is read before it is judged, as Go reads it: a fault
            // inside one key is reported as that key's, not as the next one's.
            let value = map.next_value::<Value>()?;
            match key.as_str() {
                "kind" => draft.kind = text(&key, value)?,
                "title" => draft.title = text(&key, value)?,
                "slug" => draft.slug = text(&key, value)?,
                "status" => draft.status = text(&key, value)?,
                "body" => draft.body = text(&key, value)?,
                "locale" => draft.locale = text(&key, value)?,
                "meta" => draft.meta = table(&key, value)?,
                "aliases" => draft.aliases = texts(&key, value)?,
                "taxonomies" => draft.taxonomies = lists(&key, value)?,
                "published_at" => draft.published_at = moment(&key, value)?,
                // Go refuses a field it does not know rather than ignoring it:
                // a client that spells one wrong would otherwise save nothing
                // and be told it worked.
                _ => {
                    return Err(A::Error::custom(format!("json: unknown field {key:?}")));
                }
            }
        }
        Ok(draft)
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Draft, E> {
        Err(not_a_draft("bool"))
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Draft, E> {
        Err(not_a_draft("number"))
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Draft, E> {
        Err(not_a_draft("number"))
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Draft, E> {
        Err(not_a_draft("number"))
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<Draft, E> {
        Err(not_a_draft("string"))
    }

    fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Draft, A::Error> {
        // Read to the end so that the message is about the array's kind rather
        // than about where in it the reader gave up.
        while seq.next_element::<de::IgnoredAny>()?.is_some() {}
        Err(not_a_draft("array"))
    }
}

/// What Go says about a value that is not a draft at all.
fn not_a_draft<E: de::Error>(kind: &str) -> E {
    E::custom(format!(
        "json: cannot unmarshal {kind} into Go value of type api.Draft"
    ))
}

/// What Go says about one field of the wrong type.
fn wrong_type<E: de::Error>(field: &str, kind: &str, want: &str) -> E {
    E::custom(format!(
        "json: cannot unmarshal {kind} into Go struct field Draft.{field} of type {want}"
    ))
}

/// A field that must be text.
fn text<E: de::Error>(field: &str, value: Value) -> Result<String, E> {
    match value {
        // A null sets no field, which for text is the empty one.
        Value::Null => Ok(String::new()),
        Value::String(text) => Ok(text),
        other => Err(wrong_type(field, json_kind(&other), "string")),
    }
}

/// A field that must be a list of text.
fn texts<E: de::Error>(field: &str, value: Value) -> Result<Vec<String>, E> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .into_iter()
            .enumerate()
            .map(|(at, item)| match item {
                Value::String(text) => Ok(text),
                // An item is named by its index, and without the words "struct
                // field": that is what Go says about a value inside a list,
                // because the list is not a struct.
                other => Err(E::custom(format!(
                    "json: cannot unmarshal {} into Draft.{field}.{at} of type string",
                    json_kind(&other)
                ))),
            })
            .collect(),
        other => Err(wrong_type(field, json_kind(&other), "[]string")),
    }
}

/// A field that must be a table of lists of text.
fn lists<E: de::Error>(field: &str, value: Value) -> Result<BTreeMap<String, Vec<String>>, E> {
    match value {
        Value::Null => Ok(BTreeMap::new()),
        Value::Object(entries) => {
            let mut out = BTreeMap::new();
            for (name, entry) in entries {
                let items = match entry {
                    Value::Null => Vec::new(),
                    Value::Array(items) => items
                        .into_iter()
                        .enumerate()
                        .map(|(at, item)| match item {
                            Value::String(text) => Ok(text),
                            other => Err(E::custom(format!(
                                "json: cannot unmarshal {} into Draft.{field}.{name}.{at} of type string",
                                json_kind(&other)
                            ))),
                        })
                        .collect::<Result<Vec<String>, E>>()?,
                    other => {
                        return Err(E::custom(format!(
                            "json: cannot unmarshal {} into Go struct field Draft.{field}.{name} of type []string",
                            json_kind(&other)
                        )));
                    }
                };
                out.insert(name, items);
            }
            Ok(out)
        }
        other => Err(wrong_type(field, json_kind(&other), "map[string][]string")),
    }
}

/// A field that must be a table of anything.
fn table<E: de::Error>(field: &str, value: Value) -> Result<Map<String, Value>, E> {
    match value {
        Value::Null => Ok(Map::new()),
        Value::Object(entries) => Ok(entries),
        other => Err(wrong_type(
            field,
            json_kind(&other),
            "map[string]interface {}",
        )),
    }
}

/// A field that must name a moment.
fn moment<E: de::Error>(field: &str, value: Value) -> Result<Option<Instant>, E> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => match instant(&text) {
            Ok(at) => Ok(Some(at)),
            // The sentence Go's `time.Parse` writes, which its JSON reader
            // passes on unwrapped: no "json: " and no field name.
            Err(message) => Err(E::custom(message)),
        },
        other => Err(wrong_type(field, json_kind(&other), "time.Time")),
    }
}

/// Reads an RFC 3339 timestamp the way Go reads `time.RFC3339`, or says what it
/// would have said.
///
/// A reader of its own rather than one more layout in [`kite_site::time`]: that
/// one answers "is this a moment", and this one has to answer "and if not, which
/// part of it", because its answer is sent to a client.
pub fn instant(value: &str) -> Result<Instant, String> {
    let bytes = value.as_bytes();
    let at = Reader {
        value,
        bytes,
        at: 0,
    };
    at.read().map_err(|why| why.sentence(value))
}

struct Reader<'a> {
    value: &'a str,
    bytes: &'a [u8],
    at: usize,
}

/// Why a timestamp could not be read, in the shape Go words it in.
enum Why<'a> {
    /// The text at this point is not the element the layout wants next.
    Not(&'a str, &'static str),
    /// The element was read, and the number in it is out of range.
    Out(&'static str),
    /// The timestamp ended and text followed.
    Extra(&'a str),
}

impl Why<'_> {
    fn sentence(&self, value: &str) -> String {
        match self {
            Why::Not(rest, element) => format!(
                "parsing time {value:?} as {RFC3339:?}: cannot parse {rest:?} as {element:?}"
            ),
            Why::Out(element) => format!("parsing time {value:?}: {element} out of range"),
            Why::Extra(rest) => format!("parsing time {value:?}: extra text: {rest:?}"),
        }
    }
}

impl<'a> Reader<'a> {
    /// The text from where the reader stands, which Go names in a refusal.
    fn rest(&self) -> &'a str {
        &self.value[self.at..]
    }

    /// The number `width` bytes wide at the reader, or why it is not one.
    fn number(&mut self, width: usize, element: &'static str) -> Result<i64, Why<'a>> {
        let end = self.at + width;
        let digits = self
            .bytes
            .get(self.at..end)
            .filter(|digits| digits.iter().all(u8::is_ascii_digit))
            .ok_or(Why::Not(self.rest(), element))?;
        let mut out = 0;
        for &digit in digits {
            out = out * 10 + i64::from(digit - b'0');
        }
        self.at = end;
        Ok(out)
    }

    /// The literal `again` at the reader.
    fn literal(&mut self, again: &'static str) -> Result<(), Why<'a>> {
        if self.bytes[self.at..].starts_with(again.as_bytes()) {
            self.at += again.len();
            Ok(())
        } else {
            Err(Why::Not(self.rest(), again))
        }
    }

    fn read(mut self) -> Result<Instant, Why<'a>> {
        let year = self.number(4, "2006")?;
        self.literal("-")?;
        let month = self.number(2, "01")?;
        if !(1..=12).contains(&month) {
            return Err(Why::Out("month"));
        }
        self.literal("-")?;
        let day = self.number(2, "02")?;
        // Go checks the day against this month's own length, so the thirtieth
        // of February is a refusal rather than the second of March.
        if day < 1 || day > days_in_month(year, month) {
            return Err(Why::Out("day"));
        }
        self.literal("T")?;
        let hour = self.number(2, "15")?;
        if hour > 23 {
            return Err(Why::Out("hour"));
        }
        self.literal(":")?;
        let minute = self.number(2, "04")?;
        if minute > 59 {
            return Err(Why::Out("minute"));
        }
        self.literal(":")?;
        let second = self.number(2, "05")?;
        if second > 59 {
            return Err(Why::Out("second"));
        }
        let nanos = self.fraction()?;
        // A timestamp says where the instant is: without a zone there is no one
        // answer, and Go refuses it rather than guessing the machine's.
        let offset = self.zone()?;
        if self.at < self.bytes.len() {
            return Err(Why::Extra(self.rest()));
        }
        let unix = kite_site::time::civil_at(year, month, day, hour, minute, second, offset);
        Ok(Instant { unix, nanos })
    }

    /// The optional fraction of a second, in nanoseconds.
    fn fraction(&mut self) -> Result<u32, Why<'a>> {
        if self.bytes.get(self.at) != Some(&b'.') {
            return Ok(0);
        }
        let start = self.at + 1;
        let mut end = start;
        while self.bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if end == start {
            return Err(Why::Not(self.rest(), ".999999999"));
        }
        // Nine digits are a nanosecond; anything finer is not a finer instant,
        // and Go stops reading at the ninth.
        let mut nanos: u32 = 0;
        for (written, &digit) in self.bytes[start..end].iter().take(9).enumerate() {
            let scale = 10u32.pow(8 - written as u32);
            nanos += u32::from(digit - b'0') * scale;
        }
        self.at = end;
        Ok(nanos)
    }

    /// `Z` or `±HH:MM`, as seconds east of UTC.
    fn zone(&mut self) -> Result<i64, Why<'a>> {
        let start = self.at;
        if self.bytes.get(self.at) == Some(&b'Z') {
            self.at += 1;
            return Ok(0);
        }
        // Go reads the sign, the hour and the minute as elements of their own,
        // and names the whole zone when any of them is missing.
        let refused = |reader: &Self| Why::Not(&reader.value[start..], "Z07:00");
        let sign = match self.bytes.get(self.at) {
            Some(&b'+') => 1,
            Some(&b'-') => -1,
            _ => return Err(refused(self)),
        };
        self.at += 1;
        let hour = self.number(2, "Z07:00").map_err(|_| refused(self))?;
        if self.bytes.get(self.at) != Some(&b':') {
            return Err(refused(self));
        }
        self.at += 1;
        let minute = self.number(2, "Z07:00").map_err(|_| refused(self))?;
        Ok(sign * (hour * 3600 + minute * 60))
    }
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        _ => 28,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft_of(body: &str) -> Result<Draft, String> {
        serde_json::from_str::<Draft>(body).map_err(|err| without_position(&err))
    }

    fn refused(body: &str) -> String {
        match draft_of(body) {
            Ok(draft) => panic!("{body} was read as {draft:?}"),
            Err(message) => message,
        }
    }

    #[test]
    fn a_whole_draft_is_read() {
        let draft = draft_of(
            r#"{"kind":"post","title":"A walk","slug":"a-walk","status":"draft",
                "body":"One.","meta":{"weight":2},"taxonomies":{"tags":["hills"]},
                "aliases":["/old"],"locale":"en","published_at":"2026-01-02T03:04:05Z"}"#,
        )
        .unwrap();
        assert_eq!(draft.kind, "post");
        assert_eq!(draft.title, "A walk");
        assert_eq!(draft.slug, "a-walk");
        assert_eq!(draft.body, "One.");
        assert_eq!(draft.meta["weight"], serde_json::json!(2));
        assert_eq!(draft.taxonomies["tags"], vec!["hills"]);
        assert_eq!(draft.aliases, vec!["/old"]);
        assert_eq!(draft.locale, "en");
        assert_eq!(
            draft.published_at,
            Some(Instant {
                unix: 1_767_323_045,
                nanos: 0
            })
        );
    }

    #[test]
    fn nothing_at_all_is_a_draft_with_nothing_in_it() {
        // Both of these are the zero draft on the Go side, which is why the
        // writer's own checks are what refuse them, not the reader's.
        assert_eq!(draft_of("{}").unwrap(), Draft::default());
        assert_eq!(draft_of("null").unwrap(), Draft::default());
        assert_eq!(
            draft_of(r#"{"kind":null,"meta":null,"taxonomies":null}"#).unwrap(),
            Draft::default()
        );
    }

    #[test]
    fn a_field_of_the_wrong_type_is_refused_the_way_go_refuses_it() {
        assert_eq!(
            refused(r#"{"kind":1}"#),
            r#"json: cannot unmarshal number into Go struct field Draft.kind of type string"#
        );
        assert_eq!(
            refused(r#"{"title":[]}"#),
            r#"json: cannot unmarshal array into Go struct field Draft.title of type string"#
        );
        assert_eq!(
            refused(r#"{"body":{}}"#),
            r#"json: cannot unmarshal object into Go struct field Draft.body of type string"#
        );
        assert_eq!(
            refused(r#"{"slug":true}"#),
            r#"json: cannot unmarshal bool into Go struct field Draft.slug of type string"#
        );
        assert_eq!(
            refused(r#"{"aliases":"a"}"#),
            r#"json: cannot unmarshal string into Go struct field Draft.aliases of type []string"#
        );
        // An item inside a list is named by its place, and without the words
        // "struct field": the list is not a struct.
        assert_eq!(
            refused(r#"{"aliases":[1]}"#),
            "json: cannot unmarshal number into Draft.aliases.0 of type string"
        );
        assert_eq!(
            refused(r#"{"taxonomies":"a"}"#),
            r#"json: cannot unmarshal string into Go struct field Draft.taxonomies of type map[string][]string"#
        );
        assert_eq!(
            refused(r#"{"taxonomies":{"tags":"a"}}"#),
            r#"json: cannot unmarshal string into Go struct field Draft.taxonomies.tags of type []string"#
        );
        assert_eq!(
            refused(r#"{"taxonomies":{"tags":[1]}}"#),
            "json: cannot unmarshal number into Draft.taxonomies.tags.0 of type string"
        );
        assert_eq!(
            refused(r#"{"meta":[1]}"#),
            r#"json: cannot unmarshal array into Go struct field Draft.meta of type map[string]interface {}"#
        );
        assert_eq!(
            refused(r#"{"published_at":123}"#),
            r#"json: cannot unmarshal number into Go struct field Draft.published_at of type time.Time"#
        );
    }

    #[test]
    fn a_field_nobody_knows_is_refused_by_name() {
        assert_eq!(refused(r#"{"nope":1}"#), r#"json: unknown field "nope""#);
        assert_eq!(
            refused(r#"{"kind":"post","nope":1}"#),
            r#"json: unknown field "nope""#
        );
    }

    #[test]
    fn a_value_that_is_not_a_draft_at_all_is_refused_whole() {
        assert_eq!(
            refused("[]"),
            "json: cannot unmarshal array into Go value of type api.Draft"
        );
        assert_eq!(
            refused("5"),
            "json: cannot unmarshal number into Go value of type api.Draft"
        );
        assert_eq!(
            refused(r#""a""#),
            "json: cannot unmarshal string into Go value of type api.Draft"
        );
    }

    #[test]
    fn the_first_fault_in_the_order_it_was_written_is_the_one_reported() {
        // Read in order, not sorted: `title` comes first here, and `kind`
        // comes first here.
        assert_eq!(
            refused(r#"{"title":[],"kind":1}"#),
            "json: cannot unmarshal array into Go struct field Draft.title of type string"
        );
        assert_eq!(
            refused(r#"{"kind":1,"title":[]}"#),
            "json: cannot unmarshal number into Go struct field Draft.kind of type string"
        );
        // And a field nobody knows is refused where it stands, so a bad value
        // before it wins.
        assert_eq!(
            refused(r#"{"kind":1,"nope":1}"#),
            "json: cannot unmarshal number into Go struct field Draft.kind of type string"
        );
        assert_eq!(
            refused(r#"{"kind":"post","nope":1,"title":[]}"#),
            r#"json: unknown field "nope""#
        );
    }

    #[test]
    fn a_moment_is_read_the_way_go_reads_one() {
        assert_eq!(
            instant("2026-01-02T03:04:05Z"),
            Ok(Instant {
                unix: 1_767_323_045,
                nanos: 0
            })
        );
        // A zone moves the instant, and an hour more than a day ahead is a
        // zone Go accepts rather than one it refuses.
        assert_eq!(
            instant("2026-01-02T03:04:05+24:00"),
            Ok(Instant {
                unix: 1_767_236_645,
                nanos: 0
            })
        );
        assert_eq!(
            instant("2026-01-02T03:04:05-05:00"),
            Ok(Instant {
                unix: 1_767_323_045 + 5 * 3600,
                nanos: 0
            })
        );
        // Past nine digits a fraction is not an instant any finer, as on the
        // Go side, which stops reading at the ninth.
        assert_eq!(
            instant("2026-01-02T03:04:05.1234567890123Z"),
            Ok(Instant {
                unix: 1_767_323_045,
                nanos: 123_456_789
            })
        );
        assert_eq!(
            instant("2026-01-02T03:04:05.5Z").unwrap().nanos,
            500_000_000
        );
        // A year before 1970 is an instant like any other.
        assert_eq!(
            instant("0000-01-02T03:04:05Z").unwrap().unix,
            -62_167_121_755
        );
        assert_eq!(
            instant("9999-12-31T23:59:59Z").unwrap().unix,
            253_402_300_799
        );
    }

    #[test]
    fn what_go_would_refuse_is_refused_in_its_own_words() {
        for (value, message) in [
            (
                "",
                r#"parsing time "" as "2006-01-02T15:04:05Z07:00": cannot parse "" as "2006""#,
            ),
            (
                "x",
                r#"parsing time "x" as "2006-01-02T15:04:05Z07:00": cannot parse "x" as "2006""#,
            ),
            (
                "2026-01-02",
                r#"parsing time "2026-01-02" as "2006-01-02T15:04:05Z07:00": cannot parse "" as "T""#,
            ),
            (
                "2026-01-02T03:04:05",
                r#"parsing time "2026-01-02T03:04:05" as "2006-01-02T15:04:05Z07:00": cannot parse "" as "Z07:00""#,
            ),
            (
                "2026-01-02T03:04:05+11",
                r#"parsing time "2026-01-02T03:04:05+11" as "2006-01-02T15:04:05Z07:00": cannot parse "+11" as "Z07:00""#,
            ),
            (
                "2026-01-02T03:04:05+1100",
                r#"parsing time "2026-01-02T03:04:05+1100" as "2006-01-02T15:04:05Z07:00": cannot parse "+1100" as "Z07:00""#,
            ),
            (
                "2026-1-02T03:04:05Z",
                r#"parsing time "2026-1-02T03:04:05Z" as "2006-01-02T15:04:05Z07:00": cannot parse "1-02T03:04:05Z" as "01""#,
            ),
            (
                "12345-01-02T03:04:05Z",
                r#"parsing time "12345-01-02T03:04:05Z" as "2006-01-02T15:04:05Z07:00": cannot parse "5-01-02T03:04:05Z" as "-""#,
            ),
            (
                "-026-01-02T03:04:05Z",
                r#"parsing time "-026-01-02T03:04:05Z" as "2006-01-02T15:04:05Z07:00": cannot parse "-026-01-02T03:04:05Z" as "2006""#,
            ),
            (
                "2026-13-01T00:00:00Z",
                r#"parsing time "2026-13-01T00:00:00Z": month out of range"#,
            ),
            (
                "2026-02-30T00:00:00Z",
                r#"parsing time "2026-02-30T00:00:00Z": day out of range"#,
            ),
            (
                "2026-01-32T03:04:05Z",
                r#"parsing time "2026-01-32T03:04:05Z": day out of range"#,
            ),
            (
                "2026-01-02T24:00:00Z",
                r#"parsing time "2026-01-02T24:00:00Z": hour out of range"#,
            ),
            (
                "2026-01-02T03:60:05Z",
                r#"parsing time "2026-01-02T03:60:05Z": minute out of range"#,
            ),
            (
                "2026-01-02T03:04:60Z",
                r#"parsing time "2026-01-02T03:04:60Z": second out of range"#,
            ),
            (
                "2026-01-02T03:04:05Zx",
                r#"parsing time "2026-01-02T03:04:05Zx": extra text: "x""#,
            ),
            (
                "2026-01-02T03:04:05z",
                r#"parsing time "2026-01-02T03:04:05z" as "2006-01-02T15:04:05Z07:00": cannot parse "z" as "Z07:00""#,
            ),
        ] {
            assert_eq!(instant(value).unwrap_err(), message, "{value}");
        }
    }

    async fn read_of(body: &str) -> Result<Draft, Refusal> {
        read(Body::from(body.to_owned())).await
    }

    #[tokio::test]
    async fn an_empty_body_is_refused_before_anything_else_is_said() {
        // Go's decoder reaches an end of file first, so that is the whole of
        // the sentence, even for a body of spaces.
        for body in ["", "   \n\t"] {
            assert_eq!(
                read_of(body).await.unwrap_err(),
                (StatusCode::BAD_REQUEST, "malformed body: EOF".to_owned())
            );
        }
    }

    #[tokio::test]
    async fn a_second_document_is_refused_whatever_it_is() {
        // A document, then anything at all: whitespace is not a second one.
        assert!(read_of(r#"{"kind":"post"} "#).await.is_ok());
        for body in [
            r#"{"kind":"post"}{"kind":"post"}"#,
            r#"{"kind":"post"}x"#,
            r#"{"kind":"post"}5"#,
        ] {
            assert_eq!(
                read_of(body).await.unwrap_err(),
                (
                    StatusCode::BAD_REQUEST,
                    "the body carries more than one document".to_owned()
                ),
                "{body}"
            );
        }
    }

    #[tokio::test]
    async fn a_body_that_is_too_large_is_refused_as_a_size() {
        let body = format!(r#"{{"body":"{}"}}"#, "a".repeat(MAX_BODY));
        assert_eq!(
            read_of(&body).await.unwrap_err(),
            (
                StatusCode::PAYLOAD_TOO_LARGE,
                "the body is too large".to_owned()
            )
        );
    }

    #[tokio::test]
    async fn a_fault_inside_the_json_is_refused_with_its_position_left_out() {
        // The sentence is what a client can act on; where in the line the
        // reader stopped is not, and the Go side does not say either.
        let (status, message) = read_of(r#"{"kind":"post"#).await.unwrap_err();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(!message.contains("line 1"), "{message}");
        assert!(message.starts_with("malformed body: "), "{message}");
    }
}
