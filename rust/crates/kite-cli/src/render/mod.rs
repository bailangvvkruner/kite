//! The site, drawn: what a browser gets when it asks for a page.
//!
//! The pieces are the ones the project is in: `site` reads the project and
//! answers a path, `markdown` turns a body into the page it shows, `theme` holds
//! the files a page is made of, `i18n` its words, and `time` the shape a date is
//! written in. `extras` is what a build writes beside the pages.

pub mod encode;
pub mod extras;
pub mod highlight;
pub mod i18n;
pub mod inject;
pub mod markdown;
pub mod site;
pub mod static_files;
pub mod theme;
pub mod time;

use std::path::Path;

use axum::body::Body;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Answers one page of the site, or the site's own 404 page.
///
/// The page comes from the build first: when a server has a site written to
/// disk, a request for a page it holds is a read and a header, and nothing is
/// drawn. A page the build has not written — a project that was never built, a
/// server whose first rebuild has not finished, an address nothing is
/// published at — is drawn from the project, which is the slower path and the
/// reason the faster one is allowed to be trusted.
///
/// `drafts` says whether the drawn pages include what an author has not
/// published. A build never writes a draft, so the trusted path needs no
/// answer to it: there is nothing there for it to leak.
pub fn page(
    root: &Path,
    path: &str,
    method: &Method,
    headers: &HeaderMap,
    drafts: bool,
) -> Response {
    if let Some(response) = published_page(root, path, method, headers) {
        return response;
    }
    render_page(root, path, method, headers, drafts)
}

/// The page a build wrote, when one is there for this address.
pub fn published_page(
    root: &Path,
    path: &str,
    method: &Method,
    headers: &HeaderMap,
) -> Option<Response> {
    let published = crate::published::of(root)?;
    let opened = crate::published::page_file(&published, path)?;
    Some(static_files::served(
        &opened,
        method,
        headers,
        static_files::Freshness::ByName,
    ))
}

/// One page of the site, drawn from the project as the disk holds it now.
fn render_page(
    root: &Path,
    path: &str,
    method: &Method,
    headers: &HeaderMap,
    drafts: bool,
) -> Response {
    let site = match site::Site::shared_with(root, drafts) {
        Ok(site) => site,
        // A project whose `kite.yaml` will not parse is not served as a site;
        // the studio still says what is wrong with it.
        Err(err) => {
            eprintln!("site: {err:#}");
            return crate::web::not_found();
        }
    };
    // The pages come first, because a page is the site's own address for it:
    // a `static/posts/x/index.html` written by hand is a file nobody asked the
    // site to draw. Go's `handle` is the same order -- its router, then the
    // files, then the 404 page.
    if !site.names_a_page(path) {
        // A build writes the feed and the sitemap after the pages, over any
        // static file of the same name, so they answer before the disk does.
        if let Some(file) = site.extra(path) {
            return extras::served(file, method == Method::HEAD, headers);
        }
        if site.within(path).is_some() {
            // Then the files a build would copy.
            if let Some(file) = site.static_file(path) {
                return static_files::served(
                    &file,
                    method,
                    headers,
                    static_files::Freshness::NoStore,
                );
            }
        } else if path == "/" {
            // A site published under a path is served under it too, so a link
            // that forgot the path fails here rather than after it is deployed.
            // A request for the bare host is sent to the home page, with the
            // body Go's `http.Redirect` writes: a browser follows the header,
            // and what is left is for whoever reads the answer plainly.
            return redirect(site.home_url());
        }
        // Nothing names this path, so the site's own 404 page does -- drawn
        // here, and only here.
        return drawn(site.answer(path), StatusCode::NOT_FOUND, method, headers);
    }
    drawn(site.answer(path), StatusCode::OK, method, headers)
}

/// One page of the site, sent in the way the asking takes it.
fn drawn(
    answer: site::Answer,
    status: StatusCode,
    method: &Method,
    headers: &HeaderMap,
) -> Response {
    // A page is rendered once and then sent in the way the asking takes it,
    // which is what makes a site's own pages as cheap to read as its files.
    let encoding = crate::render::encode::negotiate(
        headers
            .get(header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok())
            .unwrap_or(""),
    );
    let mut html = answer.html.into_bytes();
    let mut compressed = false;
    if encoding != crate::render::encode::Encoding::Identity
        && html.len() >= crate::render::encode::WORTH_COMPRESSING
    {
        html = crate::render::encode::encode(&html, encoding);
        compressed = true;
    }
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_LENGTH, html.len().to_string())
        // A page is what the disk says now, so a cache that kept it would
        // show an author their own edit undone.
        .header(header::CACHE_CONTROL, "no-store")
        // The answer depends on what the asking said it would take, so a cache
        // between this server and the browser must keep the askings apart.
        .header(header::VARY, "Accept-Encoding")
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8");
    if compressed {
        builder = builder.header(header::CONTENT_ENCODING, encoding.name());
    }
    match method {
        // The length a compressed page is sent at is the compressed one, and a
        // `HEAD` of a body there is none of carries none of it.
        &Method::HEAD => builder.body(Body::empty()),
        _ => builder.body(Body::from(html)),
    }
    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// A `302` to a path, as Go's `http.Redirect` answers one.
fn redirect(to: String) -> Response {
    let escaped = html_escape(&to);
    let body = format!("<a href=\"{escaped}\">Found</a>.\n\n");
    (
        StatusCode::FOUND,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
            (header::LOCATION, to),
        ],
        body,
    )
        .into_response()
}

/// Escapes the five characters an attribute may not carry, which is what Go's
/// redirect writes its link with.
fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}
