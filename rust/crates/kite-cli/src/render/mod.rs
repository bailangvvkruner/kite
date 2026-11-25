//! The site, drawn: what a browser gets when it asks for a page.
//!
//! The pieces are the ones the project is in: `site` reads the project and
//! answers a path, `markdown` turns a body into the page it shows, `theme` holds
//! the files a page is made of, `i18n` its words, and `time` the shape a date is
//! written in.

pub mod highlight;
pub mod i18n;
pub mod markdown;
pub mod site;
pub mod theme;
pub mod time;

use std::path::Path;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Answers one page of the site, or the site's own 404 page.
///
/// The project is read per request: a page is what the disk says now, which is
/// the same promise the Go server makes when it watches the project, and the
/// only way a page the studio just saved is on the site at all.
pub fn page(root: &Path, path: &str) -> Response {
    let answer = match site::Site::open(root) {
        Ok(site) => site.answer(path),
        // A project whose `kite.yaml` will not parse is not served as a site;
        // the studio still says what is wrong with it.
        Err(err) => {
            eprintln!("site: {err:#}");
            return crate::web::not_found();
        }
    };
    let status = if answer.found {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    };
    (
        status,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        answer.html,
    )
        .into_response()
}
