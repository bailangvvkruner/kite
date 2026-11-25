//! Taking an item out of the way, and putting it back.
//!
//! Both are one change to one file's front matter: `deleted_at` is written or
//! taken out, `updated_at` follows it, and nothing else about the item moves.
//! So the difference between a delete and a restore is one value, and this
//! module holds one function rather than a second copy of itself.

use std::fs;

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kite_site::codec;
use kite_site::item::{self, Item};
use kite_site::paths;
use kite_site::scan;

use crate::api;
use crate::contents::{State, internal};
use crate::create;
use crate::settings::write_atomically;
use crate::update::{conflict, require_if_match, tag};

/// A delete keeps the file and marks it: the trash is where a mistake waits to
/// be undone, not a directory that a copy of the post is made in.
pub async fn delete(state: &State, headers: &HeaderMap, id: &str) -> Response {
    change(state, headers, id, true).await
}

pub async fn restore(state: &State, headers: &HeaderMap, id: &str) -> Response {
    change(state, headers, id, false).await
}

async fn change(state: &State, headers: &HeaderMap, id: &str, deleted: bool) -> Response {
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

    let project = state.project().await;
    let (entries, _problems) = scan::scan(&project.root, &project.kinds);
    let located: Vec<Item> = entries.into_iter().map(|entry| entry.item).collect();
    let Some(existing) = located.iter().find(|item| item.id == id) else {
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("content: not found: {id}"),
        );
    };
    let Some(kind) = project.kinds.iter().find(|kind| kind.kind == existing.kind) else {
        return internal(anyhow::anyhow!(
            "file store: unknown content kind {:?}",
            existing.kind
        ));
    };

    let source = paths::source_path(kind, &existing.locator);
    let current = match fs::read(project.root.join(&source)) {
        Ok(current) => current,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return api::fail(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("content: not found: {} does not exist", existing.locator),
            );
        }
        Err(err) => {
            return internal(anyhow::anyhow!("file store: read {source}: {err}"));
        }
    };

    // A stale revision is refused before the state of the item is judged: the
    // caller is looking at a version of the file that is no longer there, so
    // "it is already deleted" would be an answer about a different version.
    let current_revision = item::revision(&current);
    if revision != current_revision {
        return conflict(kind, existing, &current, &revision, &project.resolver);
    }
    match (deleted, existing.deleted_at) {
        (true, Some(_)) => {
            return api::fail(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                &format!("content: invalid: {id} is already deleted"),
            );
        }
        (false, None) => {
            return api::fail(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                &format!("content: invalid: {id} is not deleted"),
            );
        }
        _ => {}
    }

    let now = (create::now_millis() / 1000) as i64;
    let mut item = existing.clone();
    item.deleted_at = deleted.then_some(now);
    item.updated_at = now;

    let data = match codec::encode(&item, &kind.taxonomies, &current) {
        Ok(data) => data,
        Err(reason) => return internal(anyhow::anyhow!("{reason}")),
    };
    if let Err(err) = write_atomically(&project.root, &source, &data) {
        return internal(anyhow::anyhow!("file store: write {source}: {err}"));
    }
    if deleted {
        // Nothing to describe: the item is not gone, but it is also not
        // something a caller is about to read or show.
        return StatusCode::NO_CONTENT.into_response();
    }

    let stored = match item::decode(kind, &item.locator, &source, &data) {
        Ok(stored) => stored,
        Err(reason) => return internal(anyhow::anyhow!("file store: read {source}: {reason}")),
    };
    let out = crate::wire::item_from(&stored, &project.resolver);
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
