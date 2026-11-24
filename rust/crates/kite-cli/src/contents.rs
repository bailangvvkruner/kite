//! The content endpoints, as far as they are ported.
//!
//! One route so far: `GET /api/v1/contents/{id}`. It is the first one on
//! purpose. The studio opens an item before it does anything else, so this is
//! the route that decides whether the browser suite can get past its first
//! question — and, being a read of a row the Go indexer wrote, it is the one
//! that proves the two sides agree about the read model at all.

use std::sync::Arc;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::api::{self, PREFIX};
use crate::db::ReadModel;
use crate::project::Project;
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
