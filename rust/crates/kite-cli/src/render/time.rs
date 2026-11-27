//! Dates as a theme writes them.
//!
//! A theme's language pack gives a date's shape in Go's reference layout --
//! `Jan 2`, `January 2, 2006` -- because the Go side compiles those layouts and
//! a translation of every language pack's dates would be a second contract.
//! Reading the layout is cheaper than translating it, and it keeps a site's own
//! `i18n/` files working as written.
//!
//! The reference time's fields are the whole language: a token is a field, and
//! anything else is copied through.

use chrono::{DateTime, Datelike, TimeZone, Utc};

/// A moment, in the one zone a site's dates are written in.
pub type Instant = DateTime<Utc>;

/// The instant a timestamp names, to whole seconds.
pub fn instant(unix: i64) -> Instant {
    Utc.timestamp_opt(unix, 0)
        .single()
        // A timestamp no calendar can hold is the file's problem, not the
        // page's: it reads as the start of the epoch rather than failing a
        // build over a date nobody would ever see.
        .unwrap_or_else(|| Utc.timestamp_opt(0, 0).unwrap())
}

/// The year an instant falls in.
pub fn year(at: &Instant) -> i32 {
    at.year()
}

/// A moment as Go writes one into JSON: RFC 3339, in UTC.
pub fn rfc3339(unix: i64) -> String {
    instant(unix).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

/// One of a page's dates, in every shape a theme asks for.
#[derive(serde::Serialize)]
pub struct Date {
    /// `2026-01-02`: the shape a `<time datetime>` carries.
    pub iso: String,
    /// The listing's shape, from `date.short` in the language pack.
    pub short: String,
    /// The page's own shape, from `date.long`.
    pub long: String,
    pub year: i32,
    /// Whether the year is not the one the site was last built in.
    pub show_year: bool,
}

/// `at` written in Go's reference layout `layout`.
pub fn format(at: &Instant, layout: &str) -> String {
    let shape = shape(layout);
    if shape.is_empty() {
        return String::new();
    }
    at.format(&shape).to_string()
}

/// The fields of the reference time, longest first: `2006` is a token and so is
/// `06`, and the wrong order would read the second before the first.
const TOKENS: &[(&str, &str)] = &[
    ("January", "%B"),
    ("Monday", "%A"),
    ("Z07:00", "%:z"),
    ("2006", "%Y"),
    ("-07:00", "%:z"),
    ("-0700", "%z"),
    ("Jan", "%b"),
    ("Mon", "%a"),
    ("MST", "%Z"),
    ("pm", "%P"),
    ("PM", "%p"),
    ("15", "%H"),
    ("_2", "%e"),
    ("03", "%I"),
    ("04", "%M"),
    ("05", "%S"),
    ("06", "%y"),
    ("01", "%m"),
    ("02", "%d"),
    ("1", "%-m"),
    ("2", "%-d"),
    ("3", "%-I"),
    ("4", "%-M"),
    ("5", "%-S"),
];

/// A Go layout read as a strftime shape.
fn shape(layout: &str) -> String {
    let mut out = String::new();
    let mut rest = layout;
    while let Some(first) = rest.chars().next() {
        match TOKENS
            .iter()
            .find(|(token, _)| rest.len() >= token.len() && rest.starts_with(token))
        {
            Some((token, field)) => {
                out.push_str(field);
                rest = &rest[token.len()..];
            }
            None => {
                // A copied character is a literal, including the one character
                // strftime would otherwise read as a field: `%` doubles.
                if first == '%' {
                    out.push('%');
                }
                out.push(first);
                rest = &rest[first.len_utf8()..];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-01-02T03:04:05Z, a Friday.
    const AT: i64 = 1_767_323_045;

    #[test]
    fn the_layouts_a_language_pack_carries_are_read() {
        assert_eq!(format(&instant(AT), "Jan 2"), "Jan 2");
        assert_eq!(format(&instant(AT), "January 2, 2006"), "January 2, 2026");
        assert_eq!(format(&instant(AT), "2006-01-02"), "2026-01-02");
        assert_eq!(format(&instant(AT), "2006"), "2026");
        assert_eq!(format(&instant(AT), "15:04:05"), "03:04:05");
        assert_eq!(
            format(&instant(AT), "Monday, 2 Jan 2006"),
            "Friday, 2 Jan 2026"
        );
    }

    #[test]
    fn a_field_is_read_before_the_shorter_field_inside_it() {
        // `2006` before `06`, `January` before `Jan`, `02` before `2`.
        assert_eq!(format(&instant(AT), "2006-01"), "2026-01");
        assert_eq!(format(&instant(AT), "January"), "January");
        assert_eq!(format(&instant(AT), "2 January"), "2 January");
    }

    #[test]
    fn text_that_is_not_a_field_is_copied_as_it_stands() {
        assert_eq!(
            format(&instant(AT), "on Jan 2 at 03:04"),
            "on Jan 2 at 03:04"
        );
        assert_eq!(format(&instant(AT), "100%"), "100%");
        assert_eq!(format(&instant(AT), ""), "");
    }
}
