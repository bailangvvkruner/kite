//! The content endpoints, as far as they are ported.
//!
//! Two routes so far: the listing and one item. They are the first two on
//! purpose. The studio asks for a page of items before an author does anything
//! else, and then opens one of them — and, being reads of rows the Go indexer
//! wrote, they are what proves the two sides agree about the read model at all.

use std::sync::Arc;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use crate::api::{self, PREFIX};
use crate::auth::Account;
use crate::db::ReadModel;
use crate::project::{Live, Project};
use crate::query;
use crate::wire;

/// What a request needs to be answered: the project, and its index.
pub struct State {
    /// The project as the disk holds it now, which is what a save in the studio
    /// changes while this server keeps running.
    pub live: Live,
    pub index: Arc<ReadModel>,
    /// Whether this server was started to store what the studio sends.
    ///
    /// It is the parent's decision, passed down as `--write`: when the Go
    /// server hands the API over, the studio is looking at the same deployment
    /// either way, and an answer that changed shape with the implementation
    /// would hide the editor from an author whose site is writable.
    pub writable: bool,
    /// The account that guards this project, if it has one.
    ///
    /// Read once, when the server starts: a password change is a new sign-in for
    /// every browser anyway, and a server that re-read the file per request
    /// would answer differently halfway through one session.
    pub account: Option<Account>,
}

impl State {
    /// Opens the project this server was started in.
    pub async fn open(root: &std::path::Path, writable: bool) -> anyhow::Result<Arc<Self>> {
        let project = Live::open(root)?;
        let index = Arc::new(ReadModel::new(root.join(crate::project::INDEX_PATH)));
        let account = crate::auth::open(root)?;
        Ok(Arc::new(Self {
            live: project,
            index,
            writable,
            account,
        }))
    }

    /// The project, as the files it is read from stand now.
    pub async fn project(&self) -> Arc<Project> {
        self.live.project().await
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

    let project = state.project().await;
    let items = page
        .rows
        .iter()
        .map(|row| {
            let terms = page.terms.get(&row.id).cloned().unwrap_or_default();
            wire::summary_of(row, &terms, &project.resolver)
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

    match api::succeed(&out) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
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

    let project = state.project().await;
    let item = wire::item_of(&row, &terms, &project.resolver);
    match api::succeed(&item) {
        // The revision travels as an entity tag so an editor can send it
        // straight back in If-Match, rather than digging it out of a body.
        Ok(mut response) => match HeaderValue::from_str(&format!("\"{}\"", row.revision)) {
            Ok(etag) => {
                response.headers_mut().insert(header::ETAG, etag);
                response
            }
            Err(err) => internal(err.into()),
        },
        Err(err) => internal(err.into()),
    }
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
