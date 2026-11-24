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
}
