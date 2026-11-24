//! The query a listing asks for, read the way `internal/api/query.go` reads it.
//!
//! Every parameter is named here before any is looked at, because a misspelled
//! one has to be refused: `?stat=draft` that is quietly ignored answers a page
//! that looks right and is not, and the client has no way to tell.
//!
//! A cursor travels as an opaque string on purpose. It carries one value per
//! sort key, so it continues an ordering rather than counting rows: paging by
//! offset over a set that is being edited both repeats and skips items, and a
//! public API cannot take that back once a client depends on it.

use std::collections::BTreeMap;
use std::fmt;

use crate::wire;

/// A parameter a request got wrong, named so the answer can point at it.
#[derive(Debug)]
pub struct Bad {
    pub field: String,
    pub message: String,
}

impl Bad {
    fn new(field: &str, message: impl Into<String>) -> Self {
        Self {
            field: field.to_owned(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Bad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

/// A query the reader refuses to answer, in the Go reader's own words.
///
/// It is a client error rather than a malfunction: the reader declines queries
/// it cannot satisfy instead of loading everything and filtering afterwards, so
/// this is a contract being enforced.
#[derive(Debug)]
pub struct Unsupported(pub String);

/// One parameter a listing request may carry.
const PARAMS: &[&str] = &[
    "kind",
    "status",
    "locale",
    "id",
    "term",
    "term_all",
    "published_from",
    "published_to",
    "updated_from",
    "updated_to",
    "q",
    "include_deleted",
    "deleted_only",
    "sort",
    "cursor",
    "limit",
    "count",
];

/// The fields an ordering may name. `internal/content` decides this list, and
/// an unknown field is a refusal rather than a silent default.
const SORT_FIELDS: &[&str] = &[
    "published_at",
    "updated_at",
    "created_at",
    "title",
    "slug",
    "id",
];

/// The statuses an item may be in.
const STATUSES: &[&str] = &["draft", "scheduled", "published", "archived"];

/// What a listing request asks for: the query, and whether it also wants a
/// total, which is a second query over the whole set.
#[derive(Debug)]
pub struct Listing {
    pub query: Query,
    pub count: bool,
}

/// An inclusive window of time. A missing bound is open.
#[derive(Debug, Default, Clone, Copy)]
pub struct Range {
    pub from: Option<i64>,
    pub to: Option<i64>,
}

/// One level of an ordering.
#[derive(Debug, Clone, PartialEq)]
pub struct SortKey {
    pub field: String,
    pub desc: bool,
}

/// A specification of what to list.
#[derive(Debug, Default)]
pub struct Query {
    pub kinds: Vec<String>,
    pub statuses: Vec<String>,
    pub locales: Vec<String>,
    pub ids: Vec<String>,
    pub terms_any: BTreeMap<String, Vec<String>>,
    pub terms_all: BTreeMap<String, Vec<String>>,
    pub published: Option<Range>,
    pub updated: Option<Range>,
    pub text: String,
    pub include_deleted: bool,
    pub deleted_only: bool,
    pub sort: Vec<SortKey>,
    /// Already decoded, because a cursor that cannot be read is a 400 about the
    /// parameter rather than an opaque failure from inside the reader.
    pub cursor: Option<Cursor>,
    /// Zero means the caller did not ask; [`Query::normalize`] settles it.
    pub limit: usize,
}

/// One page of results and the cursor that continues it.
#[derive(Debug)]
pub struct Page {
    pub rows: Vec<crate::db::Row>,
    pub terms: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub next_cursor: String,
    pub has_more: bool,
}

impl Query {
    /// Fills in defaults and clamps the limit, or refuses what cannot be
    /// answered.
    pub fn normalize(&mut self) -> Result<(), Unsupported> {
        if self.sort.is_empty() {
            self.sort = vec![
                SortKey {
                    field: "published_at".to_owned(),
                    desc: true,
                },
                SortKey {
                    field: "id".to_owned(),
                    desc: true,
                },
            ];
        }
        for key in &self.sort {
            if !SORT_FIELDS.contains(&key.field.as_str()) {
                return Err(Unsupported(format!(
                    "content: unsupported query: unknown sort field {:?}",
                    key.field
                )));
            }
        }
        // A total ordering is what makes cursor paging stable, so the id is
        // always the last key, in the direction of the one before it.
        if !self.sort.iter().any(|key| key.field == "id") {
            let desc = self.sort.last().is_some_and(|key| key.desc);
            self.sort.push(SortKey {
                field: "id".to_owned(),
                desc,
            });
        }
        self.limit = match self.limit {
            0 => 50,
            asked if asked > 500 => 500,
            asked => asked,
        };
        for status in &self.statuses {
            if !STATUSES.contains(&status.as_str()) {
                return Err(Unsupported(format!(
                    "content: unsupported query: unknown status {:?}",
                    status
                )));
            }
        }
        Ok(())
    }
}

/// Reads a listing request, refusing parameters it does not know.
pub fn parse(raw: &str) -> Result<Listing, Bad> {
    let pairs = pairs(raw);

    for (name, _) in &pairs {
        if !PARAMS.contains(&name.as_str()) {
            return Err(Bad::new(name, "unknown parameter"));
        }
    }

    let values = |name: &str| -> Vec<String> {
        pairs
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .collect()
    };
    let value = |name: &str| -> String { values(name).into_iter().next().unwrap_or_default() };

    let mut query = Query {
        kinds: values("kind"),
        locales: values("locale"),
        ids: values("id"),
        ..Query::default()
    };

    for status in values("status") {
        if !STATUSES.contains(&status.as_str()) {
            return Err(Bad::new("status", format!("unknown status {status:?}")));
        }
        query.statuses.push(status);
    }

    query.terms_any = terms(&values("term"), "term")?;
    query.terms_all = terms(&values("term_all"), "term_all")?;

    query.published = window(&value, "published")?;
    query.updated = window(&value, "updated")?;
    query.text = value("q").trim().to_owned();

    if let Some(raw) = non_empty(value("include_deleted")) {
        query.include_deleted =
            boolean(&raw).ok_or_else(|| Bad::new("include_deleted", "expected true or false"))?;
    }
    if let Some(raw) = non_empty(value("deleted_only")) {
        query.deleted_only =
            boolean(&raw).ok_or_else(|| Bad::new("deleted_only", "expected true or false"))?;
    }

    query.sort = sort(&value("sort"))?;

    if let Some(raw) = non_empty(value("cursor")) {
        query.cursor =
            Some(Cursor::decode(&raw).ok_or_else(|| Bad::new("cursor", "malformed cursor"))?);
    }

    if let Some(raw) = non_empty(value("limit")) {
        let limit: i64 = raw
            .parse()
            .map_err(|_| Bad::new("limit", "expected a positive integer"))?;
        if limit < 1 {
            return Err(Bad::new("limit", "expected a positive integer"));
        }
        query.limit = limit as usize;
    }

    // Counting is opt-in, and a value that is not a boolean is not a request
    // to count: the Go side reads it the same way, which is to say quietly.
    let count = boolean(&value("count")).unwrap_or(false);

    Ok(Listing { query, count })
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

/// The request's parameters, decoded, in the order they arrived.
///
/// A pair whose escape is malformed is dropped rather than failing the whole
/// request, which is what `net/url` does when the query is read through
/// `r.URL.Query()`.
fn pairs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        if let (Some(key), Some(value)) = (unescape(key), unescape(value)) {
            out.push((key, value));
        }
    }
    out
}

/// Percent-decodes one component, `+` meaning a space.
fn unescape(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            b'%' => {
                let hex = bytes.get(at + 1..at + 3)?;
                let byte = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
                out.push(byte);
                at += 3;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Repeated `taxonomy:term` parameters, grouped by taxonomy.
fn terms(values: &[String], field: &str) -> Result<BTreeMap<String, Vec<String>>, Bad> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for raw in values {
        let Some((taxonomy, term)) = raw.split_once(':') else {
            return Err(Bad::new(
                field,
                format!("expected taxonomy:term, got {raw:?}"),
            ));
        };
        if taxonomy.is_empty() || term.is_empty() {
            return Err(Bad::new(
                field,
                format!("expected taxonomy:term, got {raw:?}"),
            ));
        }
        out.entry(taxonomy.to_owned())
            .or_default()
            .push(term.to_owned());
    }
    Ok(out)
}

/// Reads `<name>_from` and `<name>_to` as RFC 3339 instants.
fn window(value: &dyn Fn(&str) -> String, name: &str) -> Result<Option<Range>, Bad> {
    let from = instant(value, &format!("{name}_from"))?;
    let to = instant(value, &format!("{name}_to"))?;
    if from.is_none() && to.is_none() {
        return Ok(None);
    }
    Ok(Some(Range { from, to }))
}

fn instant(value: &dyn Fn(&str) -> String, field: &str) -> Result<Option<i64>, Bad> {
    let raw = value(field);
    if raw.is_empty() {
        return Ok(None);
    }
    kite_site::time::rfc3339(&raw)
        .map(Some)
        .ok_or_else(|| Bad::new(field, "expected an RFC 3339 timestamp"))
}

/// Reads a comma separated ordering, where a leading `-` means descending.
///
/// Unknown fields are left to [`Query::normalize`], so that the list of
/// sortable fields lives in one place.
fn sort(raw: &str) -> Result<Vec<SortKey>, Bad> {
    let mut keys = Vec::new();
    if raw.is_empty() {
        // No ordering asked for, which is not the same as an empty one.
        return Ok(keys);
    }
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err(Bad::new("sort", "empty sort key"));
        }
        match trimmed.strip_prefix('-') {
            Some(field) => keys.push(SortKey {
                field: field.to_owned(),
                desc: true,
            }),
            None => keys.push(SortKey {
                field: trimmed.to_owned(),
                desc: false,
            }),
        }
    }
    Ok(keys)
}

/// The spellings Go's `strconv.ParseBool` accepts, and no others.
fn boolean(raw: &str) -> Option<bool> {
    match raw {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Some(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" => Some(false),
        _ => None,
    }
}

/// A position in a result set: one value per sort key.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    pub values: Vec<String>,
}

impl Cursor {
    /// Renders the position as the opaque, URL-safe string a client echoes back.
    pub fn encode(&self) -> String {
        #[derive(serde::Serialize)]
        struct Wire<'a> {
            v: &'a [String],
        }
        let json =
            serde_json::to_vec(&Wire { v: &self.values }).expect("a list of strings serializes");
        base64url(&wire::go_escape(&json))
    }

    /// Reads a position this API or the Go one produced.
    pub fn decode(raw: &str) -> Option<Self> {
        let bytes = base64url_decode(raw)?;
        let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let object = json.as_object()?;
        let mut values = Vec::new();
        match object.get("v") {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::Array(items)) => {
                for item in items {
                    values.push(item.as_str()?.to_owned());
                }
            }
            Some(_) => return None,
        }
        Some(Self { values })
    }
}

/// base64, URL alphabet, no padding: what `base64.RawURLEncoding` writes.
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for at in 0..4 {
            if at <= chunk.len() {
                let index = (n >> (18 - 6 * at)) & 0x3f;
                out.push(ALPHABET[index as usize] as char);
            }
        }
    }
    out
}

fn base64url_decode(raw: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len() / 4 * 3);
    let mut accumulator: u32 = 0;
    let mut bits = 0;
    for byte in raw.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            // Padding is not part of the raw alphabet, and anything else is a
            // cursor this API did not write.
            _ => return None,
        };
        accumulator = (accumulator << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
            accumulator &= (1 << bits) - 1;
        }
    }
    // A trailing group of six bits cannot encode a byte, and Go refuses it too.
    if bits >= 6 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asking(raw: &str) -> Query {
        parse(raw).expect("parses").query
    }

    #[test]
    fn a_misspelled_parameter_is_refused_rather_than_ignored() {
        let bad = parse("stat=draft").expect_err("refuses");
        assert_eq!(bad.field, "stat");
        assert_eq!(bad.message, "unknown parameter");
    }

    #[test]
    fn the_default_ordering_is_newest_first_with_the_id_after_it() {
        let mut query = asking("");
        query.normalize().expect("normalizes");
        assert_eq!(
            query.sort,
            vec![
                SortKey {
                    field: "published_at".to_owned(),
                    desc: true
                },
                SortKey {
                    field: "id".to_owned(),
                    desc: true
                },
            ]
        );
        assert_eq!(query.limit, 50);
    }

    #[test]
    fn the_id_joins_the_ordering_in_the_direction_of_the_last_key() {
        let mut query = asking("sort=title,-updated_at");
        query.normalize().expect("normalizes");
        assert_eq!(query.sort[2].field, "id");
        assert!(query.sort[2].desc);
    }

    #[test]
    fn a_limit_is_clamped_and_defaulted() {
        let mut query = asking("limit=9000");
        query.normalize().expect("normalizes");
        assert_eq!(query.limit, 500);
        assert_eq!(asking("limit=7").limit, 7);
        assert_eq!(parse("limit=0").expect_err("refuses").field, "limit");
    }

    #[test]
    fn an_unknown_sort_field_is_a_refusal_not_a_default() {
        let mut query = asking("sort=body");
        let err = query.normalize().expect_err("refuses");
        assert_eq!(
            err.0,
            "content: unsupported query: unknown sort field \"body\""
        );
    }

    #[test]
    fn a_term_is_read_as_taxonomy_and_term() {
        let query = asking("term=categories:Rust&term=categories:Go&term_all=tags:web");
        assert_eq!(
            query.terms_any["categories"],
            vec!["Rust".to_owned(), "Go".to_owned()]
        );
        assert_eq!(query.terms_all["tags"], vec!["web".to_owned()]);
        assert_eq!(
            parse("term=rust").expect_err("refuses").message,
            "expected taxonomy:term, got \"rust\""
        );
    }

    #[test]
    fn a_boolean_is_one_of_the_spellings_go_accepts() {
        assert!(asking("include_deleted=TRUE").include_deleted);
        assert!(!asking("deleted_only=f").deleted_only);
        assert_eq!(
            parse("include_deleted=yes").expect_err("refuses").field,
            "include_deleted"
        );
    }

    #[test]
    fn a_cursor_survives_a_trip_through_the_url() {
        let cursor = Cursor {
            values: vec!["1795519526".to_owned(), "a b<c".to_owned()],
        };
        let encoded = cursor.encode();
        assert!(!encoded.contains(['+', '/', '=']));
        assert_eq!(Cursor::decode(&encoded), Some(cursor));
    }

    #[test]
    fn a_cursor_from_the_go_side_reads_back() {
        // `{"v":["x"]}` in raw URL base64, which is what the Go encoder writes.
        assert_eq!(
            Cursor::decode("eyJ2IjpbIngiXX0"),
            Some(Cursor {
                values: vec!["x".to_owned()]
            })
        );
        assert_eq!(Cursor::decode("@@@"), None);
        assert_eq!(Cursor::decode("eyJ2Ijo1fQ"), None);
    }

    #[test]
    fn a_time_parameter_must_say_which_instant_it_means() {
        let query = asking("published_from=2026-01-02T03%3A04%3A05Z");
        assert_eq!(query.published.expect("a window").from, Some(1_767_323_045));
        assert_eq!(
            parse("published_from=2026-01-02")
                .expect_err("refuses")
                .field,
            "published_from"
        );
    }

    #[test]
    fn a_query_string_is_percent_decoded_the_way_a_browser_sends_it() {
        assert_eq!(asking("q=a+b%20c").text, "a b c");
        assert_eq!(asking("q=%E4%B8%AD%E6%96%87").text, "中文");
    }
}
