//! Writing an item back to file bytes.
//!
//! This is the half of the codec a save needs: an item turned into the markdown
//! file that holds it. A file Kite creates is written in one fixed order, and a
//! file that already exists is edited in place so that changing one field costs
//! one line of diff — the two are separate for that reason, and only the first
//! is here so far.

use crate::item::Item;
use crate::time;
use crate::yaml::{self, Value};

/// Renders an item as the file that holds it, for a file that does not exist
/// yet.
///
/// `taxonomies` is the type's own list, and it decides the order the lists are
/// written in: a taxonomy the type does not declare is not written at all, which
/// is what the Go side does too. Everything else in the front matter is
/// `item.meta`, in key order.
pub fn encode_new(item: &Item, taxonomies: &[String]) -> String {
    let mut out = String::from("---\n");
    push_pair(&mut out, "id", &Value::Text(item.id.clone()));
    push_pair(&mut out, "title", &Value::Text(item.title.clone()));
    push_pair(&mut out, "slug", &Value::Text(item.slug.clone()));
    push_pair(&mut out, "status", &Value::Text(item.status.clone()));
    for (key, unix) in [
        ("created_at", item.created_at),
        ("updated_at", item.updated_at),
    ] {
        if unix != 0 {
            push_line(&mut out, &format!("{key}: {}", time::text(unix)));
        }
    }
    if let Some(unix) = item.published_at {
        push_line(
            &mut out,
            &format!(
                "published_at: {}",
                time::text_nanos(unix, item.published_at_nanos)
            ),
        );
    }
    if !item.aliases.is_empty() {
        let aliases = item
            .aliases
            .iter()
            .map(|alias| Value::Text(alias.clone()))
            .collect();
        push_lines(
            &mut out,
            yaml::value_lines("aliases", &Value::List(aliases)),
        );
    }
    if !item.locale.is_empty() {
        push_pair(&mut out, "locale", &Value::Text(item.locale.clone()));
    }
    for name in taxonomies {
        let terms = item
            .taxonomies
            .iter()
            .find(|(taxonomy, _)| taxonomy == name)
            .map(|(_, terms)| terms.clone())
            .unwrap_or_default();
        if terms.is_empty() {
            continue;
        }
        let terms = terms.into_iter().map(Value::Text).collect();
        push_lines(&mut out, yaml::value_lines(name, &Value::List(terms)));
    }
    // Keys come out sorted whatever order they were handed in, which is how a
    // YAML encoder writes a map: the file is the same no matter which field the
    // studio happened to send first.
    let mut meta: Vec<&(String, serde_yaml::Value)> = item.meta.iter().collect();
    meta.sort_by(|left, right| left.0.cmp(&right.0));
    for (key, value) in meta {
        let value = Value::from_yaml(value);
        // A field the studio cleared arrives as null and has no line: a key with
        // no value is not something a fresh file ever needs to say.
        if matches!(value, Value::Null) {
            continue;
        }
        push_lines(&mut out, yaml::value_lines(key, &value));
    }
    out.push_str("---\n");
    out.push_str(&layout_body(&item.body));
    out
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

fn push_pair(out: &mut String, key: &str, value: &Value) {
    push_lines(out, yaml::value_lines(key, value));
}

fn push_lines(out: &mut String, lines: Vec<String>) {
    for line in lines {
        push_line(out, &line);
    }
}

fn push_line(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(encode_new(&item(), &[]), want);
    }

    #[test]
    fn a_title_of_nothing_is_written_as_an_empty_string() {
        let mut one = item();
        one.title = String::new();
        one.slug = "untitled".to_owned();
        assert!(
            encode_new(&one, &[]).contains("\ntitle: \"\"\n"),
            "{}",
            encode_new(&one, &[])
        );
    }

    #[test]
    fn a_body_of_nothing_leaves_the_file_ending_at_its_front_matter() {
        let mut one = item();
        one.body = "\r\n".to_owned();
        assert!(encode_new(&one, &[]).ends_with("---\n"));
    }

    #[test]
    fn a_body_keeps_its_own_lines_and_loses_the_blank_ones_around_them() {
        let mut one = item();
        one.body = "Body with\ntwo lines.\n".to_owned();
        assert!(encode_new(&one, &[]).ends_with("---\n\nBody with\ntwo lines.\n"));
    }

    #[test]
    fn published_at_travels_with_its_fraction() {
        let mut one = item();
        one.status = "scheduled".to_owned();
        one.published_at = Some(1_767_323_045);
        one.published_at_nanos = 500_000_000;
        assert!(
            encode_new(&one, &[]).contains("\npublished_at: 2026-01-02T03:04:05.5Z\n"),
            "{}",
            encode_new(&one, &[])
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
            encode_new(&one, &["tags".to_owned(), "categories".to_owned()]),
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
        assert_eq!(encode_new(&one, &[]), want);
    }

    #[test]
    fn a_taxonomy_the_type_does_not_declare_is_not_written() {
        let mut one = item();
        one.taxonomies = vec![("tags".to_owned(), vec!["Go".to_owned()])];
        assert!(!encode_new(&one, &[]).contains("tags"));
        assert!(encode_new(&one, &["tags".to_owned()]).contains("tags:\n  - Go\n"));
    }

    #[test]
    fn a_field_the_studio_cleared_takes_its_line_with_it() {
        let mut one = item();
        one.meta = vec![("description".to_owned(), serde_yaml::Value::Null)];
        assert!(!encode_new(&one, &[]).contains("description"));
    }

    #[test]
    fn a_page_is_a_file_and_a_post_is_a_directory_but_the_bytes_are_the_same() {
        let mut one = item();
        one.kind = "page".to_owned();
        one.locator = "content/pages/a-new-post.md".to_owned();
        assert_eq!(encode_new(&one, &[]), encode_new(&item(), &[]));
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
            let text = encode_new(&one, &[]);
            assert!(text.contains(written), "{title}: {text}");
        }
    }
}
