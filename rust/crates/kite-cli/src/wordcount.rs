//! What a draft will say it is long, before it is saved.
//!
//! The count is made here rather than in the browser for the reason the preview
//! will be made here: a client counting the markdown itself is a second reading
//! of it, and would show a number the site does not.
//!
//! Only the count lives here. A preview is a whole themed page, drawn by
//! `preview`, and a count is [`kite_site::skim`]. Both take the body as the
//! renderer reads it, so the two agree: a shortcode that draws words, a summary
//! divider, raw html in a paragraph -- the count and the page read them the same
//! way, which is what the parity tests pin.

use axum::body::Body;
use axum::response::Response;
use serde::Serialize;

use crate::api;
use crate::contents::{State, internal};
use crate::draft;

/// The answer: how many words a page for this draft would say it has.
#[derive(Serialize)]
struct WordCount {
    words: i64,
}

/// `POST /api/v1/wordcount`.
///
/// The `id` a request may carry names the item this draft will be, which the
/// Go side uses to keep the bundle its images resolve against and the metadata
/// types it already had. Neither changes a count, so neither is read here yet;
/// both are the write path's business, and are named where they are.
pub async fn post(state: &State, body: Body) -> Response {
    // A deployment started without `--write` still counts: the studio draws the
    // word count beside the editor for an author who cannot save, and a count
    // writes nothing.
    let _ = state;
    let draft = match draft::read(body).await {
        Ok(draft) => draft,
        // Too large and malformed are both the request's fault and both say so
        // under the same code; only the status and the sentence differ.
        Err((status, message)) => return api::fail(status, "invalid_request", &message),
    };
    let counted = WordCount {
        words: kite_site::skim::skim(&draft.body).words,
    };
    match api::succeed(&counted) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}
