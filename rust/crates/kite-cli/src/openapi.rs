//! `GET /api/v1/openapi.json`: what this API is, in OpenAPI 3.1.
//!
//! The document is generated on the Go side from the wire types, which is the
//! right way to build one and the wrong thing to write twice: two generators
//! would drift apart in exactly the place a client reads. So what is served
//! here is the Go side's own document, taken from its server and kept as this
//! crate's asset, with one value left for the build to fill in.
//!
//! That one value is the version. A release stamps it, and the Go side reads
//! `buildinfo.Version` per request while this crate's `VERSION` is compiled in,
//! so the asset carries a marker rather than a number: a document with `dev`
//! baked into it would describe a release as a build from source.
//!
//! What keeps the asset honest is `internal/serve/openapi_parity_test.go`: it
//! compares this answer with the one the Go server serves, byte for byte, and
//! compares the file on disk with the Go side's document -- so a field added to
//! a wire type, or a route described and not served, fails a test here rather
//! than reaching a client's generated code.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

/// The description, as the Go side builds it.
const DOCUMENT: &str = include_str!("../assets/openapi.json");

/// Where the version of the running build goes.
const MARKER: &str = "@VERSION@";

/// The description of this API, with its own version stamped into it.
pub async fn get() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            // Admin data is never cacheable, and this describes the endpoints
            // that are.
            (header::CACHE_CONTROL, "no-store"),
        ],
        body(),
    )
        .into_response()
}

/// The description of this API, with this build's version stamped into it.
///
/// The bytes are the ones `GET /api/v1/openapi.json` answers with, which is
/// what makes `kite openapi` and the route the same document: a client
/// generated from a terminal and one generated from a response cannot disagree.
pub fn body() -> String {
    // The version goes through the same escape the rest of the body did: a
    // version is not allowed to hold a `<` or an `&`, and a body that broke its
    // own JSON over one would be a document nobody could parse.
    let version = String::from_utf8(crate::wire::go_escape(kite_core::VERSION.as_bytes()))
        .unwrap_or_else(|_| kite_core::VERSION.to_owned());
    DOCUMENT.replace(MARKER, &version)
}

#[cfg(test)]
mod tests {
    use super::{DOCUMENT, MARKER, get};

    #[test]
    fn the_document_is_the_go_sides_and_carries_one_marker() {
        assert_eq!(
            DOCUMENT.matches(MARKER).count(),
            1,
            "one version, one place"
        );
        // The document is JSON, and the version is a string in it.
        assert!(DOCUMENT.contains(r#""version":"@VERSION@""#));
        let parsed: serde_json::Value =
            serde_json::from_str(DOCUMENT).expect("the description is JSON");
        assert_eq!(parsed["openapi"], "3.1.0");
        assert_eq!(parsed["servers"][0]["url"], "/api/v1");
        // The document is the one the Go side writes: one line, ending in a
        // newline, with no indentation anywhere.
        assert!(DOCUMENT.ends_with('\n'));
        assert!(!DOCUMENT.contains("\n  "), "the answer is one line");
    }

    #[tokio::test]
    async fn the_answer_says_which_kite_it_is() {
        let answer = get().await;
        assert_eq!(answer.status(), 200);
        assert_eq!(
            answer
                .headers()
                .get("content-type")
                .map(|v| v.to_str().unwrap()),
            Some("application/json; charset=utf-8")
        );
        let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
            .await
            .expect("the body");
        let body = String::from_utf8(bytes.to_vec()).expect("text");
        assert!(
            !body.contains(MARKER),
            "the marker survived into the answer"
        );
        let parsed: serde_json::Value = serde_json::from_str(&body).expect("JSON");
        assert_eq!(parsed["info"]["version"], kite_core::VERSION);
    }

    #[test]
    fn every_route_the_table_declares_is_described() {
        // The table is what this side answers; the document is what a client
        // reads. A route in one and not the other is a client that either
        // cannot call something or calls something that is not there.
        let parsed: serde_json::Value = serde_json::from_str(DOCUMENT).expect("JSON");
        let paths = parsed["paths"].as_object().expect("paths");
        for &(method, path) in crate::api::ROUTES {
            if method == "GET" && path == "/openapi.json" {
                continue; // the document does not describe itself
            }
            // A wildcard that takes the rest of a path is described as a plain
            // parameter, which is the only way OpenAPI spells it.
            let described = path.replace("{*", "{");
            let item = paths
                .get(described.as_str())
                .unwrap_or_else(|| panic!("{method} {path} is answered and not described"));
            assert!(
                item.get(method.to_lowercase().as_str()).is_some(),
                "{method} {path} is answered and not described"
            );
        }
    }
}
