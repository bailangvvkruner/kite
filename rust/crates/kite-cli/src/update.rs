//! `PUT /api/v1/contents/{id}`: an edit is an identity, a revision and a draft.
//!
//! Three things arrive and none of them is optional. The **identity** says which
//! item is being edited. The **revision**, in `If-Match`, says which version the
//! edit was made against: without it the only default would be "overwrite
//! whatever is there", which is how a lost edit happens, so a request without
//! one is refused rather than guessed at. The **draft** carries what the author
//! is asking for, and every field the store owns -- when it was made, where it
//! lives, what kind it is -- is taken from the file rather than from the request.
//!
//! The kind is checked rather than ignored: moving a post to another type is a
//! move, and an update that quietly did it would leave the item at an address it
//! could not be read back from. What the author *can* change is everything else,
//! and the file keeps the shape it had, so the diff of a one word fix is one
//! line.

use std::fs;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kite_site::codec;
use kite_site::frontmatter;
use kite_site::item::{self, Item};
use kite_site::paths;
use kite_site::scan;
use kite_site::types::Kind;

use crate::api;
use crate::contents::{State, internal};
use crate::create;
use crate::draft::{self, Draft};
use crate::settings::write_atomically;
use crate::url::Resolver;
use crate::wire;

/// `PUT /api/v1/contents/{id}`.
pub async fn put(state: &State, headers: &HeaderMap, id: &str, body: Body) -> Response {
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }
    let revision = match require_if_match(headers) {
        Ok(revision) => revision,
        Err(refusal) => return *refusal,
    };
    let draft = match draft::read(body).await {
        Ok(draft) => draft,
        Err((status, message)) => return api::fail(status, "invalid_request", &message),
    };

    let project = state.project().await;
    let (entries, _problems) = scan::scan(&project.root, &project.kinds);
    let located: Vec<Item> = entries.into_iter().map(|entry| entry.item).collect();
    let Some(existing) = located.iter().find(|item| item.id == id) else {
        // The sentence names the id the caller sent, as the read model's own
        // error does, because that is what the client is looking for.
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("content: not found: {id}"),
        );
    };
    if !draft.kind.is_empty() && draft.kind != existing.kind {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "kind",
            "an update cannot change the kind",
        );
    }
    let Some(kind) = project.kinds.iter().find(|kind| kind.kind == existing.kind) else {
        return internal(anyhow::anyhow!(
            "file store: unknown content kind {:?}",
            existing.kind
        ));
    };

    let mut item = item_of(&draft, existing);
    let exists = |locator: &str| project.root.join(locator).exists();
    if let Err(refusal) = create::settle(&located, kind, &mut item, Some(existing), &exists) {
        return refusal.response();
    }

    let source = paths::source_path(kind, &item.locator);
    let current = match fs::read(project.root.join(&source)) {
        Ok(current) => current,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // The item is in the read model and not on disk: the index is
            // ahead of the files, which is a stale read model rather than a
            // missing item worth creating.
            return api::fail(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("content: not found: {} does not exist", item.locator),
            );
        }
        Err(err) => {
            return internal(anyhow::anyhow!("file store: read {source}: {err}"));
        }
    };

    let current_revision = item::revision(&current);
    if !revision.is_empty() && revision != current_revision {
        return conflict(kind, existing, &current, &revision, &project.resolver);
    }

    // Only a file that keeps an `updated_at` gets one: adding the line to a
    // file that never had it would turn a one word fix into a two line diff.
    if declares(&current) {
        item.updated_at = (create::now_millis() / 1000) as i64;
    }

    if let Some(message) = create::invalid(&item) {
        return api::fail(StatusCode::BAD_REQUEST, "invalid_request", &message);
    }

    let data = match codec::encode(&item, &kind.taxonomies, &current) {
        Ok(data) => data,
        Err(reason) => return internal(anyhow::anyhow!("{reason}")),
    };
    if let Err(err) = write_atomically(&project.root, &source, &data) {
        return internal(anyhow::anyhow!("file store: write {source}: {err}"));
    }

    // The answer describes the file as it now stands rather than the item that
    // was asked for: what a save wrote and what a reader will see are the same
    // bytes, or one of them is wrong.
    let stored = match item::decode(kind, &item.locator, &source, &data) {
        Ok(stored) => stored,
        Err(reason) => return internal(anyhow::anyhow!("file store: read {source}: {reason}")),
    };
    let out = wire::item_from(&stored, &project.resolver);
    match api::succeed(&out) {
        Ok(mut response) => match tag(&stored.revision) {
            Ok(etag) => {
                response.headers_mut().insert(header::ETAG, etag);
                response
            }
            Err(err) => internal(err.into()),
        },
        Err(err) => internal(err.into()),
    }
}

/// The revision an edit claims to be made against, spelled the way a client
/// sends it: a strong entity tag, which may or may not arrive quoted.
///
/// The refusal is boxed because it is the answer, not a detail about one: a
/// `Response` is far larger than the revision it is competing with.
pub(crate) fn require_if_match(headers: &HeaderMap) -> Result<String, Box<Response>> {
    let raw = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim();
    if raw.is_empty() {
        return Err(Box::new(api::fail_field(
            StatusCode::PRECONDITION_REQUIRED,
            "invalid_request",
            "If-Match",
            "send the revision this edit was made against",
        )));
    }
    if raw == "*" {
        return Err(Box::new(api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "If-Match",
            "* would overwrite whatever is there; send a revision",
        )));
    }
    Ok(raw.trim_matches('"').to_owned())
}

/// Whether the file keeps an `updated_at` of its own.
fn declares(current: &[u8]) -> bool {
    frontmatter::Document::parse(current).is_ok_and(|doc| doc.declares("updated_at"))
}

/// One draft as the file will hold it. What the store owns is not the draft's
/// to say: the identity, the address, the kind and the creation time come from
/// the file, and `If-Match` carried the revision.
fn item_of(draft: &Draft, existing: &Item) -> Item {
    Item {
        path: String::new(),
        locator: existing.locator.clone(),
        kind: existing.kind.clone(),
        id: existing.id.clone(),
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
            .map(|(key, value)| (key.clone(), create::yaml_of(value)))
            .collect(),
        created_at: existing.created_at,
        updated_at: 0,
        published_at: draft.published_at.map(|instant| instant.unix),
        published_at_nanos: draft.published_at.map_or(0, |instant| instant.nanos),
        // A save that does not mention `deleted_at` is not a restore, and the
        // file keeps only the keys the item has: the line is taken out, which
        // is the same thing the Go side does.
        deleted_at: None,
        body: draft.body.clone(),
        revision: String::new(),
    }
}

/// The 409 answer: what the caller expected, what is on disk now, and the item
/// itself, so an editor can show the two versions side by side.
pub(crate) fn conflict(
    kind: &Kind,
    existing: &Item,
    current: &[u8],
    expected: &str,
    resolver: &Resolver,
) -> Response {
    let theirs = match item::decode(kind, &existing.locator, &existing.locator, current) {
        Ok(theirs) => wire::item_from(&theirs, resolver),
        Err(reason) => return internal(anyhow::anyhow!("{reason}")),
    };
    let actual = theirs.summary.revision.clone();
    let body = ConflictBody {
        error: Error {
            code: "conflict",
            message: "this item changed since it was loaded",
        },
        conflict: Conflict {
            expected_revision: expected.to_owned(),
            actual_revision: actual.clone(),
            theirs: Some(theirs),
        },
    };
    let payload = match serde_json::to_vec(&body) {
        Ok(payload) => payload,
        Err(err) => return internal(err.into()),
    };
    let payload = {
        let mut payload = payload;
        payload.push(b'\n');
        wire::go_escape(&payload)
    };
    let etag = match tag(&actual) {
        Ok(etag) => etag,
        Err(err) => return internal(err.into()),
    };
    (
        StatusCode::CONFLICT,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::ETAG, etag.to_str().unwrap_or_default()),
        ],
        payload,
    )
        .into_response()
}

pub(crate) fn tag(
    revision: &str,
) -> Result<header::HeaderValue, axum::http::header::InvalidHeaderValue> {
    header::HeaderValue::from_str(&format!("\"{revision}\""))
}

#[derive(serde::Serialize)]
struct ConflictBody {
    error: Error,
    conflict: Conflict,
}

#[derive(serde::Serialize)]
struct Error {
    code: &'static str,
    message: &'static str,
}

#[derive(serde::Serialize)]
struct Conflict {
    expected_revision: String,
    actual_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    theirs: Option<wire::Item>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kite_site::dump::quoted;
    use serde_json::Value as Json;

    fn headers(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::IF_MATCH, value.parse().unwrap());
        headers
    }

    #[test]
    fn a_revision_arrives_with_or_without_its_quotes() {
        assert_eq!(
            require_if_match(&headers("\"sha256:abc\"")).ok(),
            Some("sha256:abc".to_owned())
        );
        assert_eq!(
            require_if_match(&headers("sha256:abc")).ok(),
            Some("sha256:abc".to_owned())
        );
    }

    #[test]
    fn a_request_with_no_revision_is_asked_for_one() {
        let status = require_if_match(&HeaderMap::new()).err().unwrap().status();
        assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    }

    #[test]
    fn a_star_is_refused_rather_than_taken_for_an_overwrite() {
        let refusal = require_if_match(&headers("*")).err().unwrap();
        assert_eq!(refusal.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn the_store_owns_the_identity_the_address_and_the_creation_time() {
        let existing = Item {
            path: String::new(),
            locator: "content/posts/kept".to_owned(),
            kind: "post".to_owned(),
            id: "01J".to_owned(),
            slug: "kept".to_owned(),
            title: "Kept".to_owned(),
            status: "draft".to_owned(),
            locale: String::new(),
            aliases: Vec::new(),
            taxonomies: Vec::new(),
            meta: Vec::new(),
            created_at: 1_700_000_000,
            updated_at: 0,
            published_at: None,
            published_at_nanos: 0,
            deleted_at: None,
            body: String::new(),
            revision: String::new(),
        };
        let draft = Draft {
            kind: String::new(),
            title: "New".to_owned(),
            slug: String::new(),
            status: "published".to_owned(),
            body: "Body".to_owned(),
            meta: serde_json::Map::new(),
            taxonomies: Default::default(),
            aliases: Vec::new(),
            locale: String::new(),
            published_at: None,
        };
        let item = item_of(&draft, &existing);
        assert_eq!(item.id, "01J");
        assert_eq!(item.kind, "post");
        assert_eq!(item.created_at, 1_700_000_000);
        assert_eq!(item.updated_at, 0, "an edit does not invent one");
        assert_eq!(item.title, "New");
        assert_eq!(item.body, "Body");
    }

    #[test]
    fn a_field_the_studio_sent_stays_the_value_it_sent() {
        let value = Json::from("a value");
        assert_eq!(
            create::yaml_of(&value),
            serde_yaml::Value::String("a value".to_owned())
        );
        assert_eq!(quoted("x"), "\"x\"");
    }
}
