//! A term: the word a taxonomy files an item under.
//!
//! A term is a string on the items that carry it rather than a record of its
//! own (see D3), so everything here is a rule about that string: the address it
//! gets on the site, and which of several spellings is the name.
//!
//! Terms with one slug are one term, as they share one page on the site:
//! `Go`, `go` and `GO` are the same tag, and a term list draws one row for them
//! rather than three halves of one page.

use std::collections::BTreeMap;

/// A term as it appears in a URL: ASCII upper case folded, spaces and slashes
/// turned into dashes, everything else left alone.
///
/// A title's slug is a URL segment, so everything a path cannot hold is either
/// escaped or dropped. A term is a label a reader wrote -- `C++`, `.NET`, `C#`
/// -- so it keeps what a path would drop: dropping the `++` would file `C++`
/// under `c` and merge it with `C`.
///
/// Only ASCII folds, which is what the Go side's `content.TermSlug` does. A
/// non-ASCII upper case letter keeps its case, so `É` and `é` are two terms
/// there as they are here; folding them into one would be this side inventing
/// a rule the other does not have.
pub fn slug(term: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for character in term.trim().chars() {
        match character {
            '/' | ' ' | '\t' => {
                if !last_dash {
                    out.push('-');
                    last_dash = true;
                }
            }
            'A'..='Z' => {
                out.push(character.to_ascii_lowercase());
                last_dash = false;
            }
            other => {
                out.push(other);
                last_dash = false;
            }
        }
    }
    out.trim_matches('-').to_owned()
}

/// The ways a term is written, given how many items write it each way: the way
/// most of them do first, and ways used alike in byte order.
///
/// The first is the term's name. `Go` is named before `go` when both are used
/// equally often, because a name chosen by a sort is at least the same name
/// twice; a name chosen by whichever string a map happened to hand back would
/// change the site between two builds of the same files.
pub fn spellings(counts: &BTreeMap<String, i64>) -> Vec<String> {
    let mut names: Vec<(&String, i64)> = counts.iter().map(|(name, n)| (name, *n)).collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    names.into_iter().map(|(name, _)| name.clone()).collect()
}

/// What a term is called: the first of its [spellings].
pub fn name(counts: &BTreeMap<String, i64>) -> String {
    spellings(counts).into_iter().next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(entries: &[(&str, i64)]) -> BTreeMap<String, i64> {
        entries
            .iter()
            .map(|(name, n)| ((*name).to_owned(), *n))
            .collect()
    }

    // A term keeps the characters a path would drop: `C++` must not share the
    // slug of `C`, and `.NET` must not lose its dot.
    #[test]
    fn a_term_slug_keeps_what_a_path_would_drop() {
        assert_eq!(slug("C++"), "c++");
        assert_eq!(slug(".NET"), ".net");
        assert_eq!(slug("C#"), "c#");
        assert_eq!(slug("node.js"), "node.js");
    }

    #[test]
    fn spaces_and_slashes_become_dashes() {
        assert_eq!(slug("Machine Learning"), "machine-learning");
        assert_eq!(slug("a/b"), "a-b");
        assert_eq!(slug("a  b"), "a-b");
        assert_eq!(slug(" a "), "a");
        assert_eq!(slug("//a//"), "a");
        assert_eq!(slug(""), "");
        assert_eq!(slug("   "), "");
        assert_eq!(slug("///"), "");
    }

    // Only ASCII folds, so a term the Go side keeps apart stays apart here.
    #[test]
    fn only_ascii_case_folds() {
        assert_eq!(slug("Go"), "go");
        assert_eq!(slug("GO"), "go");
        assert_eq!(slug("É"), "É");
        // Only the ASCII letters in between fold; the accented ones keep the
        // case their author wrote.
        assert_eq!(slug("ÉTÉ"), "ÉtÉ");
        assert_eq!(slug("中文"), "中文");
    }

    #[test]
    fn the_way_most_items_write_it_is_its_name() {
        assert_eq!(
            spellings(&counts(&[("Go", 3), ("go", 1), ("GO", 1)])),
            ["Go", "GO", "go"]
        );
        // Ways used alike are in byte order, so `Go` is named before `go`.
        assert_eq!(spellings(&counts(&[("go", 2), ("Go", 2)])), ["Go", "go"]);
        assert_eq!(name(&counts(&[("go", 2), ("Go", 2)])), "Go");
        assert_eq!(name(&counts(&[])), "");
    }
}
