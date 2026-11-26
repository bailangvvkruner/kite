//! `POST /api/v1/contents`: the first route that writes an item.
//!
//! What a create decides is small and every part of it is a contract:
//!
//! * the **identity**, a ULID minted here rather than offered by the client;
//! * the **address**, a file or a bundle directory under the kind's own folder,
//!   chosen so that neither the slug nor the path is already taken;
//! * the **slug**, which is the author's if they typed one and Kite's own
//!   otherwise;
//! * the **timestamps**, of which a brand new file records only when it was
//!   made;
//! * and the **bytes**, written in one fixed order because the file did not
//!   exist before (a file that does is edited in place, which is a different
//!   job for the codec).
//!
//! A slug the author typed is their URL, so a collision there is refused rather
//! than quietly altered. A slug derived from the title is Kite's own, so it is
//! suffixed until it is free, and the folder follows the slug, because a bundle
//! being placed for the first time is placed where its URL says.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kite_site::codec;
use kite_site::dump::quoted;
use kite_site::item::{self, Item};
use kite_site::paths;
use kite_site::scan;
use kite_site::types::Kind;
use rand::RngCore;
use serde_json::Value as Json;

use crate::api;
use crate::api::PREFIX;
use crate::contents::{State, internal};
use crate::draft::{self, Draft};
use crate::settings::write_atomically;
use crate::wire;

/// The most names [`first_free`] will try before giving up on a title.
const MAX_FREE_NAMES: usize = 1000;

/// `POST /api/v1/contents`.
pub async fn post(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }
    let draft = match draft::read(body).await {
        Ok(draft) => draft,
        Err((status, message)) => return api::fail(status, "invalid_request", &message),
    };
    if draft.kind.is_empty() {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "kind",
            "kind is required",
        );
    }
    let project = state.project().await;
    let Some(kind) = project.kinds.iter().find(|kind| kind.kind == draft.kind) else {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "kind",
            &format!("unknown kind: {}", draft.kind),
        );
    };
    // A create must not carry If-Match: there is nothing yet to match, and
    // honoring it would mean inventing a version the client never saw.
    if headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        != ""
    {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "If-Match",
            "a create has nothing to match; omit the header",
        );
    }

    let made = now_millis();
    let mut item = item_of(&draft, kind, new_id(made));

    let (entries, _problems) = scan::scan(&project.root, &project.kinds);
    let located: Vec<Item> = entries.into_iter().map(|entry| entry.item).collect();
    let exists = |locator: &str| project.root.join(locator).exists();
    if let Err(refusal) = settle(&located, kind, &mut item, None, &exists) {
        return refusal.response();
    }

    // A new file records when it was made and nothing else: `updated_at` is only
    // maintained for a file that already declares the key, which is a rule the
    // update path inherits when it arrives.
    item.created_at = (made / 1000) as i64;

    if let Some(message) = invalid(&item) {
        return api::fail(StatusCode::BAD_REQUEST, "invalid_request", &message);
    }

    let source = paths::source_path(kind, &item.locator);
    let data = codec::encode_new(&item, &kind.taxonomies);
    if let Err(err) = write_atomically(&project.root, &source, &data) {
        return internal(anyhow::anyhow!("file store: write {source}: {err}"));
    }

    // The answer describes the item as the file now holds it, which is how the
    // Go side reads it back too: a title left empty is answered as the slug the
    // file was given, and an item with no update time is answered with its
    // creation one.
    let stored = match item::decode(kind, &item.locator, &source, &data) {
        Ok(stored) => stored,
        Err(reason) => return internal(anyhow::anyhow!("file store: read {source}: {reason}")),
    };
    let out = wire::item_from(&stored, &project.resolver);
    match created(&out) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}

/// The 201 answer: the item, where it now lives, and the revision it can be
/// edited against.
fn created(item: &wire::Item) -> Result<Response, serde_json::Error> {
    let mut body = serde_json::to_vec(item)?;
    body.push(b'\n');
    // The tags the Go side sends, spelled the way it spells them: a revision
    // quotes itself, because an entity tag that is not quoted is not one.
    let etag = format!("\"{}\"", item.summary.revision);
    let location = format!("{PREFIX}/contents/{}", item.summary.id);
    Ok((
        StatusCode::CREATED,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::ETAG, etag.as_str()),
            (header::LOCATION, location.as_str()),
        ],
        wire::go_escape(&body),
    )
        .into_response())
}

/// One draft as the store will hold it. What the server owns starts empty: the
/// address is [`settle`]'s to choose, the timestamps are the clock's, and the
/// revision is the bytes'.
fn item_of(draft: &Draft, kind: &Kind, id: String) -> Item {
    Item {
        path: String::new(),
        locator: String::new(),
        kind: kind.kind.clone(),
        id,
        slug: draft.slug.clone(),
        title: draft.title.clone(),
        status: draft.status.clone(),
        locale: draft.locale.clone(),
        aliases: draft.aliases.clone(),
        taxonomies: draft
            .taxonomies
            .iter()
            .map(|(name, terms)| (name.clone(), terms.clone()))
            .collect(),
        meta: draft
            .meta
            .iter()
            .map(|(key, value)| (key.clone(), yaml_of(value)))
            .collect(),
        created_at: 0,
        updated_at: 0,
        published_at: draft.published_at.map(|instant| instant.unix),
        published_at_nanos: draft.published_at.map_or(0, |instant| instant.nanos),
        deleted_at: None,
        body: draft.body.clone(),
        revision: String::new(),
    }
}

/// A draft's metadata as the YAML codec writes it.
///
/// A number stays a number and a null stays a null: the codec drops a null key
/// on the way out, so a field the studio cleared leaves no line behind.
pub(crate) fn yaml_of(value: &Json) -> serde_yaml::Value {
    use serde_yaml::Value;
    match value {
        Json::Null => Value::Null,
        Json::Bool(flag) => Value::Bool(*flag),
        Json::Number(number) => match (number.as_i64(), number.as_u64()) {
            (Some(whole), _) => Value::from(whole),
            (None, Some(whole)) => Value::from(whole),
            _ => Value::from(number.as_f64().unwrap_or_default()),
        },
        Json::String(text) => Value::String(text.clone()),
        Json::Array(items) => Value::Sequence(items.iter().map(yaml_of).collect()),
        Json::Object(entries) => Value::Mapping(
            entries
                .iter()
                .map(|(key, value)| (Value::String(key.clone()), yaml_of(value)))
                .collect(),
        ),
    }
}

/// Why an item could not be placed.
#[derive(Debug)]
pub enum Refusal {
    /// A slug the author typed is already somebody else's URL.
    Slug(String),
    /// Every name this title could take is in use.
    NoName(String),
}

impl Refusal {
    pub(crate) fn response(self) -> Response {
        match self {
            Refusal::Slug(message) => {
                api::fail(StatusCode::BAD_REQUEST, "invalid_request", &message)
            }
            Refusal::NoName(message) => internal(anyhow::anyhow!(message)),
        }
    }
}

/// Decides where an item's bytes live and what slug they carry.
///
/// The read model requires (kind, slug, locale) to be unique, so a collision is
/// resolved here, before anything is written. Finding it afterwards would leave
/// a file on disk that the index refuses to load, and the request that wrote it
/// would report the item it had just created as missing.
pub fn settle(
    located: &[Item],
    kind: &Kind,
    item: &mut Item,
    stored: Option<&Item>,
    exists: &dyn Fn(&str) -> bool,
) -> Result<(), Refusal> {
    // The ID identifies the item, but the locator is its physical address.
    // Both are consulted: a known ID wins, and a caller-supplied locator covers
    // the case of adopting a file that exists but carries no ID yet.
    if let Some(stored) = stored {
        item.locator = stored.locator.clone();
    }

    let (kind_name, locale) = (item.kind.clone(), item.locale.clone());
    // The item being written does not hold its own slug: the file is where it
    // is, and a save that keeps the address must not be refused for the address
    // it already has.
    let own = item.id.clone();
    let holder = |slug: &str| {
        located
            .iter()
            .find(|other| {
                other.id != own
                    && other.kind == kind_name
                    && other.slug == slug
                    && other.locale == locale
            })
            .map(|other| other.locator.as_str())
    };
    let slug_free = |candidate: &str| holder(candidate).is_none();

    if !item.slug.is_empty() {
        // A collision this write did not create must not block an unrelated
        // edit: the file already sits there under that slug, and refusing the
        // save would leave the author no way to change anything else about it.
        let kept =
            stored.is_some_and(|stored| stored.slug == item.slug && stored.locale == item.locale);
        if let Some(at) = holder(&item.slug)
            && !kept
        {
            return Err(Refusal::Slug(format!(
                "content: invalid: slug {} is already used by {at}",
                quoted(&item.slug)
            )));
        }
        if item.locator.is_empty() {
            let key = free_key(kind, &item.slug, None, exists)?;
            item.locator = paths::locator_for(kind, &key);
        }
        return Ok(());
    }

    let base = key_base(&item.title);

    // An item that already has an address keeps it: slug and path are
    // independent, and a retitled post must not move.
    if !item.locator.is_empty() {
        item.slug = first_free(&base, &slug_free)?;
        return Ok(());
    }

    let key = free_key(kind, &base, Some(&slug_free), exists)?;
    item.slug = key.clone();
    item.locator = paths::locator_for(kind, &key);
    Ok(())
}

/// The name a candidate slug is stored under: the slug itself, and `untitled`
/// when a title offers no letters to make one of.
fn key_base(text: &str) -> String {
    let slug = paths::slugify(text);
    if slug.is_empty() {
        paths::UNTITLED.to_owned()
    } else {
        slug
    }
}

/// Picks an unused bundle directory or file name for an item.
///
/// A key is only free when the slug it would yield is free too, when `slug_free`
/// says so, and when no file is already at the address it would take.
fn free_key(
    kind: &Kind,
    slug: &str,
    slug_free: Option<&dyn Fn(&str) -> bool>,
    exists: &dyn Fn(&str) -> bool,
) -> Result<String, Refusal> {
    let base = key_base(slug);
    first_free(&base, &|candidate| {
        slug_free.is_none_or(|slug_free| slug_free(candidate))
            && !exists(&paths::locator_for(kind, candidate))
    })
}

/// Walks `base`, `base-2`, `base-3` and so on, returning the first candidate the
/// caller accepts.
fn first_free(base: &str, ok: &dyn Fn(&str) -> bool) -> Result<String, Refusal> {
    for place in 0..MAX_FREE_NAMES {
        let candidate = match place {
            0 => base.to_owned(),
            place => format!("{base}-{}", place + 1),
        };
        if ok(&candidate) {
            return Ok(candidate);
        }
    }
    Err(Refusal::NoName(format!(
        "file store: no free name for {}",
        quoted(base)
    )))
}

/// The rules the store applies to an item before it is written.
///
/// They are the Go side's, in its order, because the sentence a caller is
/// refused with names the field that is wrong. The id is checked for its syntax
/// there as well; here it is minted a few lines above, so only its presence can
/// be asked about.
pub(crate) fn invalid(item: &Item) -> Option<String> {
    const PREFIX: &str = "content: invalid: ";
    if item.id.is_empty() {
        return Some(format!("{PREFIX}id is required"));
    }
    if item.kind.is_empty() {
        return Some(format!("{PREFIX}{}: kind is required", item.id));
    }
    if item.slug.is_empty() {
        return Some(format!("{PREFIX}{}: slug is required", item.id));
    }
    if !matches!(
        item.status.as_str(),
        "draft" | "scheduled" | "published" | "archived"
    ) {
        return Some(format!(
            "{PREFIX}{}: unknown status {}",
            item.id,
            quoted(&item.status)
        ));
    }
    if item.status == "scheduled" && item.published_at.is_none() {
        return Some(format!(
            "{PREFIX}{}: scheduled status requires published_at",
            item.id
        ));
    }
    None
}

/// A new identity: the alphabet a ULID is written in, and the shape it has —
/// milliseconds since the epoch, then randomness.
pub(crate) fn new_id(millis: u64) -> String {
    new_id_with(millis, &mut rand::rngs::OsRng)
}

fn new_id_with(millis: u64, random: &mut impl RngCore) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut out = String::with_capacity(26);
    // Fifty bits of room for a forty-eight bit timestamp: the top character
    // never leaves the first eight, which is what makes the text sortable by
    // time.
    for place in (0..10).rev() {
        out.push(ALPHABET[((millis >> (place * 5)) & 31) as usize] as char);
    }
    let mut bits = [0u8; 10];
    random.fill_bytes(&mut bits);
    let mut entropy: u128 = 0;
    for byte in bits {
        entropy = (entropy << 8) | u128::from(byte);
    }
    for place in (0..16).rev() {
        out.push(ALPHABET[((entropy >> (place * 5)) & 31) as usize] as char);
    }
    out
}

pub(crate) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kite_site::types::Layout;

    fn post() -> Kind {
        Kind {
            kind: "post".to_owned(),
            dir: "posts".to_owned(),
            layout: Layout::Bundle,
            taxonomies: vec!["tags".to_owned()],
            route: "/posts/:slug".to_owned(),
            ..Kind::default()
        }
    }

    fn page() -> Kind {
        Kind {
            kind: "page".to_owned(),
            dir: "pages".to_owned(),
            layout: Layout::Single,
            ..Kind::default()
        }
    }

    fn draft(title: &str) -> Draft {
        Draft {
            kind: "post".to_owned(),
            title: title.to_owned(),
            slug: String::new(),
            status: "draft".to_owned(),
            body: String::new(),
            meta: serde_json::Map::new(),
            taxonomies: Default::default(),
            aliases: Vec::new(),
            locale: String::new(),
            published_at: None,
        }
    }

    fn placed(kind: &Kind, title: &str) -> Item {
        let mut item = item_of(&draft(title), kind, new_id_with(0, &mut Zero));
        settle(&[], kind, &mut item, None, &|_| false).expect("settles");
        item
    }

    /// Randomness that is not: a test about where a file goes must not depend on
    /// the identity it is given.
    struct Zero;

    impl RngCore for Zero {
        fn next_u32(&mut self) -> u32 {
            0
        }
        fn next_u64(&mut self) -> u64 {
            0
        }
        fn fill_bytes(&mut self, dest: &mut [u8]) {
            dest.fill(0);
        }
        fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand::Error> {
            dest.fill(0);
            Ok(())
        }
    }

    #[test]
    fn a_new_identity_is_the_text_a_ulid_is_written_in() {
        let id = new_id(1_766_000_000_000);
        assert_eq!(id.len(), 26);
        assert!(
            id.chars()
                .all(|ch| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&(ch as u8))),
            "{id}"
        );
        // The first ten characters are the timestamp, so the text sorts by it.
        let millis = |text: &str| {
            text.bytes()
                .take(10)
                .fold(0u64, |whole, byte| (whole << 5) | u64::from(decode(byte)))
        };
        assert_eq!(millis(&id), 1_766_000_000_000);
        assert!(millis(&new_id(1_766_000_000_001)) > millis(&id));
        // And two items made in the same millisecond are still two items.
        assert_ne!(
            new_id_with(7, &mut rand::rngs::OsRng),
            new_id_with(7, &mut rand::rngs::OsRng)
        );
    }

    fn decode(byte: u8) -> u32 {
        b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"
            .iter()
            .position(|candidate| *candidate == byte)
            .expect("an alphabet character") as u32
    }

    #[test]
    fn a_title_decides_the_folder_and_the_slug_together() {
        let item = placed(&post(), "A very: odd #title");
        assert_eq!(item.slug, "a-very-odd-title");
        assert_eq!(item.locator, "content/posts/a-very-odd-title");
        assert_eq!(
            paths::source_path(&post(), &item.locator),
            "content/posts/a-very-odd-title/index.md"
        );
        assert_eq!(placed(&page(), "A page").locator, "content/pages/a-page.md");
    }

    #[test]
    fn a_title_with_no_letters_is_untitled() {
        for title in ["", "   ", "---", "!!!"] {
            let item = placed(&post(), title);
            assert_eq!(item.slug, "untitled", "{title:?}");
            assert_eq!(item.locator, "content/posts/untitled", "{title:?}");
        }
    }

    #[test]
    fn a_taken_title_takes_the_next_number() {
        let first = placed(&post(), "Same title");
        let mut second = item_of(&draft("Same title"), &post(), new_id_with(1, &mut Zero));
        settle(&[first], &post(), &mut second, None, &|_| false).expect("settles");
        assert_eq!(second.slug, "same-title-2");
        assert_eq!(second.locator, "content/posts/same-title-2");
    }

    #[test]
    fn a_folder_that_is_already_on_disk_is_not_reused() {
        // A directory nobody has indexed yet -- a bundle being adopted, or one
        // whose front matter does not decode -- is still an address in use.
        let mut item = item_of(&draft("Taken"), &post(), new_id_with(2, &mut Zero));
        let taken = |locator: &str| locator == "content/posts/taken";
        settle(&[], &post(), &mut item, None, &taken).expect("settles");
        assert_eq!(item.slug, "taken-2");
        assert_eq!(item.locator, "content/posts/taken-2");
    }

    #[test]
    fn a_slug_the_author_typed_is_kept_although_the_file_is_named_by_it() {
        let mut typed = draft("A new post");
        typed.slug = "Hello World".to_owned();
        let mut item = item_of(&typed, &post(), new_id_with(3, &mut Zero));
        settle(&[], &post(), &mut item, None, &|_| false).expect("settles");
        // The slug is the URL the author asked for; the file is named the way a
        // file is named. Nothing silently rewrites what they typed.
        assert_eq!(item.slug, "Hello World");
        assert_eq!(item.locator, "content/posts/hello-world");
    }

    #[test]
    fn a_slug_somebody_else_has_is_refused_and_the_refusal_names_its_home() {
        let taken = placed(&post(), "A new post");
        let mut typed = draft("Other");
        typed.slug = "a-new-post".to_owned();
        let mut item = item_of(&typed, &post(), new_id_with(4, &mut Zero));
        match settle(&[taken], &post(), &mut item, None, &|_| false) {
            Err(Refusal::Slug(message)) => assert_eq!(
                message,
                "content: invalid: slug \"a-new-post\" is already used by content/posts/a-new-post"
            ),
            Ok(()) => panic!("a taken slug was handed out"),
            Err(Refusal::NoName(message)) => panic!("{message}"),
        }
    }

    #[test]
    fn the_same_slug_in_another_locale_is_a_different_item() {
        let mut english = draft("A new post");
        let mut taken = item_of(&english, &post(), new_id_with(5, &mut Zero));
        settle(&[], &post(), &mut taken, None, &|_| false).expect("settles");
        english.locale = "zh-CN".to_owned();
        english.slug = "a-new-post".to_owned();
        let mut item = item_of(&english, &post(), new_id_with(6, &mut Zero));
        // The other locale's file is on disk at that address, so the folder has
        // to move even though the slug is free in this locale.
        let taken_locator = taken.locator.clone();
        let taken_file = |locator: &str| locator == taken_locator;
        settle(&[taken], &post(), &mut item, None, &taken_file).expect("settles");
        // Only the folder moves: the slug is the address the author asked for,
        // and the read model keeps it unique per locale, not per file.
        assert_eq!(item.slug, "a-new-post");
        assert_eq!(item.locator, "content/posts/a-new-post-2");
    }

    #[test]
    fn an_item_that_cannot_be_written_says_which_field_is_wrong() {
        let mut broken = placed(&post(), "A post");
        broken.status = "bogus".to_owned();
        assert_eq!(
            invalid(&broken).unwrap(),
            format!("content: invalid: {}: unknown status \"bogus\"", broken.id)
        );
        broken.status = "scheduled".to_owned();
        assert_eq!(
            invalid(&broken).unwrap(),
            format!(
                "content: invalid: {}: scheduled status requires published_at",
                broken.id
            )
        );
        broken.status = "draft".to_owned();
        assert_eq!(invalid(&broken), None);
    }

    #[test]
    fn metadata_reaches_the_file_as_the_yaml_it_was_written_from() {
        let mut item = placed(&post(), "Meta");
        // An identity with letters in it, as a ULID has: one made only of digits
        // reads back as a number and is quoted for it.
        item.id = "01KDQ4M8XN9V2T7B5C3E1F0G4H".to_owned();
        item.meta = vec![
            ("deep".to_owned(), yaml_of(&serde_json::json!({"x": 1}))),
            ("weight".to_owned(), yaml_of(&serde_json::json!(3))),
            ("keep".to_owned(), yaml_of(&serde_json::json!("yes"))),
            ("list".to_owned(), yaml_of(&serde_json::json!(["a", "b"]))),
            ("gone".to_owned(), yaml_of(&serde_json::json!(null))),
        ];
        let text = String::from_utf8(codec::encode_new(&item, &post().taxonomies)).unwrap();
        let expected = format!(
            "---\nid: {}\ntitle: Meta\nslug: meta\nstatus: draft\ndeep:\n  x: 1\nkeep: \"yes\"\nlist:\n  - a\n  - b\nweight: 3\n---\n",
            item.id
        );
        assert_eq!(text, expected);
    }
}
