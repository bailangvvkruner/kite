//! The admin, embedded in the binary.
//!
//! The rules are `web/embed.go`'s, because the admin is the same admin: a path
//! with no file behind it is a client route and gets `index.html`, a path that
//! names an extension gets a 404 instead of a page, the content-hashed bundle is
//! cached forever, and the page that names it is not cached at all.

use axum::Router;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

include!(concat!(env!("OUT_DIR"), "/dist.rs"));

/// Where the admin is mounted.
pub const PATH: &str = "/admin";

/// Whether this binary carries an admin.
pub fn built() -> bool {
    find("index.html").is_some()
}

fn find(name: &str) -> Option<&'static [u8]> {
    FILES
        .binary_search_by(|(path, _)| (*path).cmp(name))
        .ok()
        .map(|at| FILES[at].1)
}

pub fn router() -> Router {
    Router::new()
        .route(PATH, get(|| async { redirect(&format!("{PATH}/")) }))
        .route(&format!("{PATH}/"), get(serve))
        .route(&format!("{PATH}/{{*rest}}"), get(serve))
}

/// 301, not 308: the Go side answers with a permanent redirect to the directory,
/// and a browser that has to be told twice is a difference worth not having.
fn redirect(to: &str) -> Response {
    let location = HeaderValue::try_from(to).unwrap_or_else(|_| HeaderValue::from_static(PATH));
    (
        StatusCode::MOVED_PERMANENTLY,
        [(header::LOCATION, location)],
    )
        .into_response()
}

async fn serve(uri: Uri) -> Response {
    if !built() {
        return not_built();
    }

    let asked = uri.path().strip_prefix(PATH).unwrap_or("");

    // A link to the page and a link to its directory end at the same URL, which
    // is what the Go mux does with `.../index.html`. The location is relative
    // because that is what the Go side sends; a browser resolves both the same,
    // but an unavoidable difference is one worth not having.
    if let Some(directory) = asked.strip_suffix("index.html")
        && (directory.is_empty() || directory.ends_with('/'))
    {
        return redirect("./");
    }

    // `path.Clean`, then strip the mount point: the admin's own file names are
    // what remain. Cleaning before the lookup is what keeps `..` from leaving
    // the embedded directory.
    let mut name = clean(asked);
    if name.is_empty() {
        name = "index.html".to_owned();
    }

    // Decided from the path that was asked for, not from the file that answers:
    // a client route must not be cached even though index.html serves it.
    let cache = if name.starts_with("assets/") {
        HeaderValue::from_static("public, max-age=31536000, immutable")
    } else {
        HeaderValue::from_static("no-store")
    };

    match find(&name) {
        Some(bytes) => file(name.as_str(), bytes, cache),
        // An asset request is not rewritten, or a mistyped script URL would
        // return HTML and fail far from its cause.
        None if has_extension(&name) => not_found(),
        None => file("index.html", find("index.html").unwrap_or_default(), cache),
    }
}

fn clean(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            segment => segments.push(segment),
        }
    }
    segments.join("/")
}

fn has_extension(name: &str) -> bool {
    name.rsplit('/')
        .next()
        .is_some_and(|last| last.contains('.'))
}

fn file(name: &str, bytes: &'static [u8], cache: HeaderValue) -> Response {
    let mut response = (StatusCode::OK, bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(name)),
    );
    headers.insert(header::CACHE_CONTROL, cache);
    response
}

/// The types a built admin actually contains. An unknown extension falls back to
/// bytes rather than to sniffing: guessing wrong about a script is worse than
/// saying nothing.
fn content_type(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .unwrap_or("");
    match extension {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "txt" => "text/plain; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "png" => "image/png",
        "ico" => "image/vnd.microsoft.icon",
        _ => "application/octet-stream",
    }
}

pub(crate) fn not_built() -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "This build does not include the admin.\n\nBuild it with:  make web\n",
    )
        .into_response()
}

pub(crate) fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        "404 page not found\n",
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_stays_inside_the_admin() {
        assert_eq!(clean("/"), "");
        assert_eq!(clean("/posts/a"), "posts/a");
        assert_eq!(clean("/assets/../index.html"), "index.html");
        assert_eq!(clean("/../../etc/passwd"), "etc/passwd");
        assert_eq!(clean("//a//b/"), "a/b");
    }

    #[test]
    fn only_paths_that_name_a_file_have_an_extension() {
        assert!(has_extension("assets/app.js"));
        assert!(has_extension("favicon.ico"));
        assert!(!has_extension("posts/some-slug"));
        assert!(!has_extension("posts/v1.2/notes"));
    }

    #[test]
    fn the_bundle_is_cached_and_the_page_that_names_it_is_not() {
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(
            content_type("assets/app-abc123.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type("assets/app.css"), "text/css; charset=utf-8");
    }
}
