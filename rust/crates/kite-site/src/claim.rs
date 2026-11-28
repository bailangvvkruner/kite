//! The one rule about an item's id, shared by the things that refuse one.
//!
//! A build refuses to publish a site it cannot fully see, and the index refuses
//! to hold an item it could not name. Both decide the same two things -- is the
//! id there, and does something else already have it -- and a build has no
//! index to ask, so until now the copy of the rule that lived in the build only
//! checked the first half. A project with two files claiming one id built on one
//! side and not the other.
//!
//! What is left here is the sentence each refusal is said in, which is the part
//! that is a contract with the author. The index still works out *which* path
//! holds an id it already stored, because that is a question about rows; this
//! says what to call the winner.

use std::collections::BTreeMap;

/// What a file is told when it has no id at all.
///
/// No `content:` prefix, because there is nothing to attribute: the file has no
/// identity yet, and the sentence is the instruction that gives it one.
pub const NO_ID: &str = "no id in front matter; run 'kite doctor --fix-ids'";

/// What a file is told when another one already has its id.
///
/// The `content:` prefix is the Go side's wrapping of `content.ErrDuplicateID`,
/// and it is part of the sentence a build prints -- not a decoration to drop.
pub fn duplicate(holder: &str) -> String {
    format!("content: duplicate id: also claimed by {holder}; give one of them a new id")
}

/// Why an item cannot be named, or nothing when it can.
///
/// `claims` maps an id to the path that has it, and is filled as the walk goes:
/// the first file to claim an id keeps it, which is the order the Go side's
/// index takes them in (its own walk is by path).
pub fn check(id: &str, path: &str, claims: &mut BTreeMap<String, String>) -> Option<String> {
    if id.is_empty() {
        return Some(NO_ID.to_owned());
    }
    if let Some(holder) = claims.get(id) {
        return Some(duplicate(holder));
    }
    claims.insert(id.to_owned(), path.to_owned());
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_with_no_id_is_told_how_to_get_one() {
        let mut claims = BTreeMap::new();
        assert_eq!(
            check("", "content/posts/a/index.md", &mut claims).unwrap(),
            "no id in front matter; run 'kite doctor --fix-ids'"
        );
    }

    #[test]
    fn the_first_file_to_claim_an_id_keeps_it_and_the_second_is_told_where() {
        let mut claims = BTreeMap::new();
        assert_eq!(
            check("01AAA", "content/posts/a/index.md", &mut claims),
            None
        );
        // The second file is the one refused, and the one it is told about is
        // the first: an id belongs to whoever had it, not to whoever asked
        // last.
        assert_eq!(
            check("01AAA", "content/posts/b/index.md", &mut claims).unwrap(),
            "content: duplicate id: also claimed by content/posts/a/index.md; \
             give one of them a new id"
        );
    }

    #[test]
    fn nothing_is_claimed_by_an_item_that_had_no_id() {
        let mut claims = BTreeMap::new();
        check("", "content/posts/a/index.md", &mut claims);
        // An empty id is not a name two files can share, so it must not turn
        // the second file without one into a duplicate.
        assert_eq!(
            check("", "content/posts/b/index.md", &mut claims).unwrap(),
            "no id in front matter; run 'kite doctor --fix-ids'"
        );
        assert!(claims.is_empty());
    }
}
