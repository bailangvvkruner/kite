//! A whole site drawn with a theme or settings being tried.
//!
//! One page is [`crate::preview`]; this is the other half: the site itself, at
//! an address of its own, so that its pages can be followed from one to the
//! next and its links lead inside the trial rather than to the published site.
//! Nothing is written: the project is read, planned and drawn the way a build
//! would draw it, with one setting more or one setting other.
//!
//! A preview is kept while it is used. One left alone long enough is forgotten,
//! and past the limit the one used longest ago goes first, so that a studio left
//! open overnight does not keep a site's worth of pages each time a setting is
//! tried.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::api::{self, PREFIX};
use crate::auth;
use crate::contents::State;
use crate::render::site::{Site, Variant};
use kite_site::config::Any;

/// How long a preview left alone is kept.
const IDLE: Duration = Duration::from_secs(30 * 60);

/// How many are kept at once.
const LIMIT: usize = 8;

/// The sites being tried, each at an address of its own.
#[derive(Default)]
pub struct Previews {
    open: Mutex<BTreeMap<String, Drawn>>,
}

/// One site being tried.
struct Drawn {
    /// The address its links are written against, kept so that drawing it again
    /// leaves the browser on the page it was on.
    base: String,
    site: Site,
    used: Instant,
}

/// What a preview is asked to draw with.
///
/// A body with nothing in it draws the theme in use with the stored settings,
/// which is what a screen that only wants to look at its own site sends.
#[derive(Debug, Default)]
pub struct PreviewBody {
    /// The theme; empty draws the one in use.
    theme: String,
    /// Stands in for the settings `kite.yaml` holds; left out, the stored ones
    /// are used.
    settings: Option<BTreeMap<String, Any>>,
}

/// The body is read the way the Go side reads one, because a screen that sends
/// a number where a theme's name belongs is told the same thing by both.
impl<'de> Deserialize<'de> for PreviewBody {
    fn deserialize<D>(d: D) -> Result<PreviewBody, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Any rather than map: a body of `null` is a preview of nothing in
        // particular on the Go side, and a map-only reader would refuse it
        // before this sees it.
        d.deserialize_any(Shape)
    }
}

struct Shape;

impl<'de> serde::de::Visitor<'de> for Shape {
    type Value = PreviewBody;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a preview")
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<PreviewBody, E> {
        Ok(PreviewBody::default())
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<PreviewBody, E> {
        Ok(PreviewBody::default())
    }

    fn visit_some<D>(self, d: D) -> Result<PreviewBody, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        PreviewBody::deserialize(d)
    }

    fn visit_map<A>(self, mut map: A) -> Result<PreviewBody, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let mut body = PreviewBody::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "theme" => body.theme = text(&key, map.next_value()?)?,
                "settings" => body.settings = table(&key, map.next_value()?)?,
                // A field this route does not have is named rather than
                // dropped: silently ignoring one lets a client believe a value
                // it sent is being honored.
                _ => {
                    return Err(serde::de::Error::custom(format!(
                        "json: unknown field {key:?}"
                    )));
                }
            }
        }
        Ok(body)
    }

    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<PreviewBody, E> {
        Err(not_a_preview("bool"))
    }

    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<PreviewBody, E> {
        Err(not_a_preview("number"))
    }

    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<PreviewBody, E> {
        Err(not_a_preview("number"))
    }

    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<PreviewBody, E> {
        Err(not_a_preview("number"))
    }

    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<PreviewBody, E> {
        Err(not_a_preview("string"))
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<PreviewBody, A::Error> {
        // Read to the end so that the message is about the array's kind rather
        // than about where in it the reader gave up.
        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
        Err(not_a_preview("array"))
    }
}

/// What Go says about a body that is not a preview at all.
fn not_a_preview<E: serde::de::Error>(kind: &str) -> E {
    E::custom(format!(
        "json: cannot unmarshal {kind} into Go value of type api.PreviewBody"
    ))
}

/// What Go says about one field of the wrong type.
fn wrong_type<E: serde::de::Error>(field: &str, kind: &str, want: &str) -> E {
    E::custom(format!(
        "json: cannot unmarshal {kind} into Go struct field PreviewBody.{field} of type {want}"
    ))
}

/// A field that must be text.
fn text<E: serde::de::Error>(field: &str, value: serde_json::Value) -> Result<String, E> {
    match value {
        // A null sets no field, which for text is the empty one.
        serde_json::Value::Null => Ok(String::new()),
        serde_json::Value::String(text) => Ok(text),
        other => Err(wrong_type(field, crate::wire::json_kind(&other), "string")),
    }
}

/// A field that must be a table of values of no declared shape.
fn table<E: serde::de::Error>(
    field: &str,
    value: serde_json::Value,
) -> Result<Option<BTreeMap<String, Any>>, E> {
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Object(entries) => {
            let mut out = BTreeMap::new();
            for (name, entry) in entries {
                let value = serde_json::from_value::<Any>(entry)
                    .map_err(|err| serde::de::Error::custom(err.to_string()))?;
                out.insert(name, value);
            }
            Ok(Some(out))
        }
        other => Err(wrong_type(
            field,
            crate::wire::json_kind(&other),
            "map[string]interface {}",
        )),
    }
}

/// The theme and settings a preview draws with, after the defaults are filled
/// in from the project as it stands.
#[derive(Debug, Default)]
pub(crate) struct Trial {
    theme: String,
    settings: Option<BTreeMap<String, Any>>,
}

/// What came of asking a preview for a path.
pub enum Served {
    /// No preview is open under that token: it was closed, or left unused.
    Missing,
    /// One of its pages, found or not.
    Page { found: bool, html: String },
    /// A file a build would copy rather than render.
    File(Arc<crate::render::static_files::Found>),
}

/// What came of drawing a preview again.
pub enum Updated {
    /// No preview is open under that token.
    Missing,
    /// Drawn again at the address it already had.
    Drawn,
    /// The trial could not be drawn, in the words of the failure.
    Failed(String),
}

impl Previews {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws a trial at the prefix followed by a token of its own, and answers
    /// the token.
    pub(crate) fn open(&self, root: &Path, trial: &Trial, prefix: &str) -> Result<String, String> {
        let token = token();
        let base = format!("{prefix}{token}/");
        let site = draw(root, &base, trial)?;
        let mut open = self.open.lock().unwrap_or_else(|err| err.into_inner());
        forget(&mut open);
        open.insert(
            token.clone(),
            Drawn {
                base,
                site,
                used: Instant::now(),
            },
        );
        Ok(token)
    }

    /// Draws an open preview again, at the address it already has.
    pub(crate) fn update(&self, root: &Path, token: &str, trial: &Trial) -> Updated {
        let base = {
            let open = self.open.lock().unwrap_or_else(|err| err.into_inner());
            match open.get(token) {
                Some(drawn) => drawn.base.clone(),
                None => return Updated::Missing,
            }
        };
        let site = match draw(root, &base, trial) {
            Ok(site) => site,
            Err(problem) => return Updated::Failed(problem),
        };
        let mut open = self.open.lock().unwrap_or_else(|err| err.into_inner());
        // One closed while it was being drawn stays closed.
        if open.contains_key(token) {
            open.insert(
                token.to_owned(),
                Drawn {
                    base,
                    site,
                    used: Instant::now(),
                },
            );
        }
        Updated::Drawn
    }

    /// Forgets a preview.
    pub(crate) fn close(&self, token: &str) {
        let mut open = self.open.lock().unwrap_or_else(|err| err.into_inner());
        open.remove(token);
    }

    /// Answers for a page of an open preview, at its full path.
    pub(crate) fn serve(&self, token: &str, path: &str) -> Served {
        let mut open = self.open.lock().unwrap_or_else(|err| err.into_inner());
        let Some(drawn) = open.get_mut(token) else {
            return Served::Missing;
        };
        drawn.used = Instant::now();
        // A preview answers for the whole site, not only its pages: a theme's
        // stylesheet or a picture beside a page is what makes the preview the
        // one that would be published.
        if let Some(file) = drawn.site.static_file(path) {
            return Served::File(file);
        }
        let answer = drawn.site.answer(path);
        Served::Page {
            found: answer.found,
            html: answer.html,
        }
    }
}

/// Draws the site a trial describes at `base`.
fn draw(root: &Path, base: &str, trial: &Trial) -> Result<Site, String> {
    Site::open_as(
        root,
        &Variant {
            theme: trial.theme.clone(),
            settings: trial.settings.clone(),
            base_url: base.to_owned(),
        },
    )
    .map_err(|err| format!("{err:#}"))
}

/// Drops the previews left unused, then the ones used longest ago until there is
/// room for one more. The caller holds the lock.
fn forget(open: &mut BTreeMap<String, Drawn>) {
    open.retain(|_, drawn| drawn.used.elapsed() <= IDLE);
    while open.len() >= LIMIT {
        let oldest = open
            .iter()
            .min_by_key(|(_, drawn)| drawn.used)
            .map(|(token, _)| token.clone());
        match oldest {
            Some(token) => open.remove(&token),
            None => break,
        };
    }
}

/// A token, which is not a secret: it names a site being tried, and the studio
/// that asked for it holds it. Sixteen random bytes so that one cannot be
/// guessed from another.
fn token() -> String {
    use rand::RngCore as _;

    let mut raw = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut raw);
    raw.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `POST /api/v1/previews`.
pub async fn open(state: &State, headers: &HeaderMap, body: Body) -> Response {
    let asked: PreviewBody = match api::read(body).await {
        Ok(asked) => asked,
        Err(refusal) => return *refusal,
    };
    let trial = match trial_of(state, asked) {
        Ok(trial) => trial,
        Err(refusal) => return *refusal,
    };
    match state
        .previews
        .open(state.live.root(), &trial, &preview_prefix(headers))
    {
        Ok(token) => {
            let answer = api::succeed_with(
                StatusCode::CREATED,
                &Preview {
                    token: token.clone(),
                    url: preview_url(&token),
                },
            );
            answer.unwrap_or_else(|_| internal())
        }
        Err(problem) => api::fail(StatusCode::BAD_REQUEST, "invalid_request", &problem),
    }
}

/// `PUT /api/v1/previews/{token}`.
pub async fn update(state: &State, headers: &HeaderMap, token: &str, body: Body) -> Response {
    let asked: PreviewBody = match api::read(body).await {
        Ok(asked) => asked,
        Err(refusal) => return *refusal,
    };
    let trial = match trial_of(state, asked) {
        Ok(trial) => trial,
        Err(refusal) => return *refusal,
    };
    let _ = headers;
    match state.previews.update(state.live.root(), token, &trial) {
        Updated::Missing => no_such_preview(),
        Updated::Failed(problem) => api::fail(StatusCode::BAD_REQUEST, "invalid_request", &problem),
        Updated::Drawn => {
            let answer = api::succeed(&Preview {
                token: token.to_owned(),
                url: preview_url(token),
            });
            answer.unwrap_or_else(|_| internal())
        }
    }
}

/// `DELETE /api/v1/previews/{token}`.
///
/// Forgetting one that is not open is not an error: the caller wanted it gone,
/// and it is.
pub fn close(state: &State, token: &str) -> Response {
    state.previews.close(token);
    StatusCode::NO_CONTENT.into_response()
}

/// `GET /api/v1/previews/{token}/{path}`.
pub fn page(
    state: &State,
    token: &str,
    path: &str,
    method: &Method,
    headers: &HeaderMap,
) -> Response {
    match state.previews.serve(token, path) {
        Served::Missing => no_such_preview(),
        Served::File(file) => crate::render::static_files::served(
            &file,
            method,
            headers,
            // A preview is a site an author is still deciding on, and is never
            // one a browser may keep.
            crate::render::static_files::Freshness::NoStore,
            // Nothing is appended to a file of a preview, so it is finished
            // here and sent the way the asking takes it.
            crate::render::Sent::Negotiated,
        ),
        Served::Page { found, html } => {
            let status = match found {
                true => StatusCode::OK,
                false => StatusCode::NOT_FOUND,
            };
            let mut response = (status, html).into_response();
            let headers = response.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            // A site an author is still deciding on is never one a browser may
            // keep.
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            // A preview is rendered as it is rendered again, so a page that
            // could be kept compressed would be the wrong page after one edit.
            headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
            response
        }
    }
}

/// The theme and settings to draw with, answered for itself when the theme
/// named is not one this server may draw.
fn trial_of(state: &State, asked: PreviewBody) -> Result<Trial, Box<Response>> {
    let config = match kite_site::config::load(state.live.root()) {
        Ok(config) => config,
        Err(err) => {
            return Err(Box::new(api::fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                &err.0,
            )));
        }
    };
    let mut trial = Trial {
        theme: asked.theme,
        settings: asked.settings,
    };
    if trial.theme.is_empty() {
        trial.theme = config.theme.name.clone();
    }
    if let Some(problem) = unusable(state, &trial.theme) {
        return Err(Box::new(api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "theme",
            &problem,
        )));
    }
    if trial.settings.is_none() {
        trial.settings = Some(config.theme.settings.clone());
    }
    Ok(trial)
}

/// Why this theme cannot be drawn, or nothing when it can.
///
/// The words are the Go side's, because a client shows them: what differs is
/// which themes this implementation can draw at all.
fn unusable(state: &State, name: &str) -> Option<String> {
    let Some(path) = crate::theme::manifest_path(state.live.root(), name) else {
        return match name == crate::theme::BUILTIN {
            true => None,
            false => Some("no theme of that name is installed".to_owned()),
        };
    };
    // A directory without a manifest is not a theme the site installed.
    if !path.is_file() {
        return Some("no theme of that name is installed".to_owned());
    }
    match crate::theme::open(state.live.root(), name) {
        Err(problem) => Some(format!("this theme cannot be used: {problem}")),
        // A theme is a set of Go templates, and this implementation draws the
        // one Kite ships. Saying so is the honest answer: drawing the built-in
        // pages under another theme's name would show a site the author does
        // not have.
        Ok(_) => Some("this theme cannot be used: this server draws the built-in theme".to_owned()),
    }
}

/// The absolute address previews are served under, for the links a preview's
/// pages make to carry.
fn preview_prefix(headers: &HeaderMap) -> String {
    let scheme = match auth::secure(headers) {
        true => "https",
        false => "http",
    };
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    format!("{scheme}://{host}{PREFIX}/previews/")
}

fn preview_url(token: &str) -> String {
    format!("{PREFIX}/previews/{token}/")
}

fn no_such_preview() -> Response {
    api::fail(
        StatusCode::NOT_FOUND,
        "not_found",
        "no such preview; it may have been left unused too long",
    )
}

fn internal() -> Response {
    api::fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "this server could not write the answer",
    )
}

/// A site drawn with a theme or settings being tried.
#[derive(serde::Serialize)]
struct Preview {
    token: String,
    /// The preview's home page. Its links lead to its other pages, all drawn the
    /// same way, and nothing is written.
    url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_thirty_two_hex_digits_and_two_are_not_the_same() {
        let one = token();
        assert_eq!(one.len(), 32);
        assert!(one.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(one, token());
    }

    #[test]
    fn a_preview_left_unused_is_forgotten_before_one_more_is_kept() {
        let mut open = BTreeMap::new();
        let root = std::env::temp_dir().join("kite-preview-forget");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("kite.yaml"),
            "site:\n  title: t\n  baseURL: https://example.com\n",
        )
        .unwrap();
        let trial = Trial::default();
        for at in 0..LIMIT {
            open.insert(
                format!("{at}"),
                Drawn {
                    base: "https://example.com/".to_owned(),
                    site: draw(&root, "https://example.com/", &trial).unwrap(),
                    used: Instant::now(),
                },
            );
        }
        forget(&mut open);
        assert_eq!(open.len(), LIMIT - 1, "one place is left for the new one");
        std::fs::remove_dir_all(&root).ok();
    }
}
