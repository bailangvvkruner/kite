//! One source file turned into the item the index would record.
//!
//! This is `codec.Decode` plus `scan.Load`: everything decided here is read
//! back by the renderer and the admin, so a difference that survives to the
//! index is a difference a reader would eventually see.

use serde_yaml::Value;
use sha2::{Digest, Sha256};

use crate::frontmatter::Document;
use crate::time;
use crate::types::{Kind, Layout};

/// The keys the codec owns. Anything else in the front matter is the item's
/// own metadata, carried through untouched.
const RESERVED: &[&str] = &[
    "id",
    "title",
    "slug",
    "status",
    "created_at",
    "updated_at",
    "published_at",
    "deleted_at",
    "aliases",
    "locale",
    "date",
    "lastmod",
    "draft",
];

/// A date written the Hugo way means what it means to Hugo.
const LEGACY_DATE: &str = "date";
const LEGACY_LASTMOD: &str = "lastmod";
const LEGACY_DRAFT: &str = "draft";

/// Hugo keeps a hand-written summary; with no description to contradict it, it
/// is read as one, and written back as one.
const DESCRIPTION: &str = "description";
const LEGACY_SUMMARY: &str = "summary";

/// One item, as far as its source file decides it.
pub struct Item {
    pub path: String,
    pub locator: String,
    pub kind: String,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub status: String,
    pub locale: String,
    pub aliases: Vec<String>,
    pub taxonomies: Vec<(String, Vec<String>)>,
    pub meta: Vec<(String, Value)>,
    pub created_at: i64,
    pub updated_at: i64,
    pub published_at: Option<i64>,
    /// The fraction of a second `published_at` names, in nanoseconds.
    ///
    /// The index keeps whole seconds; the fraction is kept so that a file
    /// written back says what it was given, which is what the Go side's
    /// `time.Time` does. Zero for an instant that names none.
    pub published_at_nanos: u32,
    pub deleted_at: Option<i64>,
    pub body: String,
    /// The source bytes' own hash, so that a change shows up in the index
    /// whatever the mtime says.
    pub revision: String,
}

/// Reads one source file. `locator` is where the item lives, which for a
/// bundle is its directory and for a single file is the file.
pub fn decode(kind: &Kind, locator: &str, path: &str, data: &[u8]) -> Result<Item, String> {
    let doc = Document::parse(data).map_err(|err| format!("{path}: {err}"))?;

    let mut id = doc.string("id");
    let mut slug = doc.string("slug");
    let mut title = doc.string("title");
    if slug.is_empty() {
        slug = default_slug(kind, locator);
    }
    if title.is_empty() {
        title = slug.clone();
    }
    if id.is_empty() {
        // Not an error here: the dump says which files still need a visit from
        // `kite doctor --fix-ids`, and the index refuses them on its own terms.
        id.clear();
    }

    let status = decode_status(&doc);
    let created_at = first_time(&doc, &["created_at", LEGACY_DATE]);
    let mut updated_at = first_time(&doc, &["updated_at", LEGACY_LASTMOD]);
    if updated_at == 0 {
        updated_at = created_at;
    }
    let published = first_stamp(&doc, &["published_at", LEGACY_DATE]);

    Ok(Item {
        path: path.to_owned(),
        locator: locator.to_owned(),
        kind: kind.kind.clone(),
        id,
        slug,
        title,
        status: status.to_owned(),
        locale: doc.string("locale"),
        aliases: doc.strings("aliases"),
        taxonomies: decode_taxonomies(&doc, kind),
        meta: decode_meta(&doc, kind),
        created_at,
        updated_at,
        published_at: published.map(|(unix, _)| unix),
        published_at_nanos: published.map_or(0, |(_, nanos)| nanos),
        deleted_at: first_time(&doc, &["deleted_at"]).into_non_zero(),
        body: body_of(doc.body()),
        revision: revision(data),
    })
}

/// The body as the Go side reads one: a document is lines, and a line carries
/// no line ending of its own.
///
/// The region's line ending is the one its *first* line ends with. A file Kite
/// laid out begins that region with the blank line after the front matter, so
/// the ending is the writer's and a body pasted from Windows is read back with
/// plain newlines. A region that starts with text -- a file with no front
/// matter, or one whose body begins on the closing delimiter's next line --
/// keeps the ending it spells, carriage returns and all.
fn body_of(region: &str) -> String {
    let eol = match region.find('\n') {
        Some(at) if at > 0 && region.as_bytes()[at - 1] == b'\r' => "\r\n",
        _ => "\n",
    };
    let lines: Vec<&str> = region
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    lines.join(eol).trim_matches(['\r', '\n']).to_owned()
}

/// `sha256:` and the digest, which is what the Go side derives from the same
/// bytes.
fn revision(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn decode_status(doc: &Document) -> &'static str {
    let status = doc.string("status");
    match status.as_str() {
        "draft" => "draft",
        "scheduled" => "scheduled",
        "published" => "published",
        "archived" => "archived",
        // A file Hugo calls a draft is one here too.
        _ => match doc.get(LEGACY_DRAFT) {
            Some(Value::Bool(true)) => "draft",
            _ => "published",
        },
    }
}

fn decode_taxonomies(doc: &Document, kind: &Kind) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for name in &kind.taxonomies {
        let mut terms = doc.strings(name);
        if terms.is_empty() {
            // One term written as a plain scalar is the common shorthand.
            let single = doc.string(name);
            if !single.is_empty() {
                terms.push(single);
            }
        }
        if terms.is_empty() {
            continue;
        }
        out.push((name.clone(), terms));
    }
    // By name, so that the order a site happened to declare its taxonomies in
    // does not decide the order the dump numbers them.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn decode_meta(doc: &Document, kind: &Kind) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for key in doc.keys() {
        if RESERVED.contains(&key.as_str()) || kind.taxonomies.contains(&key) {
            continue;
        }
        if let Some(value) = doc.get(&key) {
            out.push((key, value.clone()));
        }
    }
    // `summary` read as `description` goes away once the description is there,
    // or it would be read back as the description on the next pass.
    let summary = out
        .iter()
        .find(|(key, _)| key == LEGACY_SUMMARY)
        .and_then(|(_, value)| match value {
            Value::String(s) => Some(s.clone()),
            _ => None,
        });
    // Only when no description is there to be contradicted.
    if let Some(summary) = summary
        && !out.iter().any(|(key, _)| key == DESCRIPTION)
    {
        out.retain(|(key, _)| key != LEGACY_SUMMARY);
        out.push((DESCRIPTION.to_owned(), Value::String(summary)));
    }
    // By name, because the item's metadata is a mapping and a mapping has no
    // order of its own once it is read.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// A slug from the file name when the front matter omits one.
fn default_slug(kind: &Kind, locator: &str) -> String {
    let name = locator.rsplit('/').next().unwrap_or(locator);
    if is_bundle(kind, locator) {
        name.to_owned()
    } else {
        name.strip_suffix(".md").unwrap_or(name).to_owned()
    }
}

/// A bundle's locator is its directory; a single file's locator is itself.
pub fn is_bundle(kind: &Kind, locator: &str) -> bool {
    kind.layout == Layout::Bundle && !is_markdown(locator)
}

/// The only source extension recognized today.
pub fn is_markdown(name: &str) -> bool {
    name.len() >= 3 && name[name.len() - 3..].eq_ignore_ascii_case(".md")
}

fn first_time(doc: &Document, keys: &[&str]) -> i64 {
    for key in keys {
        let Some(value) = doc.get(key) else { continue };
        if let Some(seconds) = value_time(value) {
            return seconds;
        }
    }
    0
}

/// The first of `keys` that names an instant, with the fraction of a second it
/// names: the same key [`first_time`] would take, read for both parts at once so
/// that a file written back says what it was given.
fn first_stamp(doc: &Document, keys: &[&str]) -> Option<(i64, u32)> {
    for key in keys {
        let Some(Value::String(text)) = doc.get(key) else {
            continue;
        };
        if let Some(seconds) = time::parse(text) {
            return Some((seconds, time::fraction(text)));
        }
    }
    None
}

fn value_time(value: &Value) -> Option<i64> {
    match value {
        // A YAML timestamp keeps its own meaning, and the text the layouts
        // accept is the text an author writes.
        Value::String(text) => time::parse(text),
        _ => None,
    }
}

/// Zero means "absent" throughout, the way a zero `time.Time` does.
trait NonZero {
    fn into_non_zero(self) -> Option<i64>;
}

impl NonZero for i64 {
    fn into_non_zero(self) -> Option<i64> {
        if self == 0 { None } else { Some(self) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post() -> Kind {
        Kind {
            kind: "post".to_owned(),
            dir: "posts".to_owned(),
            layout: Layout::Bundle,
            taxonomies: vec!["tags".to_owned(), "categories".to_owned()],
            route: "/posts/:slug".to_owned(),
            ..Kind::default()
        }
    }

    fn page() -> Kind {
        Kind {
            kind: "page".to_owned(),
            dir: "pages".to_owned(),
            layout: Layout::Single,
            taxonomies: Vec::new(),
            route: "/:slug".to_owned(),
            ..Kind::default()
        }
    }

    fn decode_text(kind: &Kind, locator: &str, text: &str) -> Item {
        decode(
            kind,
            locator,
            &format!("{locator}/index.md"),
            text.as_bytes(),
        )
        .expect("decodes")
    }

    #[test]
    fn the_slug_and_title_default_to_the_file_name() {
        let item = decode_text(&post(), "content/posts/hello", "---\nid: a\n---\n");
        assert_eq!(item.slug, "hello");
        assert_eq!(item.title, "hello");
        assert_eq!(item.status, "published");
        assert_eq!(item.kind, "post");
    }

    #[test]
    fn a_single_file_loses_its_extension_in_the_slug() {
        let item = decode_text(&page(), "content/pages/about.md", "---\nid: a\n---\n");
        assert_eq!(item.slug, "about");
    }

    #[test]
    fn a_draft_flag_from_hugo_is_a_draft() {
        let item = decode_text(&post(), "content/posts/a", "---\nid: a\ndraft: true\n---\n");
        assert_eq!(item.status, "draft");
        let kept = decode_text(
            &post(),
            "content/posts/a",
            "---\nid: a\ndraft: false\n---\n",
        );
        assert_eq!(kept.status, "published");
    }

    #[test]
    fn a_canonical_status_wins_over_the_flag() {
        let item = decode_text(
            &post(),
            "content/posts/a",
            "---\nid: a\nstatus: archived\ndraft: true\n---\n",
        );
        assert_eq!(item.status, "archived");
    }

    #[test]
    fn the_legacy_dates_fill_in_the_canonical_ones() {
        let item = decode_text(
            &post(),
            "content/posts/a",
            "---\nid: a\ndate: 2026-01-02T03:04:05Z\n---\n",
        );
        assert_eq!(item.created_at, 1_767_323_045);
        assert_eq!(
            item.updated_at, item.created_at,
            "an absent update time is the creation time"
        );
        assert_eq!(item.published_at, Some(1_767_323_045));
        assert_eq!(item.deleted_at, None);
    }

    #[test]
    fn a_term_written_once_is_a_list_of_one() {
        let item = decode_text(
            &post(),
            "content/posts/a",
            "---\nid: a\ntags: rust\ncategories: [Notes]\n---\n",
        );
        assert_eq!(
            item.taxonomies,
            vec![
                ("categories".to_owned(), vec!["Notes".to_owned()]),
                ("tags".to_owned(), vec!["rust".to_owned()]),
            ]
        );
    }

    #[test]
    fn the_reserved_keys_are_not_metadata_and_a_summary_becomes_a_description() {
        let item = decode_text(
            &post(),
            "content/posts/a",
            "---\nid: a\ntitle: T\nslug: s\nsummary: One line\npinned: true\n---\n",
        );
        let keys: Vec<&str> = item.meta.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["description", "pinned"]);
    }

    #[test]
    fn the_body_is_trimmed_of_the_blank_lines_around_it() {
        let item = decode_text(&post(), "content/posts/a", "---\nid: a\n---\n\nHello\n\n");
        assert_eq!(item.body, "Hello");
    }

    #[test]
    fn a_body_pasted_from_windows_is_read_back_with_plain_newlines() {
        // The blank line after the front matter ends the region's first line, so
        // the region's ending is the writer's.
        let item = decode_text(
            &post(),
            "content/posts/a",
            "---\nid: a\n---\n\none\r\ntwo\r\n",
        );
        assert_eq!(item.body, "one\ntwo");
    }

    #[test]
    fn a_file_with_no_front_matter_keeps_the_line_endings_it_spells() {
        let item = decode_text(&post(), "content/posts/a", "one\r\ntwo\r\n");
        assert_eq!(item.body, "one\r\ntwo");
        let item = decode_text(&post(), "content/posts/a", "one\ntwo\n");
        assert_eq!(item.body, "one\ntwo");
    }

    #[test]
    fn the_revision_is_the_hash_of_the_whole_file() {
        let item = decode_text(&post(), "content/posts/a", "---\nid: a\n---\n");
        assert!(item.revision.starts_with("sha256:"));
        assert_eq!(item.revision.len(), 7 + 64);
    }
}
