//! The API's surface: which endpoints exist, and which of them this
//! implementation answers.
//!
//! Nothing is ported yet, so every route in the table answers "not ported yet".
//! That is not a placeholder, it is the point of this file: the table is the one
//! thing that both implementations have to agree about, and a route that exists
//! on one side and not the other is how a client ends up with a button that
//! sometimes works. While the Go side forwards to this one, a 404 here would be
//! a route the Go side forgot it publishes, and a 501 is the truth.
//!
//! The table is the Go side's `routes()` in `internal/api/api.go`, in this
//! router's path syntax. When a handler is ported, the entry stays and its
//! answer stops being 501.

use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

/// Where the API is mounted. Versioned in the path so a breaking change can be
/// introduced alongside, never in place.
pub const PREFIX: &str = "/api/v1";

/// The API's routes, as (method, path).
const ROUTES: &[(&str, &str)] = &[
    ("GET", "/openapi.json"),
    ("GET", "/setup"),
    ("POST", "/setup"),
    ("GET", "/auth/session"),
    ("POST", "/auth/login"),
    ("POST", "/auth/logout"),
    ("GET", "/account"),
    ("PUT", "/account/profile"),
    ("GET", "/account/avatar"),
    ("PUT", "/account/avatar"),
    ("DELETE", "/account/avatar"),
    ("PUT", "/account/credentials"),
    ("DELETE", "/account/credentials"),
    ("DELETE", "/account/sessions"),
    ("GET", "/site"),
    ("POST", "/site/pin"),
    ("GET", "/content-types"),
    ("GET", "/publish"),
    ("POST", "/publish"),
    ("POST", "/publish/preflight"),
    ("POST", "/publish/push"),
    ("GET", "/github"),
    ("PUT", "/github"),
    ("DELETE", "/github"),
    ("POST", "/export"),
    ("GET", "/settings"),
    ("PUT", "/settings"),
    ("GET", "/contents"),
    ("POST", "/contents"),
    ("GET", "/contents/{id}"),
    ("PUT", "/contents/{id}"),
    ("DELETE", "/contents/{id}"),
    ("POST", "/contents/{id}/restore"),
    ("POST", "/preview"),
    ("POST", "/wordcount"),
    ("GET", "/contents/{id}/media"),
    ("POST", "/contents/{id}/media"),
    ("PUT", "/contents/{id}/media/{name}"),
    ("DELETE", "/contents/{id}/media/{name}"),
    ("GET", "/taxonomies"),
    ("GET", "/taxonomies/{taxonomy}/terms"),
    ("GET", "/taxonomies/{taxonomy}/terms/{term}"),
    ("PUT", "/taxonomies/{taxonomy}/terms/{term}"),
    ("DELETE", "/taxonomies/{taxonomy}/terms/{term}"),
    ("POST", "/media"),
    ("GET", "/themes"),
    ("POST", "/themes"),
    ("GET", "/themes/{name}"),
    ("DELETE", "/themes/{name}"),
    ("GET", "/themes/{name}/screenshot"),
    ("GET", "/plugins"),
    ("POST", "/plugins"),
    ("GET", "/plugins/{id}"),
    ("DELETE", "/plugins/{id}"),
    ("PUT", "/plugins/{id}/enabled"),
    ("GET", "/apps"),
    ("GET", "/apps/{kind}/{id}"),
    ("GET", "/apps/{kind}/{id}/screenshot"),
    ("GET", "/apps/{kind}/{id}/icon"),
    ("POST", "/apps/{kind}/{id}/install"),
    ("GET", "/apps/{kind}/{id}/update"),
    ("POST", "/apps/{kind}/{id}/update"),
    ("POST", "/previews"),
    ("PUT", "/previews/{token}"),
    ("DELETE", "/previews/{token}"),
    ("GET", "/previews/{token}/{*path}"),
];

/// The router for everything under [PREFIX] is not a router at all: paths are
/// matched against the table by hand so that "no such endpoint" and "not that
/// verb" stay different answers, which a fallback alone cannot do.
///
/// Unknown paths are 404 and wrong methods are 405 before a single handler
/// runs, because a caller has to be able to tell them apart — the distinction a
/// client needs most when writes arrive next to reads.
pub async fn handle(method: Method, uri: Uri) -> Response {
    let path = uri.path();
    let Some(path) = path.strip_prefix(PREFIX) else {
        // Outside the API this program serves the site, which it does not do
        // yet: a plain not-found, the same one a missing admin asset gets.
        return crate::web::not_found();
    };
    answer(method.as_str(), path)
}

fn answer(method: &str, path: &str) -> Response {
    let (mut exists, mut allowed) = (false, false);
    for (route_method, route) in ROUTES {
        if matches(route, path) {
            exists = true;
            allowed |= *route_method == method;
        }
    }

    if !exists {
        return fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("no such endpoint: {PREFIX}{path}"),
        );
    }
    if !allowed {
        return fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "invalid_request",
            &format!("{method} is not allowed on {PREFIX}{path}"),
        );
    }
    // Ported, or not. Until one is, the honest answer is that this
    // implementation does not answer it, rather than an empty success.
    fail(
        StatusCode::NOT_IMPLEMENTED,
        "internal",
        &format!("not ported yet: {method} {PREFIX}{path}"),
    )
}

/// Whether a route pattern matches a path.
///
/// `{name}` matches one segment and `{*name}` the rest of them, which is what
/// the Go router's `{name}` and `{name...}` mean.
fn matches(pattern: &str, path: &str) -> bool {
    let mut route = pattern.split('/');
    let mut asked = path.split('/');
    loop {
        match (route.next(), asked.next()) {
            (None, None) => return true,
            (None, Some(_)) | (Some(_), None) => return false,
            (Some(rest), Some(_)) if rest.starts_with("{*") => return true,
            (Some(segment), Some(asked)) => {
                let is_param = segment.starts_with('{') && segment.ends_with('}');
                if !is_param && segment != asked {
                    return false;
                }
            }
        }
    }
}

#[derive(Serialize)]
struct Body {
    error: Detail,
}

#[derive(Serialize)]
struct Detail {
    code: &'static str,
    message: String,
}

fn fail(status: StatusCode, code: &'static str, message: &str) -> Response {
    let mut body = serde_json::to_vec(&Body {
        error: Detail {
            code,
            message: message.to_owned(),
        },
    })
    // A struct of a string and a string reference: this cannot fail, and if it
    // ever did, an empty body would be worse than the panic.
    .expect("an error body of two strings fails to serialize only if serde is broken");
    // The Go side writes one line of JSON and a newline; a diff that has to
    // know which side wrote it is a diff nobody can use.
    body.push(b'\n');

    (
        status,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            // Admin data is never cacheable: the files under it change while
            // the browser holds the page open.
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_of(method: &str, path: &str) -> StatusCode {
        answer(method, path).status()
    }

    #[test]
    fn a_route_that_does_not_exist_is_a_404() {
        assert_eq!(status_of("GET", "/nope"), StatusCode::NOT_FOUND);
        assert_eq!(status_of("GET", "/contents/a/b/c"), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_route_that_exists_under_another_verb_is_a_405() {
        assert_eq!(status_of("POST", "/site"), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            status_of("GET", "/auth/login"),
            StatusCode::METHOD_NOT_ALLOWED
        );
    }

    #[test]
    fn a_route_that_exists_and_is_not_ported_says_so() {
        assert_eq!(status_of("GET", "/site"), StatusCode::NOT_IMPLEMENTED);
        assert_eq!(
            status_of("GET", "/contents/abc"),
            StatusCode::NOT_IMPLEMENTED
        );
    }

    #[test]
    fn parameters_match_one_segment() {
        assert!(matches("/contents/{id}", "/contents/abc"));
        assert!(!matches("/contents/{id}", "/contents"));
        assert!(!matches("/contents/{id}", "/contents/abc/media"));
        assert!(matches(
            "/contents/{id}/media/{name}",
            "/contents/abc/media/a.png"
        ));
    }

    #[test]
    fn a_catch_all_matches_whatever_is_left() {
        assert!(matches("/previews/{token}/{*path}", "/previews/t/a/b.css"));
        assert!(matches("/previews/{token}/{*path}", "/previews/t/"));
    }

    #[test]
    fn the_error_shape_is_the_one_the_go_side_writes() {
        let body = fail(
            StatusCode::NOT_FOUND,
            "not_found",
            "no such endpoint: /api/v1/nope",
        );
        assert_eq!(body.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            body.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
    }
}
