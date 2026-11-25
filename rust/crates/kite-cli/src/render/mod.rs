//! The site, drawn: what a browser gets when it asks for a page.
//!
//! The pieces are the ones the project is in: `site` reads the project and
//! answers a path, `markdown` turns a body into the page it shows, `theme` holds
//! the files a page is made of, `i18n` its words, and `time` the shape a date is
//! written in. `extras` is what a build writes beside the pages.

pub mod extras;
pub mod highlight;
pub mod i18n;
pub mod markdown;
pub mod site;
pub mod theme;
pub mod time;

use std::path::Path;

use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Answers one page of the site, or the site's own 404 page.
///
/// The project is read per request: a page is what the disk says now, which is
/// the same promise the Go server makes when it watches the project, and the
/// only way a page the studio just saved is on the site at all.
pub fn page(root: &Path, path: &str, method: &Method, headers: &HeaderMap) -> Response {
    let site = match site::Site::open(root) {
        Ok(site) => site,
        // A project whose `kite.yaml` will not parse is not served as a site;
        // the studio still says what is wrong with it.
        Err(err) => {
            eprintln!("site: {err:#}");
            return crate::web::not_found();
        }
    };
    // A build writes the feed and the sitemap after the pages, over any static
    // file of the same name, so they answer before the disk does.
    if let Some(file) = site.extra(path) {
        return extras::served(file, method == Method::HEAD, headers);
    }
    let answer = site.answer(path);
    let status = if answer.found {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    };
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            // A page is what the disk says now, so a cache that kept it would
            // show an author their own edit undone.
            (header::CACHE_CONTROL, "no-store"),
        ],
        answer.html,
    )
        .into_response()
}
