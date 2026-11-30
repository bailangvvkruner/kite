//! Writing an item back to file bytes.
//!
//! There is one encoder, and it takes the bytes the file has now. A file that
//! does not exist yet is an empty slice, which is what makes a new file and an
//! edited one the same job: the keys are the same keys, they are just added
//! rather than replaced. What the edit machinery buys is that a save which
//! changes one field costs one line of diff -- key order, comments, quoting,
//! flow style and line endings all survive around it.

use crate::frontmatter::Document;
use crate::item::Item;
use crate::time;
use crate::yaml::Value;

/// The keys a file's front matter holds in the order a hand writes them, which
/// is also the order a key the file is missing is added in.
const WRITE_ORDER: &[&str] = &[
    "id",
    "title",
    "slug",
    "status",
    "created_at",
    "updated_at",
    "published_at",
    "aliases",
    "locale",
];

/// The legacy spellings this writer retires, each for a reason of its own.
const LEGACY_DRAFT: &str = "draft";
const LEGACY_SUMMARY: &str = "summary";
const DESCRIPTION: &str = "description";

/// Renders an item as the file that holds it.
///
/// `taxonomies` is the type's own list, and it decides the order the lists are
/// written in: a taxonomy the type does not declare is not written at all, which
/// is what the Go side does too. Everything else in the front matter is
/// `item.meta`, in key order.
pub fn encode(item: &Item, taxonomies: &[String], existing: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = Document::parse(existing).map_err(|err| format!("{}: {err}", item.locator))?;

    let mut values: Vec<(&str, Value)> = vec![
        ("id", Value::Text(item.id.clone())),
        ("title", Value::Text(item.title.clone())),
        ("slug", Value::Text(item.slug.clone())),
        ("status", Value::Text(item.status.clone())),
    ];
    if item.created_at != 0 {
        values.push(("created_at", Value::Stamp(time::text(item.created_at))));
    }
    if item.updated_at != 0 {
        values.push(("updated_at", Value::Stamp(time::text(item.updated_at))));
    }
    if let Some(unix) = item.published_at {
        values.push((
            "published_at",
            Value::Stamp(time::text_nanos(unix, item.published_at_nanos)),
        ));
    }
    if !item.aliases.is_empty() {
        values.push((
            "aliases",
            Value::List(item.aliases.iter().cloned().map(Value::Text).collect()),
        ));
    }
    if !item.locale.is_empty() {
        values.push(("locale", Value::Text(item.locale.clone())));
    }
    doc.set_all(WRITE_ORDER, &values);

    // A time the file never kept is not introduced on the author's behalf: an
    // item with no instant of its own takes the line out rather than writing one.
    if item.published_at.is_none() {
        doc.delete("published_at");
    }
    match item.deleted_at {
        Some(unix) => doc.set("deleted_at", &Value::Stamp(time::text(unix))),
        None => doc.delete("deleted_at"),
    }

    // Once a canonical status is written the legacy draft flag is redundant and
    // would contradict it on the next read.
    if doc.declares(LEGACY_DRAFT) {
        doc.delete(LEGACY_DRAFT);
    }
    // A summary read as the description goes once the description is written or
    // cleared, or it would come back as the description on the next read.
    if meta_value(item, DESCRIPTION).is_some() && meta_value(item, LEGACY_SUMMARY).is_none() {
        doc.delete(LEGACY_SUMMARY);
    }

    for name in taxonomies {
        let terms = item
            .taxonomies
            .iter()
            .find(|(taxonomy, _)| taxonomy == name)
            .map(|(_, terms)| terms.clone())
            .unwrap_or_default();
        if terms.is_empty() {
            doc.delete(name);
            continue;
        }
        let terms = terms.into_iter().map(Value::Text).collect();
        doc.set(name, &Value::List(terms));
    }

    // Keys come out sorted whatever order they were handed in, which is how a
    // YAML encoder writes a map: the file is the same no matter which field the
    // studio happened to send first.
    let mut meta: Vec<&(String, serde_yaml::Value)> = item.meta.iter().collect();
    meta.sort_by(|left, right| left.0.cmp(&right.0));
    for (key, value) in meta {
        // A value the draft sent back unchanged keeps the type the file gave it.
        // This is the Go side's `keepTypes`, for the one type a form cannot
        // carry: a bare timestamp is a time, and writing the text of it back as
        // a string would quote a date a template compares.
        let value = match value {
            serde_yaml::Value::String(sent)
                if doc
                    .bare(key)
                    .and_then(|held| time::yaml_timestamp(&held))
                    .is_some_and(|text| &text == sent) =>
            {
                Value::Stamp(sent.clone())
            }
            other => Value::from_yaml(other),
        };
        // A field the admin cleared arrives as null and takes its key out of the
        // file. A null the file already spells out is left as written, so saving
        // an unrelated edit does not touch that line.
        if matches!(value, Value::Null) {
            if doc.get(key).is_some_and(|old| !old.is_null()) {
                doc.delete(key);
            }
            continue;
        }
        doc.set(key, &value);
    }

    doc.set_body(&layout_body(&item.body));
    Ok(doc.bytes())
}

/// Renders an item as the file that holds it, for a file that does not exist
/// yet.
pub fn encode_new(item: &Item, taxonomies: &[String]) -> Vec<u8> {
    encode(item, taxonomies, b"").unwrap_or_default()
}

/// Renames one term in a file's list for a taxonomy, or takes it out when `to`
/// is empty, keeping the list's order and a single copy of `to`.
///
/// A term is matched by its slug, so every way the file writes it changes, and a
/// term it merges into is written as `to` as well, however the file wrote it. No
/// other key changes but `updated_at`, which moves to `now` where the file keeps
/// one; a list left empty takes its key out of the file.
///
/// This is the Go side's `codec.ChangeTerm`, and the rules are its rules rather
/// than a simpler rename: the two implementations write the same file, and a
/// term page that was renamed on one side would otherwise disagree with the same
/// page on the other.
pub fn change_term(
    existing: &[u8],
    taxonomy: &str,
    term: &str,
    to: &str,
    now: i64,
) -> Result<Vec<u8>, String> {
    let mut doc = Document::parse(existing)?;

    // A taxonomy the file writes as one scalar is a list of one, which is what
    // `StringSlice` plus the `String` fallback does on the Go side.
    let mut terms = doc.strings(taxonomy);
    if terms.is_empty() {
        let one = doc.string(taxonomy);
        if !one.is_empty() {
            terms = vec![one];
        }
    }
    let from = crate::term::slug(term);
    let into = crate::term::slug(to);
    let carried = terms.iter().any(|t| crate::term::slug(t) == from);

    let mut next: Vec<String> = Vec::with_capacity(terms.len());
    for t in terms {
        let mut keep = t;
        if carried {
            let slug = crate::term::slug(&keep);
            if slug == from && to.is_empty() {
                continue;
            }
            if slug == from || (!to.is_empty() && slug == into) {
                keep = to.to_owned();
            }
        }
        if !next.contains(&keep) {
            next.push(keep);
        }
    }

    if next.is_empty() {
        doc.delete(taxonomy);
    } else {
        let terms = next.into_iter().map(Value::Text).collect();
        doc.set(taxonomy, &Value::List(terms));
    }

    // An instant the file keeps moves to the moment of the edit; one it never
    // kept is not introduced on the author's behalf.
    if doc.declares("updated_at") {
        doc.set("updated_at", &Value::Stamp(time::text(now)));
    }
    Ok(doc.bytes())
}

fn meta_value<'a>(item: &'a Item, key: &str) -> Option<&'a serde_yaml::Value> {
    item.meta
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

/// A body laid out the way a hand keeps a markdown file: a blank line after the
/// front matter and a newline at the end.
///
/// The blank lines are the file's, not the body's; reading takes them off again,
/// so a body that only traveled through the API and back changes nothing on
/// disk.
fn layout_body(raw: &str) -> String {
    let body = raw.trim_matches(['\r', '\n']);
    if body.is_empty() {
        return String::new();
    }
    format!("\n{body}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(item: &Item, taxonomies: &[String], existing: &[u8]) -> String {
        String::from_utf8(encode(item, taxonomies, existing).unwrap()).unwrap()
    }

    /// An item with nothing on it but the four keys a new file always has.
    fn item() -> Item {
        Item {
            path: String::new(),
            locator: "content/posts/a-post".to_owned(),
            kind: "post".to_owned(),
            id: "01M878X8N6KN7K78HPE7M32AZT".to_owned(),
            slug: "a-new-post".to_owned(),
            title: "A new post".to_owned(),
            status: "draft".to_owned(),
            locale: String::new(),
            aliases: Vec::new(),
            taxonomies: Vec::new(),
            meta: Vec::new(),
            created_at: time::parse("2026-11-24T17:15:58Z").unwrap(),
            updated_at: 0,
            published_at: None,
            published_at_nanos: 0,
            deleted_at: None,
            body: "Hello.".to_owned(),
            revision: String::new(),
        }
    }

    // Every expected file below was written by the Go side and copied here
    // unchanged, which is what makes them a contract rather than a description.
    #[test]
    fn a_term_change_touches_only_its_own_line() {
        const DOC: &str = "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZABC\ntitle: A\nslug: a\n\
            created_at: 2026-03-02T01:00:00Z\npublished_at: 2026-03-02T01:00:00Z\n\
            cover: cover.png # the photo\ntags: [Blog, Kite, Notes]\n---\n\nBody.\n";
        let now = time::parse("2026-09-25T08:00:00Z").unwrap();
        // The cases are the Go side's own, so the two writers are held to one
        // list rather than to two descriptions of the same rule.
        for (name, tags, term, to, want) in [
            (
                "rename keeps the order",
                None,
                "Blog",
                "Journal",
                "tags: [Journal, Kite, Notes]",
            ),
            (
                "merge keeps one copy",
                None,
                "Blog",
                "Kite",
                "tags: [Kite, Notes]",
            ),
            ("remove", None, "Kite", "", "tags: [Blog, Notes]"),
            (
                "rename every spelling",
                Some("tags: [blog, Kite, BLOG]"),
                "Blog",
                "Journal",
                "tags: [Journal, Kite]",
            ),
            (
                "write one spelling",
                Some("tags: [blog, Kite, BLOG]"),
                "Blog",
                "Blog",
                "tags: [Blog, Kite]",
            ),
            (
                "merge into another spelling",
                Some("tags: [Blog, kite, Notes]"),
                "Blog",
                "Kite",
                "tags: [Kite, Notes]",
            ),
            (
                "remove every spelling",
                Some("tags: [blog, Kite, BLOG]"),
                "Blog",
                "",
                "tags: [Kite]",
            ),
        ] {
            let line = tags.unwrap_or("tags: [Blog, Kite, Notes]");
            let before = DOC.replace("tags: [Blog, Kite, Notes]", line);
            let after = change_term(before.as_bytes(), "tags", term, to, now).expect("changes");
            let text = String::from_utf8(after).unwrap();
            assert_eq!(text, before.replace(line, want), "{name}");
            assert!(text.contains("cover: cover.png # the photo"), "{name}");
        }
    }

    // A taxonomy the file writes as one scalar is a list of one, and one left
    // empty takes its key out rather than being written as `[]`.
    #[test]
    fn a_term_list_left_empty_is_taken_out() {
        let before = "---\ntitle: A\nupdated_at: 2026-01-01T00:00:00Z\ntags: Go\ncategories: [Tech]\n---\nbody\n";
        let after = change_term(
            before.as_bytes(),
            "tags",
            "Go",
            "",
            time::parse("2026-09-25T08:00:00Z").unwrap(),
        )
        .expect("changes");
        let text = String::from_utf8(after).unwrap();
        assert!(!text.contains("tags"), "{text}");
        assert!(text.contains("updated_at: 2026-09-25T08:00:00Z"), "{text}");
        assert!(text.contains("categories: [Tech]"), "{text}");
    }

    // A file that keeps no `updated_at` does not gain one: the term change is
    // one line of the author's file and nothing invented beside it.
    #[test]
    fn a_file_without_an_updated_at_does_not_grow_one() {
        let before = "---\ntitle: A\ntags: [Go]\n---\nbody\n";
        let after = change_term(
            before.as_bytes(),
            "tags",
            "Go",
            "Rust",
            time::parse("2026-09-25T08:00:00Z").unwrap(),
        )
        .expect("changes");
        let text = String::from_utf8(after).unwrap();
        assert_eq!(text, "---\ntitle: A\ntags: [Rust]\n---\nbody\n");
    }

    #[test]
    fn a_new_post_is_written_in_the_order_a_hand_writes_it() {
        let want = "---\n\
id: 01M878X8N6KN7K78HPE7M32AZT\n\
title: A new post\n\
slug: a-new-post\n\
status: draft\n\
created_at: 2026-11-24T17:15:58Z\n\
---\n\
\n\
Hello.\n";
        assert_eq!(text(&item(), &[], b""), want);
    }

    #[test]
    fn a_title_of_nothing_is_written_as_an_empty_string() {
        let mut one = item();
        one.title = String::new();
        one.slug = "untitled".to_owned();
        assert!(
            text(&one, &[], b"").contains("\ntitle: \"\"\n"),
            "{}",
            text(&one, &[], b"")
        );
    }

    #[test]
    fn a_body_of_nothing_leaves_the_file_ending_at_its_front_matter() {
        let mut one = item();
        one.body = "\r\n".to_owned();
        assert!(text(&one, &[], b"").ends_with("---\n"));
    }

    #[test]
    fn a_body_keeps_its_own_lines_and_loses_the_blank_ones_around_them() {
        let mut one = item();
        one.body = "Body with\ntwo lines.\n".to_owned();
        assert!(text(&one, &[], b"").ends_with("---\n\nBody with\ntwo lines.\n"));
    }

    #[test]
    fn published_at_travels_with_its_fraction() {
        let mut one = item();
        one.status = "scheduled".to_owned();
        one.published_at = Some(1_767_323_045);
        one.published_at_nanos = 500_000_000;
        assert!(
            text(&one, &[], b"").contains("\npublished_at: 2026-01-02T03:04:05.5Z\n"),
            "{}",
            text(&one, &[], b"")
        );
    }

    #[test]
    fn aliases_and_locale_come_after_the_times_and_before_the_lists() {
        let mut one = item();
        one.id = "01M878XX1T75PMA33YJX2Y9S13".to_owned();
        one.title = "Tags".to_owned();
        one.slug = "tags".to_owned();
        one.status = "published".to_owned();
        one.created_at = time::parse("2026-11-24T17:16:19Z").unwrap();
        one.locale = "zh-CN".to_owned();
        one.body = String::new();
        one.aliases = vec!["/old/".to_owned(), "/older/".to_owned()];
        one.taxonomies = vec![
            ("tags".to_owned(), vec!["Go".to_owned(), "Notes".to_owned()]),
            ("categories".to_owned(), vec!["Tech".to_owned()]),
        ];
        let want = "---\n\
id: 01M878XX1T75PMA33YJX2Y9S13\n\
title: Tags\n\
slug: tags\n\
status: published\n\
created_at: 2026-11-24T17:16:19Z\n\
aliases:\n\
\x20 - /old/\n\
\x20 - /older/\n\
locale: zh-CN\n\
tags:\n\
\x20 - Go\n\
\x20 - Notes\n\
categories:\n\
\x20 - Tech\n\
---\n";
        assert_eq!(
            text(&one, &["tags".to_owned(), "categories".to_owned()], b""),
            want
        );
    }

    #[test]
    fn meta_is_written_in_key_order_with_the_values_it_holds() {
        let mut one = item();
        one.id = "01M878XWZM7S09F60QA8RVAC5F".to_owned();
        one.title = "Meta".to_owned();
        one.slug = "meta".to_owned();
        one.status = "published".to_owned();
        one.created_at = time::parse("2026-11-24T17:16:19Z").unwrap();
        one.body = String::new();
        // Read as the file's own front matter would be, so that the values are
        // the ones a save puts back rather than hand made stand-ins.
        let meta: serde_yaml::Mapping = serde_yaml::from_str(
            "deep:\n  x: 1\ndescription: A summary\ndraft_extra: true\nlist:\n  - a\n  - b\nweight: 3\n",
        )
        .unwrap();
        let mut meta: Vec<(String, serde_yaml::Value)> = meta
            .into_iter()
            .map(|(key, value)| (key.as_str().unwrap().to_owned(), value))
            .collect();
        meta.sort_by(|a, b| a.0.cmp(&b.0));
        one.meta = meta;
        let want = "---\n\
id: 01M878XWZM7S09F60QA8RVAC5F\n\
title: Meta\n\
slug: meta\n\
status: published\n\
created_at: 2026-11-24T17:16:19Z\n\
deep:\n\
\x20 x: 1\n\
description: A summary\n\
draft_extra: true\n\
list:\n\
\x20 - a\n\
\x20 - b\n\
weight: 3\n\
---\n";
        assert_eq!(text(&one, &[], b""), want);
    }

    #[test]
    fn a_taxonomy_the_type_does_not_declare_is_not_written() {
        let mut one = item();
        one.taxonomies = vec![("tags".to_owned(), vec!["Go".to_owned()])];
        assert!(!text(&one, &[], b"").contains("tags"));
        assert!(text(&one, &["tags".to_owned()], b"").contains("tags:\n  - Go\n"));
    }

    #[test]
    fn a_field_the_studio_cleared_takes_its_line_with_it() {
        let mut one = item();
        one.meta = vec![("description".to_owned(), serde_yaml::Value::Null)];
        assert!(!text(&one, &[], b"").contains("description"));
    }

    #[test]
    fn a_page_is_a_file_and_a_post_is_a_directory_but_the_bytes_are_the_same() {
        let mut one = item();
        one.kind = "page".to_owned();
        one.locator = "content/pages/a-new-post.md".to_owned();
        assert_eq!(text(&one, &[], b""), text(&item(), &[], b""));
    }

    #[test]
    fn a_title_that_reads_as_another_type_is_quoted() {
        for (title, written) in [
            ("yes", "\ntitle: \"yes\"\n"),
            ("No", "\ntitle: \"No\"\n"),
            ("on", "\ntitle: \"on\"\n"),
            ("10", "\ntitle: \"10\"\n"),
            ("2026-01-02", "\ntitle: \"2026-01-02\"\n"),
            ("A very: odd #title", "\ntitle: 'A very: odd #title'\n"),
        ] {
            let mut one = item();
            one.title = title.to_owned();
            let text = text(&one, &[], b"");
            assert!(text.contains(written), "{title}: {text}");
        }
    }

    #[test]
    fn a_file_that_already_says_the_same_thing_is_not_rewritten() {
        let existing = text(&item(), &[], b"");
        assert_eq!(text(&item(), &[], existing.as_bytes()), existing);
    }

    #[test]
    fn an_edit_keeps_the_rest_of_the_file_as_the_author_wrote_it() {
        let existing = "---\n\
id: 01M878X8N6KN7K78HPE7M32AZT\n\
# the title the editor shows\n\
title: Old title\n\
slug: a-new-post   # and the address\n\
status: draft\n\
created_at: 2026-11-24T17:15:58Z\n\
custom: kept\n\
---\n\
\n\
Hello.\n";
        let mut one = item();
        one.title = "New title".to_owned();
        let want = "---\n\
id: 01M878X8N6KN7K78HPE7M32AZT\n\
# the title the editor shows\n\
title: New title\n\
slug: a-new-post   # and the address\n\
status: draft\n\
created_at: 2026-11-24T17:15:58Z\n\
custom: kept\n\
---\n\
\n\
Hello.\n";
        assert_eq!(text(&one, &[], existing.as_bytes()), want);
    }

    #[test]
    fn a_key_the_item_no_longer_has_is_taken_out() {
        let existing = "---\nid: 01M878X8N6KN7K78HPE7M32AZT\ntitle: A new post\nslug: a-new-post\nstatus: published\ncreated_at: 2026-11-24T17:15:58Z\npublished_at: 2026-01-02T03:04:05Z\n---\n";
        let mut one = item();
        one.status = "published".to_owned();
        assert!(!text(&one, &[], existing.as_bytes()).contains("published_at"));
    }

    #[test]
    fn the_legacy_draft_flag_goes_when_a_status_is_written() {
        let existing = "---\nid: 01M878X8N6KN7K78HPE7M32AZT\ntitle: A new post\nslug: a-new-post\ndraft: true\n---\n";
        let mut one = item();
        one.updated_at = one.created_at;
        assert!(!text(&one, &[], existing.as_bytes()).contains("\ndraft:"));
    }

    #[test]
    fn a_summary_goes_once_a_description_is_written() {
        let existing = "---\nid: 01M878X8N6KN7K78HPE7M32AZT\ntitle: A new post\nslug: a-new-post\nsummary: old words\n---\n";
        let mut one = item();
        one.meta = vec![(
            "description".to_owned(),
            serde_yaml::Value::String("new words".to_owned()),
        )];
        let written = text(&one, &[], existing.as_bytes());
        assert!(written.contains("description: new words"), "{written}");
        assert!(!written.contains("summary"), "{written}");
    }

    // A date the file wrote is a time to the Go side, and a draft sends back its
    // text. Writing that text as a string would quote it, which is a line the
    // author never touched changing under them.
    #[test]
    fn a_bare_timestamp_sent_back_unchanged_stays_bare() {
        let existing = "---\nid: 01M878X8N6KN7K78HPE7M32AZT\ntitle: A new post\nslug: a-new-post\nevent: 2026-01-02T03:04:05Z\n---\n";
        let mut one = item();
        one.meta = vec![(
            "event".to_owned(),
            serde_yaml::Value::String("2026-01-02T03:04:05Z".to_owned()),
        )];
        let written = text(&one, &[], existing.as_bytes());
        assert!(
            written.contains("\nevent: 2026-01-02T03:04:05Z\n"),
            "{written}"
        );

        // A value the file quoted is a string and goes back as one.
        let quoted = existing.replace(
            "event: 2026-01-02T03:04:05Z",
            "event: \"2026-01-02T03:04:05Z\"",
        );
        assert!(text(&one, &[], quoted.as_bytes()).contains("\nevent: \"2026-01-02T03:04:05Z\"\n"));

        // And one the draft changed is whatever it now says.
        one.meta = vec![(
            "event".to_owned(),
            serde_yaml::Value::String("2026-02-03T04:05:06Z".to_owned()),
        )];
        assert!(
            text(&one, &[], existing.as_bytes()).contains("\nevent: \"2026-02-03T04:05:06Z\"\n")
        );
    }
}
