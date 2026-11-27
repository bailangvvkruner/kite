//! The `/apps` half of the API: what the index lists, how the site stands with
//! each package, and installing or updating one.
//!
//! Nothing here reaches the index's addresses: a browser asks this server, which
//! fetches what it needs and serves a screenshot or an icon from its own cache.
//! That is what keeps reading a studio page from telling a third party which
//! package its owner is looking at.

// A handler that stops answers with the response it already built, and every
// caller does the same thing with it: `Err(response) => return response`. Boxing
// it would allocate once per refusal to shrink a value no caller looks inside.
#![allow(clippy::result_large_err)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};

use crate::api;
use crate::apps::client::{Client, Fault, Fetched, Problem};
use crate::apps::{self, App, Index, Installed, Tracked, install, track};
use crate::contents::State;
use crate::kind::Kind;
use crate::lock;

/// Who made a package.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Author {
    pub name: String,
    pub url: String,
}

/// A theme or a plugin the index lists, and how the site stands with it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AppInfo {
    pub kind: String,
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub official: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub homepage: String,
    pub repo: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Where this server serves the package's picture of itself, when the index
    /// names one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub screenshot: String,
    /// Where this server serves the package's icon.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// The newest version that works with this Kite, and why there is none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub problem: String,
    /// What that version does to a site.
    pub loads: Vec<String>,
    pub inject: i64,
    pub hooks: Vec<String>,
    /// The version the site has, when it came from the index or is the project
    /// the index names; a newer one; and whether the installed one is yanked.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub installed: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub update: String,
    #[serde(skip_serializing_if = "is_false")]
    pub yanked: bool,
    /// Why a package the site has is no longer listed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub delisted: String,
    /// The site has a package of this name that is not this one.
    #[serde(skip_serializing_if = "is_false")]
    pub other: bool,
}

/// One version of a package the index lists.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AppVersion {
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub published: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub requires: String,
    pub loads: Vec<String>,
    pub inject: i64,
    pub hooks: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub yanked: bool,
    /// Why it cannot be installed on this Kite.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// A package with every version the index lists, newest first.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AppDetail {
    #[serde(flatten)]
    pub info: AppInfo,
    pub versions: Vec<AppVersion>,
}

/// What the index lists, and when it was fetched.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AppList {
    pub items: Vec<AppInfo>,
    pub fetched: String,
    /// The index could not be fetched now, so this is the copy fetched then.
    #[serde(skip_serializing_if = "is_false")]
    pub offline: bool,
}

/// What updating a package would do.
#[derive(Debug, Clone, Default, Serialize)]
pub struct UpdatePlan {
    pub kind: String,
    pub id: String,
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The installed files differ from what was installed, which the update
    /// would replace, and how, for a person to read.
    pub changed: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    pub loads: Vec<String>,
    pub inject: i64,
    pub hooks: Vec<String>,
    /// For a plugin whose new version goes past what was agreed to.
    pub more_loads: Vec<String>,
    pub more_hooks: Vec<String>,
    pub injected: i64,
    pub grows: bool,
}

/// What a site's owner agreed an update may do.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Confirm {
    /// Replace files changed since the package was installed.
    pub overwrite: bool,
    /// Let a plugin's new version do more than it was agreed to.
    pub grant: bool,
}

/// Asks for a version of a package, or for the newest that works.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct InstallRequest {
    pub version: String,
}

/// Asks to update a package, with what its owner agreed to.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UpdateRequest {
    pub version: String,
    pub confirm: Confirm,
}

/// Answers an update that needs an agreement it was not given.
#[derive(Debug, Serialize)]
struct Needs {
    error: Detail,
    plan: UpdatePlan,
}

#[derive(Debug, Serialize)]
struct Detail {
    code: &'static str,
    message: String,
}

/// How a site stands with the index: the packages whose updates come from it,
/// and the name of every package it has.
#[derive(Debug, Default)]
struct Standing {
    tracked: BTreeMap<String, Tracked>,
    names: BTreeSet<String>,
}

fn key(kind: &str, id: &str) -> String {
    format!("{kind}/{id}")
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// The packages a site has, with what they say about themselves.
fn packages(state: &State) -> Vec<Installed> {
    let root = state.live.root();
    let mut packages = install::installed_themes(root);
    packages.extend(install::installed_plugins(root));
    packages
}

/// Reads what the site has against the index.
fn standing(state: &State, ix: &Index) -> Result<Standing, axum::response::Response> {
    let root = state.live.root();
    let file = lock::read(root).map_err(crate::contents::internal)?;
    let packages = packages(state);
    let mut st = Standing::default();
    for package in &packages {
        st.names.insert(key(package.kind.as_str(), &package.name));
    }
    let source = state.apps.get().map(|client| client.source().to_owned());
    let tracked = track(&packages, ix, &file, source.as_deref().unwrap_or_default());
    for one in tracked {
        st.tracked
            .insert(key(one.installed.kind.as_str(), &one.installed.name), one);
    }
    Ok(st)
}

/// A package as the site stands with it now.
fn app_info(a: &App, st: &Standing, lang: &str) -> AppInfo {
    let mut info = AppInfo {
        kind: a.kind.clone(),
        id: a.id.clone(),
        title: apps::text(&a.title, lang).to_owned(),
        description: apps::text(&a.description, lang).to_owned(),
        official: a.official,
        author: a.author.as_ref().map(|author| Author {
            name: author.name.clone(),
            url: author.url.clone(),
        }),
        license: a.license.clone(),
        homepage: a.homepage.clone(),
        repo: a.repo.clone(),
        tags: a.tags.clone(),
        loads: Vec::new(),
        hooks: Vec::new(),
        ..AppInfo::default()
    };
    if !a.screenshot.is_empty() {
        info.screenshot = format!(
            "{}/apps/{}/{}/screenshot",
            api::PREFIX,
            a.kind.as_str(),
            a.id
        );
    }
    if !a.icon.is_empty() {
        info.icon = format!("{}/apps/{}/{}/icon", api::PREFIX, a.kind, a.id);
    }
    match a.pick("", kite_core::VERSION) {
        Err(said) => info.problem = said,
        Ok(rel) => {
            info.version = rel.version.clone();
            info.loads = rel.loads.clone();
            info.inject = rel.inject;
            info.hooks = rel.hooks.clone();
        }
    }
    let name = key(&a.kind, &a.id);
    if let Some(t) = st.tracked.get(&name) {
        let status = t.status(kite_core::VERSION);
        info.installed = t.installed.version.clone();
        info.update = status.latest;
        info.yanked = status.yanked;
        info.delisted = status.delisted;
    } else if st.names.contains(&name) {
        info.other = true;
    }
    info
}

/// Reads the index for a request, answering for itself when it cannot.
async fn index(
    state: &State,
    refresh: bool,
) -> Result<(Arc<Index>, Fetched), axum::response::Response> {
    let Some(client) = state.apps.get() else {
        return Err(api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "internal",
            "this server cannot install from an index",
        ));
    };
    match ask(client, refresh).await {
        Ok(got) => Ok(got),
        Err(problem) => Err(fail_apps(problem)),
    }
}

/// Asking for the index is a network round trip in a blocking client, which a
/// request handler may not do on the runtime's own thread.
async fn ask(client: Arc<Client>, refresh: bool) -> Result<(Arc<Index>, Fetched), Problem> {
    let asked = tokio::task::spawn_blocking(move || client.index(refresh))
        .await
        .map_err(|err| Problem::from(Fault::Other, err.to_string()))?;
    let (index, got) = asked?;
    Ok((Arc::new(index), got))
}

/// Answers a failure of the index or of a package from it.
fn fail_apps(problem: Problem) -> axum::response::Response {
    let (status, code) = match problem.kind {
        Fault::Untrusted => (StatusCode::BAD_GATEWAY, "index_untrusted"),
        Fault::Unreachable => (StatusCode::BAD_GATEWAY, "index_unreachable"),
        _ => (StatusCode::BAD_REQUEST, "invalid_request"),
    };
    api::fail(status, code, &problem.message)
}

/// Fetches a release the way installing it does, off the runtime's thread.
async fn fetch(
    client: &Arc<Client>,
    app: &App,
    release: &apps::Release,
) -> Result<install::Package, axum::response::Response> {
    let client = client.clone();
    let app = app.clone();
    let release = release.clone();
    match tokio::task::spawn_blocking(move || install::fetch(&client, &app, &release)).await {
        Ok(Ok(package)) => Ok(package),
        Ok(Err(problem)) => Err(fail_apps(problem)),
        Err(err) => Err(crate::contents::internal(anyhow::anyhow!(err))),
    }
}

/// Finds the package a request names, answering for itself when the index does
/// not list it.
fn find_app(ix: &Index, kind: &str, id: &str) -> Result<App, axum::response::Response> {
    let Some(known) = Kind::of(kind) else {
        return Err(api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("the index lists themes and plugins, not {kind}"),
        ));
    };
    ix.find(known, id).cloned().ok_or_else(|| {
        api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("the index has no {kind} named {id}"),
        )
    })
}

/// Answers an update that needs an agreement it was not given, with the plan it
/// would carry out, so that a person can agree to it.
fn needs_confirmation(plan: UpdatePlan, message: String) -> axum::response::Response {
    let body = Needs {
        error: Detail {
            code: "update_needs_confirmation",
            message,
        },
        plan,
    };
    answer(StatusCode::CONFLICT, &body)
}

fn answer<T: Serialize>(status: StatusCode, value: &T) -> axum::response::Response {
    match api::succeed_with(status, value) {
        Ok(response) => response,
        Err(err) => crate::contents::internal(anyhow::anyhow!(err)),
    }
}

/// The one refusal every write starts with.
fn read_only(state: &State) -> Option<axum::response::Response> {
    (!state.writable).then(|| {
        api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        )
    })
}

/// A request body, decoded as the Go side decodes one for these routes.
async fn body_of<T: serde::de::DeserializeOwned + Default>(
    body: Body,
    sentence: &str,
) -> Result<T, Box<axum::response::Response>> {
    let bytes = match axum::body::to_bytes(body, 8 << 20).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return Err(Box::new(api::fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request",
                "the body is too large",
            )));
        }
    };
    if bytes.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_slice(&bytes).map_err(|err| {
        Box::new(api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            &format!("{sentence}: {err}"),
        ))
    })
}

/// The language a browser asks for, or nothing when it asks for no particular
/// one.
pub(crate) fn language(headers: &HeaderMap) -> String {
    let Some(raw) = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
    else {
        return String::new();
    };
    let mut best: Option<(f64, String)> = None;
    for part in raw.split(',') {
        let mut pieces = part.split(';');
        let tag = pieces
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if tag.is_empty() || tag == "*" {
            continue;
        }
        let mut weight = 1.0;
        for param in pieces {
            if let Some(value) = param.trim().strip_prefix("q=")
                && let Ok(value) = value.trim().parse::<f64>()
            {
                weight = value;
            }
        }
        if best.as_ref().is_none_or(|(top, _)| weight > *top) {
            best = Some((weight, tag));
        }
    }
    best.map(|(_, tag)| tag).unwrap_or_default()
}

/// One query parameter, percent-decoded.
fn param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key == name {
            return Some(unescape(value));
        }
    }
    None
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            b'%' if at + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).ok();
                match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        at += 3;
                    }
                    None => {
                        out.push(b'%');
                        at += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Lists the themes and plugins in the index, as the site stands with each. A
/// package no longer listed is left out, unless the site has it.
pub async fn list(state: &State, query: &str, headers: &HeaderMap) -> axum::response::Response {
    let kind = param(query, "kind");
    if let Some(kind) = &kind
        && Kind::of(kind).is_none()
    {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "kind",
            "kind is theme or plugin",
        );
    }
    let (ix, got) = match index(state, param(query, "refresh").as_deref() == Some("true")).await {
        Ok(got) => got,
        Err(response) => return response,
    };
    let st = match standing(state, &ix) {
        Ok(st) => st,
        Err(response) => return response,
    };
    let words = param(query, "q").unwrap_or_default();
    let words: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let lang = language(headers);
    let mut items = Vec::new();
    for a in &ix.apps {
        let installed = st.tracked.contains_key(&key(&a.kind, &a.id));
        if kind.as_ref().is_some_and(|kind| kind != &a.kind) {
            continue;
        }
        if !a.delisted.is_empty() && !installed {
            continue;
        }
        if !a.matches(&words) {
            continue;
        }
        items.push(app_info(a, &st, &lang));
    }
    answer(
        StatusCode::OK,
        &AppList {
            items,
            fetched: got.at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            offline: got.offline,
        },
    )
}

/// Describes a package in the index with every version it lists.
pub async fn detail(
    state: &State,
    kind: &str,
    id: &str,
    headers: &HeaderMap,
) -> axum::response::Response {
    let (ix, _) = match index(state, false).await {
        Ok(got) => got,
        Err(response) => return response,
    };
    let a = match find_app(&ix, kind, id) {
        Ok(a) => a,
        Err(response) => return response,
    };
    let st = match standing(state, &ix) {
        Ok(st) => st,
        Err(response) => return response,
    };
    let mut detail = AppDetail {
        info: app_info(&a, &st, &language(headers)),
        versions: Vec::new(),
    };
    for rel in &a.versions {
        let mut version = AppVersion {
            version: rel.version.clone(),
            published: rel.published.clone(),
            notes: rel.notes.clone(),
            requires: rel.requires.clone(),
            loads: rel.loads.clone(),
            inject: rel.inject,
            hooks: rel.hooks.clone(),
            yanked: rel.yanked,
            problem: String::new(),
        };
        if let Err(said) = a.fits(rel, kite_core::VERSION) {
            version.problem = said;
        }
        detail.versions.push(version);
    }
    answer(StatusCode::OK, &detail)
}

/// A picture fetched from the index, served as this server serves it: never
/// sniffed, and cacheable for a day.
fn picture_response(ctype: &str, data: Vec<u8>) -> axum::response::Response {
    (
        [
            (header::CONTENT_TYPE, ctype),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        data,
    )
        .into_response()
}

/// Serves a theme's picture of itself, which this server fetches, so that a
/// browser never has to reach the index's addresses.
pub async fn screenshot(state: &State, kind: &str, id: &str) -> axum::response::Response {
    let (ix, _) = match index(state, false).await {
        Ok(got) => got,
        Err(response) => return response,
    };
    let a = match find_app(&ix, kind, id) {
        Ok(a) => a,
        Err(response) => return response,
    };
    if a.screenshot.is_empty() {
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            "this package has no screenshot",
        );
    }
    let Some(client) = state.apps.get() else {
        return api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "internal",
            "this server cannot install from an index",
        );
    };
    let addr = a.screenshot.clone();
    match tokio::task::spawn_blocking(move || client.picture(&addr)).await {
        Ok(Ok((data, ctype))) => picture_response(&ctype, data),
        Ok(Err(problem)) => fail_apps(problem),
        Err(err) => crate::contents::internal(anyhow::anyhow!(err)),
    }
}

/// Serves a package's icon, which this server fetches as it fetches a
/// screenshot.
pub async fn icon(state: &State, kind: &str, id: &str) -> axum::response::Response {
    let (ix, _) = match index(state, false).await {
        Ok(got) => got,
        Err(response) => return response,
    };
    let a = match find_app(&ix, kind, id) {
        Ok(a) => a,
        Err(response) => return response,
    };
    if a.icon.is_empty() {
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            "this package has no icon",
        );
    }
    let Some(client) = state.apps.get() else {
        return api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "internal",
            "this server cannot install from an index",
        );
    };
    let addr = a.icon.clone();
    match tokio::task::spawn_blocking(move || client.icon(&addr)).await {
        Ok(Ok((data, ctype))) => picture_response(&ctype, data),
        Ok(Err(problem)) => fail_apps(problem),
        Err(err) => crate::contents::internal(anyhow::anyhow!(err)),
    }
}

/// Installs a package from the index. One of its name that the site has already
/// is replaced only when the request asks with `replace=true`.
pub async fn install(
    state: &State,
    kind: &str,
    id: &str,
    query: &str,
    headers: &HeaderMap,
    body: Body,
) -> axum::response::Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let request: InstallRequest = match body_of(body, "the body is not an install request").await {
        Ok(request) => request,
        Err(response) => return *response,
    };
    let (ix, _) = match index(state, false).await {
        Ok(got) => got,
        Err(response) => return response,
    };
    if let Err(said) = ix.usable() {
        return api::fail(StatusCode::BAD_REQUEST, "invalid_request", &said);
    }
    let a = match find_app(&ix, kind, id) {
        Ok(a) => a,
        Err(response) => return response,
    };
    let st = match standing(state, &ix) {
        Ok(st) => st,
        Err(response) => return response,
    };
    let exists = st.names.contains(&key(&a.kind, &a.id));
    if exists && param(query, "replace").as_deref() != Some("true") {
        return api::fail(
            StatusCode::CONFLICT,
            "conflict",
            &format!(
                "the site has a {} named {} already; send replace=true to replace it",
                a.kind, a.id
            ),
        );
    }
    let rel = match a.pick(&request.version, kite_core::VERSION) {
        Ok(rel) => rel.clone(),
        Err(said) => {
            return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", "version", &said);
        }
    };
    let Some(client) = state.apps.get() else {
        return api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "internal",
            "this server cannot install from an index",
        );
    };
    let package = match fetch(&client, &a, &rel).await {
        Ok(package) => package,
        Err(response) => return response,
    };
    let root = state.live.root().to_owned();
    if let Err(err) = install::put(&root, &package, exists, &client, &rel) {
        return crate::contents::internal(anyhow::anyhow!(err));
    }
    let after = match standing(state, &ix) {
        Ok(st) => st,
        Err(response) => return response,
    };
    answer(
        StatusCode::CREATED,
        &app_info(&a, &after, &language(headers)),
    )
}

/// What updating a package would do, worked out in full: the release it would
/// go to, its files, and whether the installed ones changed.
struct Planned {
    plan: UpdatePlan,
    package: install::Package,
    release: apps::Release,
}

/// Works out what updating a package the site has would do.
async fn plan(
    state: &State,
    tracked: &Tracked,
    version: &str,
) -> Result<Planned, axum::response::Response> {
    let rel = match tracked.app.pick(version, kite_core::VERSION) {
        Ok(rel) => rel.clone(),
        Err(said) => {
            return Err(api::fail(StatusCode::BAD_REQUEST, "invalid_request", &said));
        }
    };
    let Some(client) = state.apps.get() else {
        return Err(api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "internal",
            "this server cannot install from an index",
        ));
    };
    let package = fetch(&client, &tracked.app, &rel).await?;
    let mut plan = UpdatePlan {
        kind: tracked.installed.kind.as_str().to_owned(),
        id: tracked.installed.name.clone(),
        from: tracked.installed.version.clone(),
        to: rel.version.clone(),
        notes: rel.notes.clone(),
        loads: rel.loads.clone(),
        inject: rel.inject,
        hooks: rel.hooks.clone(),
        more_loads: Vec::new(),
        more_hooks: Vec::new(),
        ..UpdatePlan::default()
    };
    let dir = state.live.root().join(install::dir(
        tracked.installed.kind,
        &tracked.installed.name,
    ));
    match lock::tree_of(&dir) {
        Ok(tree) => match changed(&client, tracked, &tree).await {
            Ok(why) => {
                plan.changed = !why.is_empty();
                plan.why = why;
            }
            Err(response) => return Err(response),
        },
        Err(err) => return Err(crate::contents::internal(anyhow::anyhow!(err))),
    }
    if let Some(next) = &package.grant {
        let granted = tracked.granted();
        plan.loads = next.loads.clone();
        plan.inject = next.inject;
        plan.hooks = next.hooks.clone();
        plan.injected = granted.inject;
        plan.more_loads = added(&granted.loads, &next.loads);
        plan.more_hooks = added(&granted.hooks, &next.hooks);
        plan.grows = !next.exceeds(&granted).is_empty();
    }
    Ok(Planned {
        plan,
        package,
        release: rel,
    })
}

/// How an installed package's files, whose digest is `tree`, are not what was
/// installed, or nothing when they are.
async fn changed(
    client: &Arc<Client>,
    tracked: &Tracked,
    tree: &str,
) -> Result<String, axum::response::Response> {
    if let Some(entry) = &tracked.entry {
        if tree == entry.tree {
            return Ok(String::new());
        }
        return Ok(format!(
            "its files have changed since {} was installed",
            tracked.installed.version
        ));
    }
    let Some(rel) = tracked.app.release(&tracked.installed.version) else {
        return Ok(format!(
            "it was installed from an archive of {}, which the index does not list",
            tracked.installed.version
        ));
    };
    let same = fetch(client, &tracked.app, rel).await?;
    if lock::tree(&same.files) == tree {
        return Ok(String::new());
    }
    Ok(format!(
        "its files differ from {} in the index",
        tracked.installed.version
    ))
}

/// What `after` has that `before` does not.
fn added(before: &[String], after: &[String]) -> Vec<String> {
    after
        .iter()
        .filter(|one| !before.contains(one))
        .cloned()
        .collect()
}

/// Finds the package a request names among those the site has from the index.
async fn tracked(
    state: &State,
    ix: &Index,
    kind: &str,
    id: &str,
) -> Result<Tracked, axum::response::Response> {
    let a = find_app(ix, kind, id)?;
    let st = standing(state, ix)?;
    st.tracked
        .get(&key(&a.kind, &a.id))
        .cloned()
        .ok_or_else(|| {
            api::fail(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!(
                    "the site has no {} {} from the index to update",
                    a.kind, a.id
                ),
            )
        })
}

/// Says what updating a package would do, before it is asked to.
pub async fn update_plan(
    state: &State,
    kind: &str,
    id: &str,
    query: &str,
) -> axum::response::Response {
    let (ix, _) = match index(state, false).await {
        Ok(got) => got,
        Err(response) => return response,
    };
    let t = match tracked(state, &ix, kind, id).await {
        Ok(t) => t,
        Err(response) => return response,
    };
    let version = param(query, "version").unwrap_or_default();
    match plan(state, &t, &version).await {
        Ok(planned) => answer(StatusCode::OK, &planned.plan),
        Err(response) => response,
    }
}

/// Updates a package from the index. One whose files changed since it was
/// installed, or a plugin whose new version does more, is updated only when the
/// request says that was agreed to.
pub async fn update(
    state: &State,
    kind: &str,
    id: &str,
    headers: &HeaderMap,
    body: Body,
) -> axum::response::Response {
    if let Some(refusal) = read_only(state) {
        return refusal;
    }
    let request: UpdateRequest = match body_of(body, "the body is not an update request").await {
        Ok(request) => request,
        Err(response) => return *response,
    };
    let (ix, _) = match index(state, false).await {
        Ok(got) => got,
        Err(response) => return response,
    };
    if let Err(said) = ix.usable() {
        return api::fail(StatusCode::BAD_REQUEST, "invalid_request", &said);
    }
    let t = match tracked(state, &ix, kind, id).await {
        Ok(t) => t,
        Err(response) => return response,
    };
    let planned = match plan(state, &t, &request.version).await {
        Ok(planned) => planned,
        Err(response) => return response,
    };
    let mut needs = Vec::new();
    if planned.plan.changed && !request.confirm.overwrite {
        needs.push(format!(
            "{}, and the update would replace that",
            planned.plan.why
        ));
    }
    if planned.plan.grows && !request.confirm.grant {
        needs.push(format!(
            "the new version does more than {} was agreed to do",
            t.installed.name
        ));
    }
    if !needs.is_empty() {
        return needs_confirmation(planned.plan, needs.join("; "));
    }
    let Some(client) = state.apps.get() else {
        return api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "internal",
            "this server cannot install from an index",
        );
    };
    let root = state.live.root().to_owned();
    if let Err(err) = install::put(&root, &planned.package, true, &client, &planned.release) {
        return crate::contents::internal(anyhow::anyhow!(err));
    }
    let after = match standing(state, &ix) {
        Ok(st) => st,
        Err(response) => return response,
    };
    answer(
        StatusCode::OK,
        &app_info(&t.app, &after, &language(headers)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_the_one_the_browser_wants_most() {
        let mut headers = HeaderMap::new();
        assert_eq!(language(&headers), "");
        headers.insert(
            header::ACCEPT_LANGUAGE,
            "en-US,en;q=0.9,zh;q=0.8".parse().unwrap(),
        );
        assert_eq!(language(&headers), "en-us");
        headers.insert(header::ACCEPT_LANGUAGE, "*".parse().unwrap());
        assert_eq!(language(&headers), "", "a wildcard names no language");
        headers.insert(
            header::ACCEPT_LANGUAGE,
            "de;q=0.5, fr;q=0.9".parse().unwrap(),
        );
        assert_eq!(language(&headers), "fr");
        headers.insert(
            header::ACCEPT_LANGUAGE,
            "de;q=0.9, fr;q=0.9".parse().unwrap(),
        );
        assert_eq!(language(&headers), "de", "a tie is the first one said");
    }

    #[test]
    fn a_query_parameter_is_read_out_whole() {
        let query = "kind=theme&q=paper+theme&refresh=true";
        assert_eq!(param(query, "kind").as_deref(), Some("theme"));
        assert_eq!(param(query, "q").as_deref(), Some("paper theme"));
        assert_eq!(param(query, "refresh").as_deref(), Some("true"));
        assert_eq!(param(query, "missing"), None);
        assert_eq!(
            param("q=%E4%B8%AD%E6%96%87", "q").as_deref(),
            Some("中文"),
            "a query is escaped the way a path is"
        );
    }

    #[test]
    fn an_app_info_is_written_the_way_the_go_side_writes_one() {
        let index = Index::parse(
            br#"{"format":1,"generated":"2026-01-01T00:00:00Z","apps":[{
                "kind":"theme","id":"paper","official":true,"repo":"kite-plus/paper",
                "title":{"en":"Paper"},"description":{"en":"A theme"},"license":"MIT",
                "homepage":"https://github.com/kite-plus/paper","tags":["minimal"],
                "versions":[{"version":"0.2.0","api":"kite/v1","archive":{"urls":["https://x/paper.zip"],
                    "sha256":"aa","size":1}}]}]}"#,
        )
        .expect("parses");
        let a = index.find(Kind::Theme, "paper").expect("found");
        let info = app_info(a, &Standing::default(), "en");
        let json = serde_json::to_value(&info).expect("serializes");
        assert_eq!(json["kind"], "theme");
        assert_eq!(json["official"], true);
        assert_eq!(json["title"], "Paper");
        assert_eq!(json["repo"], "kite-plus/paper");
        assert_eq!(json["version"], "0.2.0");
        assert_eq!(
            json["loads"],
            serde_json::json!([]),
            "an empty list is said"
        );
        assert_eq!(json["hooks"], serde_json::json!([]));
        assert!(json.get("delisted").is_none(), "nothing says why it is out");
        assert!(json.get("other").is_none());
    }
}
