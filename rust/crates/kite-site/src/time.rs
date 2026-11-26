//! The timestamps a source file may carry, read the way Go reads them.
//!
//! `timeFormats` on the Go side is a fixed list tried in order, and the first
//! one that consumes the whole string wins. This is that list, written as five
//! readers instead of a format language, because the list is closed: a new
//! spelling means a new function on both sides, which is exactly the review a
//! silent widening should get.
//!
//! Instants come back as Unix seconds, the unit the index stores and the unit
//! this crate prints. Formatting is therefore never compared, only the instant.

/// Reads any of the layouts Kite accepts, or returns `None`.
pub fn parse(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let (year, month, day, rest) = date(b)?;
    if rest.is_empty() {
        return civil(year, month, day, 0, 0, 0, 0);
    }
    match rest[0] {
        b'T' => {
            let (h, m, s, rest) = hms(&rest[1..], true)?;
            // RFC3339 says where the instant is; without a zone the reading is
            // the plain layout, which Go also accepts here.
            if rest.is_empty() {
                return civil(year, month, day, h, m, s, 0);
            }
            let offset = zone(rest)?;
            civil(year, month, day, h, m, s, offset)
        }
        b' ' => {
            // Go tries `15:04:05` before `15:04`; reading the seconds when they
            // are there covers both, because the shorter layout leaves none.
            let (h, m, s, rest) = hms(&rest[1..], true)?;
            if rest.is_empty() {
                civil(year, month, day, h, m, s, 0)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Reads an RFC 3339 timestamp, the one shape an API parameter may name an
/// instant in, or returns `None`.
///
/// Stricter than [`parse`] on purpose: a date alone names no instant, and Go's
/// `time.Parse(time.RFC3339, …)` refuses it. The two functions are separate so a
/// widening of what a source file may say cannot widen what a query may ask.
pub fn rfc3339(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let (year, month, day, rest) = date(b)?;
    let rest = rest.strip_prefix(b"T")?;
    // The layout has seconds in it: `HH:MM:SS`, then an optional fraction.
    if rest.len() < 8 || rest[2] != b':' || rest[5] != b':' {
        return None;
    }
    let (h, m, s, rest) = hms(rest, true)?;
    // And it says where the instant is: without a zone there is no one answer.
    civil(year, month, day, h, m, s, zone(rest)?)
}

/// Consumes `YYYY-MM-DD`.
fn date(b: &[u8]) -> Option<(i64, i64, i64, &[u8])> {
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let year = digits(&b[0..4])?;
    let month = digits(&b[5..7])?;
    let day = digits(&b[8..10])?;
    Some((year, month, day, &b[10..]))
}

/// Consumes `HH:MM`, and `:SS` plus any fraction when allowed, returning the
/// fraction truncated to the second.
fn hms(b: &[u8], seconds_allowed: bool) -> Option<(i64, i64, i64, &[u8])> {
    if b.len() < 5 || b[2] != b':' {
        return None;
    }
    let hour = digits(&b[0..2])?;
    let minute = digits(&b[3..5])?;
    let mut rest = &b[5..];
    let mut second = 0;
    if seconds_allowed && rest.len() >= 3 && rest[0] == b':' {
        second = digits(&rest[1..3])?;
        rest = &rest[3..];
        if rest.len() >= 2 && rest[0] == b'.' {
            let mut taken = 1;
            while taken < rest.len() && rest[taken].is_ascii_digit() {
                taken += 1;
            }
            if taken == 1 || taken > 10 {
                return None;
            }
            rest = &rest[taken..];
        }
    }
    Some((hour, minute, second, rest))
}

/// Consumes `Z` or `±HH:MM`, returning seconds east of UTC.
fn zone(b: &[u8]) -> Option<i64> {
    if b == b"Z" {
        return Some(0);
    }
    let [sign @ (b'+' | b'-'), rest @ ..] = b else {
        return None;
    };
    if rest.len() != 5 || rest[2] != b':' {
        return None;
    }
    let hour = digits(&rest[0..2])?;
    let minute = digits(&rest[3..5])?;
    let offset = hour * 3600 + minute * 60;
    Some(if *sign == b'-' { -offset } else { offset })
}

fn digits(b: &[u8]) -> Option<i64> {
    let mut out = 0;
    for &c in b {
        if !c.is_ascii_digit() {
            return None;
        }
        out = out * 10 + i64::from(c - b'0');
    }
    Some(out)
}

/// The text a bare scalar would have if the Go side read it back as a time and
/// wrote it out again: yaml.v3's timestamp resolution, then RFC 3339 formatting.
///
/// This exists for one decision: the Go side keeps a field the file wrote as a
/// time as a time, and a draft that sends the same text back gets the bare
/// scalar rather than a quoted string. Comparing the text with this function's
/// answer is how both sides decide "the same text, unchanged".
///
/// yaml.v3 tries four layouts and the first that consumes the whole string wins;
/// a date alone, an unpadded month, and a space instead of a `T` all resolve,
/// while anything that does not spell the instant it names -- trailing zeros in
/// the fraction, say -- does not match the text a client would send and is left
/// as the string it was.
pub fn yaml_timestamp(text: &str) -> Option<String> {
    let b = text.as_bytes();
    if b.len() < 8 || b[4] != b'-' {
        return None;
    }
    let (month, at) = short_digits(b, 5)?;
    if b.get(at) != Some(&b'-') {
        return None;
    }
    let (day, at) = short_digits(b, at + 1)?;
    let year = digits(&b[0..4])?;

    if at == b.len() {
        civil(year, month, day, 0, 0, 0, 0)?;
        return Some(date_text((year, month, day), (0, 0, 0), 0, ""));
    }

    // A `T` says where the instant is; a space is the layout that does not, so
    // a zone after one is text the Go side would refuse to parse.
    let wants_zone = match b[at] {
        b'T' | b't' => true,
        b' ' => false,
        _ => return None,
    };

    let (hour, at) = short_digits(b, at + 1)?;
    if b.get(at) != Some(&b':') {
        return None;
    }
    let (minute, at) = short_digits(b, at + 1)?;
    if b.get(at) != Some(&b':') {
        return None;
    }
    let (second, mut at) = short_digits(b, at + 1)?;

    // Go's layout drops the dot and the zeros when the fraction is zero, so the
    // text that matches is the text with those zeros gone.
    let mut places = "";
    if b.get(at) == Some(&b'.') {
        let start = at + 1;
        let mut end = start;
        while b.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if end == start {
            return None;
        }
        places = &text[start..end.min(start + 9)];
        at = end;
    }

    let offset = if wants_zone {
        zone(&b[at..])?
    } else {
        if at != b.len() {
            return None;
        }
        0
    };
    civil(year, month, day, hour, minute, second, offset)?;
    Some(date_text(
        (year, month, day),
        (hour, minute, second),
        offset,
        places,
    ))
}

/// Two digits at most, and at least one: `2006-1-2` is a date Go's layouts
/// accept, so the reading cannot demand the padding the file usually has.
fn short_digits(b: &[u8], at: usize) -> Option<(i64, usize)> {
    let mut taken = 0;
    let mut value = 0;
    while taken < 2 && at + taken < b.len() && b[at + taken].is_ascii_digit() {
        value = value * 10 + i64::from(b[at + taken] - b'0');
        taken += 1;
    }
    (taken > 0).then_some((value, at + taken))
}

/// One timestamp as Go's RFC 3339 layout writes it: padded, the fraction with
/// its trailing zeros dropped, and `Z` for a zero offset.
fn date_text(date: (i64, i64, i64), clock: (i64, i64, i64), offset: i64, fraction: &str) -> String {
    let (year, month, day) = date;
    let (hour, minute, second) = clock;
    let mut out = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
    let places = fraction.trim_end_matches('0');
    if !places.is_empty() {
        out.push('.');
        out.push_str(places);
    }
    if offset == 0 {
        out.push('Z');
    } else {
        let (sign, offset) = if offset < 0 {
            ('-', -offset)
        } else {
            ('+', offset)
        };
        out.push_str(&format!(
            "{sign}{:02}:{:02}",
            offset / 3600,
            offset % 3600 / 60
        ));
    }
    out
}

/// The instant a civil date and a time of day denote, `offset` seconds east of
/// UTC apart, in Unix seconds.
///
/// Fields are not checked: a reader that has to say which part of a timestamp is
/// wrong does its own checking and then asks for the instant. [`civil`] is the
/// same arithmetic with the checking in front of it, for callers that have none.
pub fn civil_at(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    offset: i64,
) -> i64 {
    days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset
}

/// The instant `offset` seconds east of UTC denotes, or `None` when the fields
/// do not name one.
fn civil(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    offset: i64,
) -> Option<i64> {
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(civil_at(year, month, day, hour, minute, second, offset))
}

/// The instant and the fraction of a second it names, when a source file's
/// timestamp carries one.
///
/// The index keeps whole seconds; the fraction is kept only so that a file
/// written back says what it was given, as the Go side's `time.Time` does. The
/// text has already been accepted by [`parse`], so this reads the fraction the
/// same way Go's own parser does: up to nine digits, and any more are dropped
/// rather than rounded.
pub fn fraction(text: &str) -> u32 {
    let bytes = text.as_bytes();
    if bytes.len() < 21 || bytes[19] != b'.' {
        return 0;
    }
    let mut nanos = 0_u32;
    for (taken, digit) in bytes[20..].iter().take(9).enumerate() {
        if !digit.is_ascii_digit() {
            break;
        }
        nanos += u32::from(digit - b'0') * 10_u32.pow(8 - taken as u32);
    }
    nanos
}

/// An instant as the file and the wire spell it: RFC 3339 in UTC, with the
/// fraction left out when there is none and without the trailing zeros Go's
/// layout drops.
pub fn text(unix: i64) -> String {
    text_nanos(unix, 0)
}

/// [`text`], with the fraction of a second it names.
pub fn text_nanos(unix: i64, nanos: u32) -> String {
    let (days, seconds) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    let mut out = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
    if nanos > 0 && nanos < 1_000_000_000 {
        let mut places = format!("{nanos:09}");
        while places.ends_with('0') {
            places.pop();
        }
        out.push('.');
        out.push_str(&places);
    }
    out.push('Z');
    out
}

/// The civil date of a count of days since 1970-01-01, by Howard Hinnant's
/// `civil_from_days`: the inverse of [`days_from_civil`], which is what a
/// timestamp is written with.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if leap(year) => 29,
        _ => 28,
    }
}

fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// Days between 1970-01-01 and the given date, by Howard Hinnant's
/// `days_from_civil`: the calendar arithmetic the standard library does not
/// carry, short enough to keep here rather than pull a clock crate in.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_layouts_read_the_instant_they_name() {
        // 2026-01-02T03:04:05Z in every spelling Go accepts.
        let want = 1_767_323_045;
        assert_eq!(parse("2026-01-02T03:04:05Z"), Some(want));
        assert_eq!(parse("2026-01-02T03:04:05"), Some(want));
        assert_eq!(parse("2026-01-02 03:04:05"), Some(want));
        assert_eq!(parse("2026-01-02 03:04"), Some(want - 5));
        assert_eq!(parse("2026-01-02"), Some(want - 3 * 3600 - 4 * 60 - 5));
    }

    #[test]
    fn a_zone_moves_the_instant() {
        assert_eq!(
            parse("2026-01-02T03:04:05+11:00"),
            Some(1_767_323_045 - 11 * 3600)
        );
        assert_eq!(
            parse("2026-01-02T03:04:05-05:00"),
            Some(1_767_323_045 + 5 * 3600)
        );
        assert_eq!(parse("2026-01-02T03:04:05.123456789Z"), Some(1_767_323_045));
    }

    #[test]
    fn what_go_would_refuse_is_refused() {
        for text in [
            "",
            "2026-01-02T",
            "2026-1-2",
            "2026-13-01",
            "2026-02-30",
            "2026-01-02 03:04:05Z",
            "2026-01-02T03:04:05+11",
            "2026-01-02T24:00:00Z",
            "2026-01-02T03:04:60Z",
            "2026-01-02 blah",
            "2026-01-02T03:04:05.Z",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn the_epoch_and_a_leap_day() {
        assert_eq!(parse("1970-01-01"), Some(0));
        assert_eq!(parse("2000-02-29"), Some(951_782_400));
        assert_eq!(parse("2024-02-29T00:00:00Z"), Some(1_709_164_800));
    }

    #[test]
    fn an_instant_reads_back_as_the_text_it_was_written_from() {
        assert_eq!(text(1_767_323_045), "2026-01-02T03:04:05Z");
        assert_eq!(text(0), "1970-01-01T00:00:00Z");
        for stamp in [
            "2026-01-02T03:04:05Z",
            "2024-02-29T23:59:59Z",
            "1970-01-01T00:00:00Z",
            "0000-01-02T03:04:05Z",
        ] {
            assert_eq!(text(parse(stamp).unwrap()), stamp, "{stamp}");
            assert_eq!(fraction(stamp), 0, "{stamp}");
        }
        // A zone other than UTC names the same instant in another spelling, and
        // the text is always the UTC one.
        assert_eq!(
            text(parse("2026-01-02T03:04:05+11:00").unwrap()),
            "2026-01-01T16:04:05Z"
        );
        assert_eq!(
            text(parse("2026-01-02T03:04:05-05:00").unwrap()),
            "2026-01-02T08:04:05Z"
        );
    }

    #[test]
    fn a_fraction_is_read_and_written_the_way_go_keeps_it() {
        // Nine digits are nanoseconds; the tenth is dropped, not rounded.
        assert_eq!(fraction("2026-01-02T03:04:05.123456789Z"), 123_456_789);
        assert_eq!(fraction("2026-01-02T03:04:05.1234567899Z"), 123_456_789);
        assert_eq!(fraction("2026-01-02T03:04:05.5Z"), 500_000_000);
        assert_eq!(fraction("2026-01-02T03:04:05.000000001Z"), 1);
        assert_eq!(fraction("2026-01-02 03:04:05.25"), 250_000_000);
        assert_eq!(fraction("2026-01-02 03:04"), 0);
        assert_eq!(fraction("2026-01-02"), 0);

        // And the text keeps it, without the zeros Go's layout drops.
        assert_eq!(
            text_nanos(1_767_323_045, 123_456_789),
            "2026-01-02T03:04:05.123456789Z"
        );
        assert_eq!(
            text_nanos(1_767_323_045, 500_000_000),
            "2026-01-02T03:04:05.5Z"
        );
        assert_eq!(text_nanos(1_767_323_045, 0), "2026-01-02T03:04:05Z");
    }

    // The four layouts yaml.v3 resolves, formatted back the way Go writes a
    // time: this is the text a draft has to send back for the value to keep its
    // type, and every one of these cases was read off `yaml.Node` by hand.
    #[test]
    fn a_bare_scalar_resolves_to_the_text_go_would_write_it_as() {
        for (written, text) in [
            ("2026-01-02T03:04:05Z", "2026-01-02T03:04:05Z"),
            ("2026-01-02t03:04:05Z", "2026-01-02T03:04:05Z"),
            ("2026-1-2T3:4:5Z", "2026-01-02T03:04:05Z"),
            ("2026-01-02 03:04:05", "2026-01-02T03:04:05Z"),
            ("2026-01-02", "2026-01-02T00:00:00Z"),
            ("2026-01-02T03:04:05.120Z", "2026-01-02T03:04:05.12Z"),
            (
                "2026-01-02T03:04:05.000000001Z",
                "2026-01-02T03:04:05.000000001Z",
            ),
            ("2026-01-02T03:04:05+11:00", "2026-01-02T03:04:05+11:00"),
            ("2026-01-02T03:04:05-05:30", "2026-01-02T03:04:05-05:30"),
            (
                "2026-01-02T03:04:05.1234567899Z",
                "2026-01-02T03:04:05.123456789Z",
            ),
            ("2026-01-02T03:04:05+00:00", "2026-01-02T03:04:05Z"),
        ] {
            assert_eq!(yaml_timestamp(written).as_deref(), Some(text), "{written}");
        }
    }

    #[test]
    fn a_scalar_that_is_not_a_time_has_no_such_text() {
        for written in [
            "",
            "2026-01-02T03:04:05",
            "2026-01-02T03:04",
            "2026-01-02 03:04:05Z",
            "2026-01-02T03:04:05+11",
            "2026-13-01",
            "2026-02-30",
            "2026-01-02T03:04:05.Z",
            "2026-01-02T03:04:05Z ",
            "later",
        ] {
            assert_eq!(yaml_timestamp(written), None, "{written}");
        }
    }
}
