//! The content endpoints, as far as they are ported.
//!
//! Two routes so far: the listing and one item. They are the first two on
//! purpose. The studio asks for a page of items before an author does anything
//! else, and then opens one of them — and, being reads of rows the Go indexer
//! wrote, they are what proves the two sides agree about the read model at all.

use std::sync::Arc;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::api::{self, PREFIX};
use crate::db::ReadModel;
use crate::project::Project;
use crate::query;
use crate::wire;

/// What a request needs to be answered: the project, and its index.
pub struct State {
    pub project: Arc<Project>,
    pub index: Arc<ReadModel>,
}

impl State {
    /// Opens the project this server was started in.
    pub async fn open(root: &std::path::Path) -> anyhow::Result<Arc<Self>> {
        let project = Project::open(root)?;
        let index = Arc::new(ReadModel::new(project.index_path()));
        Ok(Arc::new(Self { project, index }))
    }
}

/// `GET /api/v1/contents`.
pub async fn list(state: &State, raw_query: &str) -> Response {
    let listing = match query::parse(raw_query) {
        Ok(listing) => listing,
        Err(bad) => {
            return api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                &bad.field,
                &bad.message,
            );
        }
    };

    let mut asked = listing.query;
    if let Err(query::Unsupported(message)) = asked.normalize() {
        return api::fail(StatusCode::BAD_REQUEST, "unsupported_query", &message);
    }
    // A cursor carries one value per sort key, so one taken from a different
    // ordering cannot continue this one. The Go side refuses it with this
    // sentence rather than returning a first page that looks like a next one.
    if let Some(cursor) = &asked.cursor
        && cursor.values.len() != asked.sort.len()
    {
        return api::fail(
            StatusCode::BAD_REQUEST,
            "unsupported_query",
            "content: unsupported query: cursor does not match the sort order",
        );
    }

    let page = match state.index.list(&asked).await {
        Ok(page) => page,
        Err(err) => return internal(err),
    };

    let items = page
        .rows
        .iter()
        .map(|row| {
            let terms = page.terms.get(&row.id).cloned().unwrap_or_default();
            wire::summary_of(row, &terms, &state.project.resolver)
        })
        .collect::<Vec<_>>();

    let mut out = wire::List {
        items,
        next_cursor: page.next_cursor,
        has_more: page.has_more,
        total: None,
    };
    // Counting is opt-in: it is a second query over the whole filtered set, and
    // a listing that only wants the next page should not pay for it.
    if listing.count {
        match state.index.count(&asked).await {
            Ok(total) => out.total = Some(total),
            Err(err) => return internal(err),
        }
    }

    let mut body = match serde_json::to_vec(&out) {
        Ok(body) => body,
        Err(err) => return internal(err.into()),
    };
    body.push(b'\n');
    let body = wire::go_escape(&body);
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "application/json; charset=utf-8".to_owned(),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        body,
    )
        .into_response()
}

/// `GET /api/v1/contents/{id}`.
pub async fn get(state: &State, id: &str) -> Response {
    let row = match state.index.get(id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            // The Go side wraps the sentinel with the id it looked for, and a
            // client shows that sentence, so it travels as written.
            return api::fail(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("content: not found: {id}"),
            );
        }
        Err(err) => return internal(err),
    };
    let terms = match state.index.terms(id).await {
        Ok(terms) => terms,
        Err(err) => return internal(err),
    };

    let item = wire::item_of(&row, &terms, &state.project.resolver);
    let mut body = match serde_json::to_vec(&item) {
        Ok(body) => body,
        Err(err) => return internal(err.into()),
    };
    body.push(b'\n');
    let body = wire::go_escape(&body);

    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "application/json; charset=utf-8".to_owned(),
            ),
            // Admin data is never cacheable: the files under it change while
            // the browser holds the page open.
            (header::CACHE_CONTROL, "no-store".to_owned()),
            // The revision travels as an entity tag so an editor can send it
            // straight back in If-Match, rather than digging it out of a body.
            (header::ETAG, format!("\"{}\"", row.revision)),
        ],
        body,
    )
        .into_response()
}

/// A failure whose detail is not the caller's business.
///
/// The Go side logs what went wrong and answers a sentence with no paths in it,
/// because a path on this machine is not something a browser should learn.
pub fn internal(err: anyhow::Error) -> Response {
    eprintln!("kite: {PREFIX}: {err:#}");
    api::fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "internal error",
    )
}
