//! What a page will look like, before it is saved.
//!
//! The page is drawn here and not in the browser for the reason the word count
//! is counted here: a front end with a markdown library of its own would
//! disagree with the build about footnotes, highlighting, raw html and every
//! extension either side adds later, and "the preview does not match the site"
//! would be a complaint with no end. What is answered is the page the build
//! would write, applied to bytes that are not on disk yet.
//!
//! Nothing is stored, so a preview is a read that arrives as a body: it is
//! answered even by a deployment started without `--write`, the way the count
//! is.

use axum::body::Body;
use axum::http::HeaderValue;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::api;
use crate::contents::{State, internal};
use crate::draft::{self, Draft};
use crate::render::site::{Site, generated};

/// `POST /api/v1/preview`.
///
/// The draft names the kind it is, which is what chooses a template; the `id`
/// it may carry names the item it will be, whose place among the others gives
/// it the neighbours a saved page has.
pub async fn post(state: &State, query: &str, body: Body) -> Response {
    let draft = match draft::read(body).await {
        Ok(draft) => draft,
        Err((status, message)) => return api::fail(status, "invalid_request", &message),
    };

    let site = match Site::open(state.live.root()) {
        Ok(site) => site,
        Err(err) => return internal(err),
    };
    if !site.knows(&draft.kind) {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "kind",
            "a preview needs a known kind to choose a template",
        );
    }

    let mut item = item_of(&draft);
    // A draft has no address of its own yet, and a page that was never named
    // still needs one to link its images by.
    if item.slug.is_empty() {
        item.slug = "preview".to_owned();
    }
    let asked = api::parameter(query, "id").unwrap_or_default();
    if !asked.is_empty() {
        // An item that is already on disk keeps the neighbours its place gave
        // it, which is what a saved page would have.
        item.id = asked;
    }

    let html = match site.preview(item) {
        Ok(html) => generated(html),
        Err(err) => return internal(err),
    };
    let mut response = (StatusCode::OK, html).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    // A page an author is still typing is never one a browser may keep.
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The item a draft will be once it is saved.
///
/// What the server owns is left empty: the address is the slug's, the date is
/// the clock's, and the revision is the bytes'.
fn item_of(draft: &Draft) -> kite_site::item::Item {
    kite_site::item::Item {
        path: String::new(),
        locator: String::new(),
        kind: draft.kind.clone(),
        id: String::new(),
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
            .map(|(key, value)| (key.clone(), crate::create::yaml_of(value)))
            .collect(),
        created_at: 0,
        updated_at: 0,
        published_at: draft.published_at.map(|at| at.unix),
        published_at_nanos: draft.published_at.map_or(0, |at| at.nanos),
        deleted_at: None,
        body: draft.body.clone(),
        revision: String::new(),
    }
}
