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
use crate::auth::Guard;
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
    /// The account that guards this project, which is also everything a
    /// request has to be told about a session: whether there is one, who it is,
    /// and how a change of password ends every one of them.
    ///
    /// It is built once, when the server starts, and changes only when the
    /// studio changes the account it guards: re-reading the file per request
    /// would let two servers disagree about the account halfway through one
    /// session.
    pub guard: std::sync::Arc<Guard>,
    /// Whether this server may be left with no password at all.
    ///
    /// It may only where nothing else can reach it, which is the same question
    /// the Go side asks before it decides whether one is needed: the studio
    /// either offers to take a password away or does not draw the button.
    pub may_open: bool,
}

impl State {
    /// Opens the project this server was started in.
    pub async fn open(root: &std::path::Path, writable: bool, may_open: bool) -> anyhow::Result<Arc<Self>> {
        let project = Live::open(root)?;
        let index = Arc::new(ReadModel::new(root.join(crate::project::INDEX_PATH)));
        let guard = Guard::new(crate::auth::open(root)?);
        Ok(Arc::new(Self {
            live: project,
            index,
            writable,
            guard,
            may_open,
        }))
    }

    /// The project, as the files it is read from stand now.
    pub async fn project(&self) -> Arc<Project> {
        self.live.project().await
    }
}

/// Why a request's query was refused, and where the refusal says so.
///
/// A `Response` is not an error type: it is large enough that carrying one in a
/// `Result` costs every caller a copy, and the words of a refusal are worth
/// keeping apart from the answer that writes them anyway -- there is one such
/// answer per route, and it must not drift.
pub enum Refusal {
    /// One parameter the endpoint cannot read, which the answer names so that a
    /// client knows what to correct.
    Parameter { field: String, message: String },
    /// A request this endpoint understands and still cannot answer -- an
    /// ordering the index cannot produce, for one.
    Unsupported(String),
}

impl Refusal {
    /// The answer that sends this refusal.
    pub fn response(self) -> Response {
        match self {
            Refusal::Parameter { field, message } => {
                api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", &field, &message)
            }
            Refusal::Unsupported(message) => {
                api::fail(StatusCode::BAD_REQUEST, "unsupported_query", &message)
            }
        }
    }
}

/// The query a request asks for, or why it was refused.
///
/// Both listings and term lists read their parameters the same way, so a
/// parameter that is refused is refused in the same words on both routes.
pub fn asked(raw_query: &str) -> Result<query::Listing, Refusal> {
    let mut listing = query::parse(raw_query).map_err(|bad| Refusal::Parameter {
        field: bad.field,
        message: bad.message,
    })?;
    if let Err(query::Unsupported(message)) = listing.query.normalize() {
        return Err(Refusal::Unsupported(message));
    }
    Ok(listing)
}

/// `GET /api/v1/contents`.
pub async fn list(state: &State, raw_query: &str) -> Response {
    let listing = match asked(raw_query) {
        Ok(listing) => listing,
        Err(refusal) => return refusal.response(),
    };
    let asked = listing.query;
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
    let row = match row_of(state, id).await {
        Ok(row) => row,
        Err(refusal) => return *refusal,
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

/// The row an id names, or the answer that says there is none.
///
/// Two routes need this -- one item, and the files it keeps -- and both must
/// refuse an unknown id in the same words, so the sentence lives once. The Go
/// side wraps its sentinel with the id it looked for, and a client shows that
/// sentence, so it travels as written.
pub async fn row_of(state: &State, id: &str) -> Result<crate::db::Row, Box<Response>> {
    match state.index.get(id).await {
        Ok(Some(row)) => Ok(row),
        Ok(None) => Err(Box::new(api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("content: not found: {id}"),
        ))),
        Err(err) => Err(Box::new(internal(err))),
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
