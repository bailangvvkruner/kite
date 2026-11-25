//! The range of Kite versions a theme or a plugin says it needs.
//!
//! An extension is written against a contract, `kite/v1` for a theme and
//! `kite/plugin/v1` for a plugin, and *also* against a range of releases, which
//! is the part a contract cannot express: a theme may use a template function
//! that arrived in 0.9. A release outside the range is refused with the range
//! and the running version in the sentence, because that is what the person
//! installing it has to act on.
//!
//! A build from source has no release to place in a range — `git describe`
//! gives it a commit, not a version — so it is not held to one. Comparing it
//! anyway would refuse every extension to everyone building Kite from its tree.
//!
//! The comparison is semver's, with one addition that matters here: only the
//! first three numbers count, so `1.2` is `1.2.0`, and build metadata (`+abc`)
//! does not order at all.

use std::cmp::Ordering;
use std::fmt;

/// A version as a range and the index write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    /// The identifiers after `-`, which sort before the release they lead to.
    pre: Vec<String>,
}

impl Version {
    /// Reads a version, or says what is wrong with it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut text = text.trim();
        if let Some(rest) = text.strip_prefix('v') {
            text = rest;
        }
        // Build metadata does not order, so it is not part of what is compared.
        let (text, pre) = match text.split_once('+') {
            Some((before, _)) => (before, None),
            None => (text, None),
        };
        let (text, pre) = match text.split_once('-') {
            Some((before, after)) => (before, Some(after)),
            None => (text, pre),
        };
        if text.is_empty() {
            return Err(format!("{text:?} is not a version"));
        }
        let parts: Vec<&str> = text.split('.').collect();
        if parts.len() > 3 {
            return Err(format!("{text:?} is not a version"));
        }
        let mut core = [0u64; 3];
        for (i, part) in parts.iter().enumerate() {
            // A digit string too long to fit is not a version either: the Go
            // side's `strconv.Atoi` refuses it, so refusing it here is the same
            // answer rather than a different one. Both accept a leading `+`,
            // which is what `Atoi` does, and refuse a negative number.
            match part.parse::<i64>() {
                Ok(n) if n >= 0 => core[i] = n as u64,
                _ => return Err(format!("{text:?} is not a version")),
            }
        }
        let mut pre_list = Vec::new();
        if let Some(pre) = pre {
            if pre.is_empty() {
                return Err(format!("{text:?} has an empty pre-release"));
            }
            pre_list = pre.split('.').map(str::to_owned).collect();
        }
        Ok(Self {
            core,
            pre: pre_list,
        })
    }

    /// Orders the way semver does: a pre-release comes before the release it
    /// leads up to, and a numeric identifier before an alphanumeric one.
    pub fn compare(&self, other: &Self) -> Ordering {
        match self.core.cmp(&other.core) {
            Ordering::Equal => {}
            order => return order,
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            (false, false) => {}
        }
        for (a, b) in self.pre.iter().zip(other.pre.iter()) {
            let order = match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(a), Ok(b)) => a.cmp(&b),
                // Numeric identifiers sort before alphanumeric ones.
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                (Err(_), Err(_)) => a.cmp(b),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
        self.pre.len().cmp(&other.pre.len())
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.core[0], self.core[1], self.core[2])?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre.join("."))?;
        }
        Ok(())
    }
}

/// One comparison of a range, as in `>=1.0.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    AtLeast,
    AtMost,
    Above,
    Below,
    Exactly,
}

impl Op {
    fn admits(self, order: Ordering) -> bool {
        match self {
            Op::AtLeast => order != Ordering::Less,
            Op::AtMost => order != Ordering::Greater,
            Op::Above => order == Ordering::Greater,
            Op::Below => order == Ordering::Less,
            Op::Exactly => order == Ordering::Equal,
        }
    }
}

/// A set of alternatives, any one of which will do; each is a list of
/// comparisons that must all hold, as in `>=1.0.0 <2.0.0 || >=3`.
#[derive(Debug, Clone)]
pub struct Range {
    alternatives: Vec<Vec<(Op, Version)>>,
}

impl Range {
    /// Reads a range, as `requires:` writes it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut alternatives = Vec::new();
        for alternative in text.split("||") {
            let mut all = Vec::new();
            for field in alternative.replace(',', " ").split_whitespace() {
                let (op, version) = parse_comparison(field);
                all.push((op, Version::parse(version)?));
            }
            if all.is_empty() {
                return Err("an alternative is empty".to_owned());
            }
            alternatives.push(all);
        }
        Ok(Self { alternatives })
    }

    /// Reports whether a version is one the range names.
    pub fn admits(&self, version: &Version) -> bool {
        self.alternatives.iter().any(|all| {
            all.iter()
                .all(|(op, want)| op.admits(version.compare(want)))
        })
    }
}

/// Splits one field into its operator and its version.
///
/// The two-character operators are tried first, so that `>=1` is not read as
/// `>` applied to `=1`.
fn parse_comparison(field: &str) -> (Op, &str) {
    const OPS: &[(&str, Op)] = &[
        (">=", Op::AtLeast),
        ("<=", Op::AtMost),
        (">", Op::Above),
        ("<", Op::Below),
        ("=", Op::Exactly),
    ];
    for (prefix, op) in OPS {
        if let Some(rest) = field.strip_prefix(prefix) {
            return (*op, rest);
        }
    }
    (Op::Exactly, field)
}

/// Checks the range an extension declares against the running Kite, or says
/// why the extension cannot run here.
///
/// `kind` and `name` only appear in the refusal: it is read by whoever tried to
/// install the extension, and naming it is what tells them which one to drop.
pub fn requires(kind: &str, name: &str, declares: &str, kite: &str) -> Result<(), String> {
    if declares.is_empty() {
        return Ok(());
    }
    let want = Range::parse(declares).map_err(|err| {
        format!("{kind} {name}: requires {declares:?} is not a version range: {err}")
    })?;
    let release = described(kite);
    // A build from source is not a release, so there is no range to hold it to.
    let Ok(running) = Version::parse(release) else {
        return Ok(());
    };
    if !release.contains('.') {
        return Ok(());
    }
    if want.admits(&running) {
        return Ok(());
    }
    Err(format!(
        "{kind} {name} requires Kite {declares}, and this is Kite {kite}; \
         install a Kite in that range, or a version of the {kind} made for this one"
    ))
}

/// Orders two versions the way a range does. One that cannot be read sorts
/// before one that can.
pub fn compare(a: &str, b: &str) -> Ordering {
    match (Version::parse(a), Version::parse(b)) {
        (Ok(a), Ok(b)) => a.compare(&b),
        (Err(_), Err(_)) => Ordering::Equal,
        (Err(_), Ok(_)) => Ordering::Less,
        (Ok(_), Err(_)) => Ordering::Greater,
    }
}

/// The release a build's version names: `git describe` appends how many commits
/// past the tag a build is, the commit itself, and whether the tree was dirty,
/// and none of that is part of the release such a build carries at least.
fn described(kite: &str) -> &str {
    let release = kite.strip_suffix("-dirty").unwrap_or(kite);
    describe_suffix(release).unwrap_or(release)
}

/// Strips a trailing `-<commits>-g<hex>`, when there is one.
fn describe_suffix(text: &str) -> Option<&str> {
    let hex_at = text.rfind("-g")?;
    let hex = &text[hex_at + 2..];
    if hex.is_empty() || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let head = &text[..hex_at];
    let dash = head.rfind('-')?;
    let commits = &head[dash + 1..];
    if commits.is_empty() || !commits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(&head[..dash])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_three_numbers_and_a_pre_release() {
        assert_eq!(Version::parse("1.2.3").unwrap().core, [1, 2, 3]);
        assert_eq!(Version::parse("v1.2").unwrap().core, [1, 2, 0]);
        assert_eq!(Version::parse("1").unwrap().core, [1, 0, 0]);
        assert_eq!(
            Version::parse("1.2.3-beta.2+abc").unwrap().pre,
            vec!["beta".to_owned(), "2".to_owned()],
            "build metadata does not order, a pre-release does"
        );
        assert!(Version::parse("").is_err());
        assert!(Version::parse("1.2.3.4").is_err());
        assert!(Version::parse("1.x").is_err());
        assert!(Version::parse("1.2.3-").is_err());
    }

    #[test]
    fn a_pre_release_sorts_before_the_release_it_leads_to() {
        assert_eq!(compare("1.0.0-alpha", "1.0.0"), Ordering::Less);
        assert_eq!(compare("1.0.0-alpha.1", "1.0.0-alpha.2"), Ordering::Less);
        assert_eq!(
            compare("1.0.0-alpha.1", "1.0.0-alpha.beta"),
            Ordering::Less,
            "a numeric identifier comes first"
        );
        assert_eq!(compare("1.0.0+a", "1.0.0+b"), Ordering::Equal);
        assert_eq!(
            compare("not a version", "0.0.1"),
            Ordering::Less,
            "one that cannot be read sorts first"
        );
    }

    #[test]
    fn a_range_is_alternatives_of_comparisons() {
        let range = Range::parse(">=1.0.0 <2.0.0 || >=3").unwrap();
        assert!(range.admits(&Version::parse("1.5").unwrap()));
        assert!(!range.admits(&Version::parse("2.0.0").unwrap()));
        assert!(range.admits(&Version::parse("3.1").unwrap()));
        let spaced = Range::parse(">=1.0.0, <2").unwrap();
        assert!(spaced.admits(&Version::parse("1.9.9").unwrap()));
        assert!(Range::parse("||1").is_err(), "an empty alternative");
    }

    #[test]
    fn a_release_outside_the_range_is_refused_with_both_versions() {
        let said = requires("theme", "paper", ">=99", "0.6.0").unwrap_err();
        assert_eq!(
            said,
            "theme paper requires Kite >=99, and this is Kite 0.6.0; \
             install a Kite in that range, or a version of the theme made for this one"
        );
        assert!(requires("theme", "paper", ">=0.1", "0.6.0").is_ok());
        assert!(requires("theme", "paper", "", "0.6.0").is_ok());
    }

    #[test]
    fn a_build_from_source_is_not_held_to_a_range() {
        // A version that is not a release cannot be placed in a range, so it is
        // not held to one. A short commit hash of digits only would read as a
        // version, which is why the dot is checked rather than just the parse.
        assert!(requires("plugin", "search", ">=99", "dev").is_ok());
        assert!(requires("plugin", "search", ">=99", "12345").is_ok());
        assert!(requires("plugin", "search", ">=99", "0b1c2d3").is_ok());
        assert!(
            requires("plugin", "search", ">=99", "0.6.0").is_err(),
            "a release is held to the range"
        );
    }

    #[test]
    fn a_build_described_from_a_tag_is_held_to_the_tag() {
        // What git describe adds says how far past the tag the build is, and the
        // tag is what the range is asked about.
        assert!(
            requires("plugin", "search", ">=0.5", "0.6.0-12-g0b1c2d3").is_ok(),
            "a build after 0.6.0 carries at least 0.6.0"
        );
        assert!(requires("plugin", "search", ">=99", "0.6.0-12-g0b1c2d3").is_err());
        assert!(requires("plugin", "search", ">=99", "0.6.0-dirty").is_err());
    }

    #[test]
    fn what_git_describe_adds_is_not_part_of_the_release() {
        assert_eq!(described("0.6.0-12-g0b1c2d3"), "0.6.0");
        assert_eq!(described("0.6.0-12-g0b1c2d3-dirty"), "0.6.0");
        assert_eq!(described("0.6.0-dirty"), "0.6.0");
        assert_eq!(described("0.6.0"), "0.6.0");
        assert_eq!(
            described("0.6.0-g0b1c2d3"),
            "0.6.0-g0b1c2d3",
            "without a commit count it is not what describe wrote"
        );
    }
}
