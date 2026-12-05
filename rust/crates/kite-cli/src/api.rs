//! The API's surface: which endpoints exist, and which of them this
//! implementation answers.
//!
//! Most routes in the table still answer "not ported yet". That is not a
//! placeholder, it is the point of this file: the table is the one thing that
//! both implementations have to agree about, and a route that exists on one side
//! and not the other is how a client ends up with a button that sometimes works.
//! While the Go side forwards to this one, a 404 here would be a route the Go
//! side forgot it publishes, and a 501 is the truth.
//!
//! Ported so far: `GET /setup`, `GET /site`, `GET /auth/session`, `GET
//! /account`, `GET /account/avatar`, `GET /content-types`, `GET /settings`,
//! `PUT /settings`, `GET /contents`, `POST /contents`, `GET /contents/{id}`,
//! `GET /contents/{id}/media`, `GET /taxonomies`, `GET
//! /taxonomies/{taxonomy}/terms`, `POST /wordcount`.
//! The order they were ported in is the order a
//! browser meets them: a screen asks for the site, then whether setup is needed,
//! then who is signed in, and only then for the contents it draws. Working in
//! that order moves a screen per slice, which is the thing that can be checked;
//! working in table order would move none of them.
//!
//! The table is the Go side's `routes()` in `internal/api/api.go`, in this
//! router's path syntax. When a handler is ported, the entry stays and its
//! answer stops being 501.

use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

/// Where the API is mounted. Versioned in the path so a breaking change can be
/// introduced alongside, never in place.
pub const PREFIX: &str = "/api/v1";

/// The API's routes, as (method, path).
pub(crate) const ROUTES: &[(&str, &str)] = &[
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
    ("POST", "/import"),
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

/// The endpoints that answer without a session.
///
/// The description of the API is here because it is the same document for every
/// server of this version and carries nothing about this one; the rest are how a
/// caller gets a session in the first place.
const PUBLIC: &[&str] = &[
    "/openapi.json",
    "/setup",
    "/auth/session",
    "/auth/login",
    "/auth/logout",
];

/// [PUBLIC], and every doc comment above says why.
fn is_public(path: &str) -> bool {
    PUBLIC.contains(&path)
}

/// Whether this server asks for a session, and whether the caller has one.
///
/// It runs before the route is decided rather than after, because a caller who
/// may not call anything has no business learning which endpoints exist -- which
/// is why an unknown path and a real one are answered the same way here.
///
/// Three checks, in the order the Go side asks them: where the request came
/// from, whether the server is claimed at all, and then who is asking. Where it
/// came from comes first because a cross-site request carrying a valid cookie
/// is exactly the case that would pass the last check -- see [`crate::origin`].
fn gate(
    state: &crate::contents::State,
    method: &Method,
    path: &str,
    headers: &axum::http::HeaderMap,
) -> Option<Response> {
    // A request a page on another site caused is refused before anything about
    // this project is read: the browser sent the cookie because it was told to,
    // not because its owner asked for anything.
    if crate::origin::cross_site(method, headers, crate::origin::address(headers)) {
        return Some(fail(
            StatusCode::FORBIDDEN,
            "cross_origin",
            "this request came from another site and was refused",
        ));
    }
    // A server nobody has claimed has no account, so the check below would pass
    // everything through. The flow that claims it is the one open door, and it
    // is deliberately open, so nothing else may answer: an unconfigured server
    // is one anyone can reach, and its drafts are not a welcome message.
    if let Some(setup) = state.setup.as_ref()
        && setup.pending()
        && !crate::setup::PATHS.contains(&path)
    {
        return Some(fail(
            StatusCode::FORBIDDEN,
            "setup_required",
            "this server has not been set up yet",
        ));
    }
    let guard = &state.guard;
    if is_public(path) || !guard.required() {
        return None;
    }
    if guard.session(headers).is_some() {
        return None;
    }
    Some(fail(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "sign in to continue",
    ))
}

/// The router for everything under [PREFIX] is not a router at all: paths are
/// matched against the table by hand so that "no such endpoint" and "not that
/// verb" stay different answers, which a fallback alone cannot do.
///
/// Unknown paths are 404 and wrong methods are 405 before a single handler
/// runs, because a caller has to be able to tell them apart — the distinction a
/// client needs most when writes arrive next to reads.
/// The request itself, because one route stores what it is sent: a dispatcher
/// that took the method, the path and the headers apart would have nowhere to
/// put the body of a save.
pub async fn handle(
    state: std::sync::Arc<crate::contents::State>,
    request: axum::extract::Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();
    let Some(path) = path.strip_prefix(PREFIX) else {
        // Outside the API is the site: one page, rendered from the project as
        // the disk holds it now, or the site's own 404 page.
        return crate::render::page(
            state.live.root(),
            parts.uri.path(),
            &parts.method,
            &parts.headers,
            state.drafts,
            // Nothing is appended to this answer: it is the fallback for a
            // request that never reached the part of the server with a reload
            // hub, so a document of it is finished and sent as the asking
            // takes it.
            crate::render::Sent::Negotiated,
        );
    };
    let path = path.to_owned();
    if let Some(refusal) = gate(&state, &parts.method, &path, &parts.headers) {
        return refusal;
    }
    let query = parts.uri.query().unwrap_or_default().to_owned();
    // Whether this request is one that changes the project, which is what
    // decides whether the site has to be built again afterwards.
    //
    // An export is a `POST` that changes nothing: it builds into a directory of
    // its own and hands the archive over, so the site on disk is already the
    // one the next request would read. Rebuilding for it would read the whole
    // project to produce the bytes the export just produced.
    let writes = parts.method != Method::GET && parts.method != Method::HEAD && path != "/export";
    let response = answer(
        state.clone(),
        parts.method,
        &path,
        &query,
        &parts.headers,
        body,
    )
    .await;
    // A save is answered from the project as the disk now holds it, so the page
    // an author asks for a moment later has to be there. Asking the rebuild
    // loop is the same request the watcher makes when it notices the save,
    // arriving a debounce earlier -- and it is still one builder, writing one
    // directory, on one schedule. What is waited for is that builder's next
    // pass, because the response is a promise the request after this one relies
    // on: the studio saves a post and then reads it back by id, and an id the
    // index does not know yet is a 404 on a post that exists.
    //
    // Only a write, and only one that stored something: a request that was
    // refused changed nothing, and building for it would read the whole project
    // to produce the bytes that are already on disk.
    if writes && response.status().is_success() {
        crate::published::rebuild_and_wait().await;
    }
    response
}

async fn answer(
    state: std::sync::Arc<crate::contents::State>,
    method: Method,
    path: &str,
    query: &str,
    headers: &axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    // A `GET` route answers a `HEAD` too: what the caller asked with is a way
    // of getting the headers of that answer, and the body is dropped by the
    // transport rather than by the handler.
    let method = match method {
        Method::HEAD => Method::GET,
        other => other,
    };
    match verdict(&method, path) {
        Verdict::Unknown => {
            return fail(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("no such endpoint: {PREFIX}{path}"),
            );
        }
        Verdict::WrongVerb => {
            return fail(
                StatusCode::METHOD_NOT_ALLOWED,
                "invalid_request",
                &format!("{} is not allowed on {PREFIX}{path}", method.as_str()),
            );
        }
        Verdict::Known => {}
    }

    // Ported routes, one at a time. The entry in the table above stays either
    // way: it is the API's surface, not this implementation's progress.
    if method == Method::GET && path == "/openapi.json" {
        // The description of the API, which is generated on the Go side from
        // the types that answer it and served here as it comes.
        return crate::openapi::get().await;
    }
    if method == Method::GET {
        if path == "/setup" {
            return crate::setup::get(&state).await;
        }
        if path == "/site" {
            return crate::site::get(&state).await;
        }
        if path == "/auth/session" {
            // The only route here that reads a header rather than a file: what
            // it answers about is the caller, and the caller is the cookie.
            return crate::auth::get(&state, headers).await;
        }
        if path == "/account" {
            // The first of the two account reads: who is signed in, and what
            // the menu offers them.
            return crate::account::get(&state, headers).await;
        }
        if path == "/account/avatar" {
            return crate::account::avatar(&state, headers).await;
        }
        if path == "/content-types" {
            return crate::content_types::get(&state).await;
        }
        if path == "/apps" {
            return crate::apps::handlers::list(&state, query, headers).await;
        }
        if path == "/publish" {
            // Where the content has got to: a question about the repository the
            // site is served from, not about the site itself.
            return crate::publish::delivery(&state).await;
        }
        if path == "/github" {
            // How this project is linked to GitHub, which is a question about
            // this computer -- a file and a remote -- rather than about GitHub.
            return crate::publish::linked(&state).await;
        }
        if path == "/settings" {
            return crate::settings::get(&state).await;
        }
        if path == "/taxonomies" {
            return crate::taxonomies::get(&state).await;
        }
        if path == "/themes" {
            // Which themes this project has, as the studio lists them.
            return crate::themes::list(&state, headers).await;
        }
        if let Some(name) = capture("/themes/{name}", path) {
            return crate::themes::get(&state, &name, headers).await;
        }
        if let Some(name) = capture("/themes/{name}/screenshot", path) {
            return crate::themes::screenshot(&state, &name).await;
        }
        if path == "/plugins" {
            return crate::plugins::list(&state, headers).await;
        }
        if let Some(id) = capture("/plugins/{id}", path) {
            return crate::plugins::get(&state, &id, headers).await;
        }
        if let Some(taxonomy) = capture("/taxonomies/{taxonomy}/terms", path) {
            return crate::taxonomies::terms(&state, &taxonomy, query).await;
        }
        if let Some(rest) = path.strip_prefix("/taxonomies/") {
            // A term is addressed by its taxonomy and its own name, which may
            // hold a slash: the path arrives with the name escaped into one
            // segment, and it is decoded before it is compared with anything.
            let mut segments = rest.split('/');
            let (Some(taxonomy), Some("terms"), Some(term), None) = (
                segments.next(),
                segments.next(),
                segments.next(),
                segments.next(),
            ) else {
                // A deeper path is one this side does not answer yet, and a
                // term whose own name holds a slash arrives escaped, so this
                // branch is only about routes nobody has ported.
                return unported(&method, path);
            };
            if let (Some(taxonomy), Some(term)) = (decode(taxonomy), decode(term))
                && !term.is_empty()
            {
                return crate::terms::get(&state, &taxonomy, &term).await;
            }
            // A path under one term that this side has not ported answers 501
            // rather than an empty answer, as an unported route does anywhere.
            return unported(&method, path);
        }
        if path == "/contents" {
            return crate::contents::list(&state, query).await;
        }
        if let Some(id) = capture("/contents/{id}", path) {
            return crate::contents::get(&state, &id).await;
        }
        if let Some(id) = capture("/contents/{id}/media", path) {
            return crate::media::list(&state, &id).await;
        }
    }

    // The index of themes and plugins, and installing from it. One path shape
    // carries six routes, so the segments are read here rather than by the
    // table alone.
    if let Some(rest) = path.strip_prefix("/apps/") {
        let mut segments = rest.split('/');
        let kind = segments.next().unwrap_or_default();
        let id = segments.next().unwrap_or_default();
        let tail = segments.next();
        if !kind.is_empty()
            && !id.is_empty()
            && segments.next().is_none()
            && let (Some(kind), Some(id)) = (decode(kind), decode(id))
        {
            match (method.clone(), tail) {
                (Method::GET, None) => {
                    return crate::apps::handlers::detail(&state, &kind, &id, headers).await;
                }
                (Method::GET, Some("screenshot")) => {
                    return crate::apps::handlers::screenshot(&state, &kind, &id).await;
                }
                (Method::GET, Some("icon")) => {
                    return crate::apps::handlers::icon(&state, &kind, &id).await;
                }
                (Method::POST, Some("install")) => {
                    return crate::apps::handlers::install(
                        &state, &kind, &id, query, headers, body,
                    )
                    .await;
                }
                (Method::GET, Some("update")) => {
                    return crate::apps::handlers::update_plan(&state, &kind, &id, query).await;
                }
                (Method::POST, Some("update")) => {
                    return crate::apps::handlers::update(&state, &kind, &id, headers, body).await;
                }
                _ => {}
            }
        }
    }

    // A read that arrives as a request body: a count is about the draft the
    // editor is holding, which is not on disk anywhere yet, and so is the page
    // a preview draws of it.
    if method == Method::POST && path == "/wordcount" {
        return crate::wordcount::post(&state, body).await;
    }
    if method == Method::POST && path == "/preview" {
        return crate::preview::post(&state, query, body).await;
    }

    // A theme, or a setting, tried on the whole site: every page of it is drawn
    // with the trial, at an address of its own, and the project is read rather
    // than written.
    if method == Method::POST && path == "/previews" {
        return crate::previews::open(&state, headers, body).await;
    }
    // A theme is installed as the zip archive it travels as, and removed by
    // name. The one built into Kite cannot be either, and the one in use cannot
    // be removed: both are the store's rules seen from the API.
    if method == Method::POST && path == "/themes" {
        return crate::themes::install(&state, query, headers, body).await;
    }
    if method == Method::DELETE
        && let Some(name) = capture("/themes/{name}", path)
    {
        return crate::themes::remove(&state, &name).await;
    }
    // A plugin is the same three writes, through the same store: installed as
    // an archive, removed by id, and turned on or off -- the last of which is
    // `plugins.enabled` changed by one, because its order is the order a build
    // runs them in.
    if method == Method::POST && path == "/plugins" {
        return crate::plugins::install(&state, query, headers, body).await;
    }
    if method == Method::PUT
        && let Some(id) = capture("/plugins/{id}/enabled", path)
    {
        return crate::plugins::switch(&state, headers, &id, body).await;
    }
    if method == Method::DELETE
        && let Some(id) = capture("/plugins/{id}", path)
    {
        return crate::plugins::remove(&state, &id).await;
    }
    if let Some(rest) = path.strip_prefix("/previews/") {
        let (token, within) = match rest.split_once('/') {
            Some((token, within)) => (token, Some(within)),
            None => (rest, None),
        };
        match (&method, within) {
            (&Method::PUT, None) => {
                return crate::previews::update(&state, headers, token, body).await;
            }
            (&Method::DELETE, None) => return crate::previews::close(&state, token),
            (&Method::GET | &Method::HEAD, Some(_)) => {
                return crate::previews::page(
                    &state,
                    token,
                    &format!("{PREFIX}{path}"),
                    &method,
                    headers,
                );
            }
            _ => {}
        }
    }

    // A publish is a write in two halves: what it would do, and doing it. Both
    // are asked in one request each, and both look before they act.
    if method == Method::POST && path == "/publish/preflight" {
        return crate::publish::preflight(&state, body).await;
    }
    if method == Method::POST && path == "/publish" {
        return crate::publish::post(&state, body).await;
    }
    // The second half on its own: what is already committed can be sent again
    // without making a commit nobody asked for.
    if method == Method::POST && path == "/publish/push" {
        return crate::publish::push(&state, body).await;
    }

    // The release the site builds with: a write that asks another computer
    // for one file, and records what it answered in `kite.lock`.
    if method == Method::POST && path == "/site/pin" {
        return crate::pin::post(&state).await;
    }
    if method == Method::POST && path == "/setup" {
        // Claiming the server: the only write that answers to a caller nobody
        // has ever checked, because there is nothing yet to check them against.
        return crate::setup::post(&state, headers, body).await;
    }
    // Signing in is how a session is minted, and it is one of the two questions a
    // caller without one may ask. Signing out is the other, and it answers even
    // when there was no session to end.
    if method == Method::POST && path == "/auth/login" {
        return crate::sessions::login(&state, headers, body).await;
    }
    if method == Method::POST && path == "/auth/logout" {
        return crate::sessions::logout(headers).await;
    }

    // The first write, and the shape every write that follows keeps: the same
    // `If-Match` requirement and the same refusal for a deployment started
    // without `--write`.
    if method == Method::PUT && path == "/settings" {
        return crate::settings::update(&state, headers, body).await;
    }

    // The account's own two forms: the password that guards it, and the sessions
    // that password signs. Both confirm the current password rather than trusting
    // the cookie alone, so that whoever finds a signed-in browser cannot lock its
    // owner out of it.
    if method == Method::PUT && path == "/account/profile" {
        return crate::account::put_profile(&state, headers, body).await;
    }
    if method == Method::PUT && path == "/account/avatar" {
        return crate::account::upload_avatar(&state, headers, body).await;
    }
    if method == Method::DELETE && path == "/account/avatar" {
        return crate::account::remove_avatar(&state, headers).await;
    }
    if method == Method::PUT && path == "/account/credentials" {
        return crate::account::put_credentials(&state, headers, body).await;
    }
    if method == Method::DELETE && path == "/account/credentials" {
        return crate::account::delete_credentials(&state, headers, body).await;
    }
    if method == Method::DELETE && path == "/account/sessions" {
        return crate::account::end_sessions(&state, headers).await;
    }
    // Forgetting the token a connect saved. The answer is the link as it now
    // stands, because a token the environment gave cannot be taken away here.
    if method == Method::DELETE && path == "/github" {
        return crate::publish::forget(&state).await;
    }
    // And making one: the first write here that asks a network, in the order
    // that makes a refusal leave the project as it was found.
    if method == Method::PUT && path == "/github" {
        return crate::publish::connect(&state, body).await;
    }
    // The whole site, built as a deployment would get it and handed over as an
    // archive. A `POST` although it changes nothing, because it costs a whole
    // build: a page elsewhere must not be able to make a studio do one by
    // linking here.
    if method == Method::POST && path == "/export" {
        return crate::export::post(&state, query).await;
    }
    if method == Method::POST && path == "/import" {
        return crate::import::post(&state, headers, query, body).await;
    }

    // A term renamed or removed reaches every item carrying it, so both are
    // writes on a set rather than on an item: the same `If-Match` requirement,
    // and the same ETag sent back as the term they were shown.
    if let Some(rest) = path.strip_prefix("/taxonomies/") {
        let mut segments = rest.split('/');
        if let (Some(taxonomy), Some("terms"), Some(term), None) = (
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next(),
        ) && let (Some(taxonomy), Some(term)) = (decode(taxonomy), decode(term))
            && !term.is_empty()
        {
            match method {
                Method::PUT => {
                    return crate::terms::rename(&state, headers, &taxonomy, &term, body).await;
                }
                Method::DELETE => {
                    return crate::terms::remove(&state, headers, &taxonomy, &term).await;
                }
                _ => {}
            }
        }
    }

    // The first write of an item: everything the store owns -- the id, the
    // address, the timestamps -- is decided here rather than by the client.
    if method == Method::POST && path == "/contents" {
        return crate::create::post(&state, headers, body).await;
    }
    // The second: an edit is addressed by identity and guarded by the revision
    // it was made against, so a draft that arrives against a stale version is
    // refused rather than written over somebody else's work.
    if method == Method::PUT
        && let Some(id) = capture("/contents/{id}", path)
    {
        return crate::update::put(&state, headers, &id, body).await;
    }
    // The trash: a delete keeps the file and marks it, a restore takes the mark
    // out again, and both are addressed by identity and guarded by revision.
    if method == Method::DELETE
        && let Some(id) = capture("/contents/{id}", path)
    {
        return crate::trash::delete(&state, headers, &id).await;
    }
    if method == Method::POST
        && let Some(id) = capture("/contents/{id}/restore", path)
    {
        return crate::trash::restore(&state, headers, &id).await;
    }

    // The first upload: a file is stored beside the item it was dropped on, and
    // the answer says where the bytes went and what belongs in the markdown.
    if method == Method::POST
        && let Some(id) = capture("/contents/{id}/media", path)
    {
        return crate::media::upload(&state, headers, &id, body).await;
    }
    // And the same for the site itself, for a file that belongs to no one item.
    if method == Method::POST && path == "/media" {
        return crate::media::upload_site(&state, headers, body).await;
    }
    // A file the item already keeps, replaced where it is. The name is its path
    // within the bundle, so it arrives escaped into one segment and is decoded
    // before it is compared with anything.
    if let Some((id, name)) = media_of(path) {
        if method == Method::PUT {
            return crate::media::replace(&state, headers, &id, &name, body).await;
        }
        // And a file taken out of it, named the same way. A delete carries no
        // body, so what the request holds is dropped rather than read.
        if method == Method::DELETE {
            return crate::media::remove(&state, &id, &name).await;
        }
    }

    // Ported, or not. Until one is, the honest answer is that this
    // implementation does not answer it, rather than an empty success.
    unported(&method, path)
}

/// The honest answer for a route this implementation has a name for and no
/// handler behind, said in as many words.
///
/// It is a 501 rather than a 404 so that a client can tell "this server is
/// unfinished" from "your URL is wrong", and so that a half-finished migration
/// is never mistaken for a working one.
fn unported(method: &Method, path: &str) -> Response {
    fail(
        StatusCode::NOT_IMPLEMENTED,
        "internal",
        &format!("not ported yet: {} {PREFIX}{path}", method.as_str()),
    )
}

/// What the route table says about a request, before a handler is involved.
///
/// It knows nothing about what is implemented: those are different questions,
/// and keeping them apart is what lets a route answer 501 honestly instead of
/// disappearing from the API while it waits its turn.
#[derive(Debug, PartialEq)]
enum Verdict {
    Unknown,
    WrongVerb,
    Known,
}

fn verdict(method: &Method, path: &str) -> Verdict {
    let (mut exists, mut allowed) = (false, false);
    for (route_method, route) in ROUTES {
        if matches(route, path) {
            exists = true;
            allowed |= *route_method == method.as_str();
        }
    }
    match (exists, allowed) {
        (false, _) => Verdict::Unknown,
        (true, false) => Verdict::WrongVerb,
        (true, true) => Verdict::Known,
    }
}

/// The value of a single-segment parameter, when the path matches the pattern.
///
/// Only the routes this implementation answers need this; the table above turns
/// existence and verbs into answers without knowing what an id is.
///
/// The value is decoded the way the router decodes one: a path arrives escaped,
/// and `%30` is the character `0` rather than the three characters that spell
/// it. A segment that cannot be decoded is no match, because there is nothing
/// to hand a handler.
fn capture(pattern: &str, path: &str) -> Option<String> {
    let mut route = pattern.split('/');
    let mut asked = path.split('/');
    let mut found = None;
    loop {
        match (route.next(), asked.next()) {
            (None, None) => return found,
            (Some(segment), Some(value)) if segment.starts_with('{') && segment.ends_with('}') => {
                if value.is_empty() {
                    return None;
                }
                found = Some(decode(value)?);
            }
            (Some(segment), Some(value)) if segment == value => {}
            _ => return None,
        }
    }
}

/// An item and the path of one of its files, read out of a media route.
///
/// The file's name is one path segment holding its own slashes escaped, and the
/// id is another, so both are decoded before anyone compares them.
fn media_of(path: &str) -> Option<(String, String)> {
    let rest = path.strip_prefix("/contents/")?;
    let (id, name) = rest.split_once("/media/")?;
    // A deeper path is not a file's name: the name arrives escaped into one
    // segment, so a slash here means a route this side has not ported.
    if id.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    Some((decode(id)?, decode(name)?))
}

/// A percent-encoded path segment as the characters it stands for.
///
/// Left alone when it holds no escapes, so the ordinary case costs nothing and
/// an id that happens to contain a `%` is not mistaken for a broken escape --
/// `%` itself has to be written `%25`, which is the only way it can arrive.
fn decode(segment: &str) -> Option<String> {
    if !segment.contains('%') {
        return Some(segment.to_owned());
    }
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'%' {
            out.push(bytes[at]);
            at += 1;
            continue;
        }
        let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
        out.push(u8::from_str_radix(hex, 16).ok()?);
        at += 3;
    }
    // A segment is a sequence of bytes that has to be text to be an id, and
    // text that survives decoding is what the Go side hands its handlers too.
    String::from_utf8(out).ok()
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
                // A parameter is one segment of a path, and a path segment is
                // not empty: `/contents/` is not `/contents/{id}` with an empty
                // id, which is what the Go router decides too -- its wildcard
                // matches a non-empty segment only.
                if !is_param && segment != asked {
                    return false;
                }
                if is_param && asked.is_empty() && !segment.starts_with("{*") {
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
    #[serde(skip_serializing_if = "String::is_empty")]
    field: String,
}

pub(crate) fn fail(status: StatusCode, code: &'static str, message: &str) -> Response {
    failing(status, code, message, "")
}

/// [`fail`] for a request whose fault is one input, which the answer names.
pub(crate) fn fail_field(
    status: StatusCode,
    code: &'static str,
    field: &str,
    message: &str,
) -> Response {
    failing(status, code, message, field)
}

fn failing(status: StatusCode, code: &'static str, message: &str, field: &str) -> Response {
    let mut body = serde_json::to_vec(&Body {
        error: Detail {
            code,
            message: message.to_owned(),
            field: field.to_owned(),
        },
    })
    // A struct of a string and a string reference: this cannot fail, and if it
    // ever did, an empty body would be worse than the panic.
    .expect("an error body of two strings fails to serialize only if serde is broken");
    // The Go side writes one line of JSON and a newline; a diff that has to
    // know which side wrote it is a diff nobody can use.
    body.push(b'\n');
    // And the message quotes what the caller sent -- an id, a field -- so it is
    // escaped the way the Go side escapes it, or an answer about an id with an
    // `&` in it would differ from the same answer about the same id.
    let body = crate::wire::go_escape(&body);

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

/// One query parameter, percent-decoded.
///
/// A parameter is read the way a browser's query string is written: `+` is a
/// space and `%` names a byte, which is what Go's `URL.Query` does before a
/// handler ever sees a value.
pub(crate) fn parameter(query: &str, name: &str) -> Option<String> {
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
                        out.push(bytes[at]);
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

/// Reads a request's JSON as the Go side's decoder does.
///
/// An empty body is an end of file, a second document is refused in the same
/// words whatever it is, and a field the route does not have is named rather
/// than dropped: silently ignoring one lets a client believe a value it sent is
/// being honored.
pub(crate) async fn read<T: serde::de::DeserializeOwned>(
    body: axum::body::Body,
) -> Result<T, Box<Response>> {
    /// The same size a save may be.
    const MAX_BODY: usize = 8 << 20;

    let bytes = axum::body::to_bytes(body, MAX_BODY).await.map_err(|_| {
        Box::new(fail(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid_request",
            "the body is too large",
        ))
    })?;
    // A document of `null` is a value Go's decoder reads as "nothing to
    // change" rather than as a body of the wrong shape, and a client that has
    // nothing to say sends exactly that.
    let bytes = if bytes.trim_ascii() == b"null" {
        axum::body::Bytes::from_static(b"{}")
    } else {
        bytes
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(value) => Ok(value),
        Err(err) => Err(Box::new(fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            &malformed(&err, &bytes),
        ))),
    }
}

/// Go's sentence for a body it could not read.
fn malformed(err: &serde_json::Error, bytes: &[u8]) -> String {
    // A body of nothing, or of nothing but spaces, reaches Go's decoder as an
    // end of file before anything else can be said about it.
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return "malformed body: EOF".to_owned();
    }
    if err.to_string().starts_with("trailing characters") {
        return "the body carries more than one document".to_owned();
    }
    let text = crate::draft::without_position(err);
    // serde names an unknown field in backquotes and then lists every field it
    // would have accepted; the part a client can act on is the name.
    if let Some(rest) = text.strip_prefix("unknown field `")
        && let Some((field, _)) = rest.split_once('`')
    {
        return format!("malformed body: json: unknown field {field:?}");
    }
    format!("malformed body: {text}")
}

/// A successful answer, written the way the Go side writes one: the value as one
/// line of JSON and a newline, escaped so that the two can be compared byte for
/// byte, and never cacheable because what it describes changes under the browser.
pub(crate) fn succeed<T: Serialize>(value: &T) -> Result<Response, serde_json::Error> {
    succeed_with(StatusCode::OK, value)
}

/// [`succeed`] for an answer that is not a plain OK -- a file was created, so a
/// 201, and the body is written the same way.
pub(crate) fn succeed_with<T: Serialize>(
    status: StatusCode,
    value: &T,
) -> Result<Response, serde_json::Error> {
    let mut body = serde_json::to_vec(value)?;
    body.push(b'\n');
    Ok((
        status,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        crate::wire::go_escape(&body),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict_of(method: &str, path: &str) -> Verdict {
        verdict(&Method::from_bytes(method.as_bytes()).unwrap(), path)
    }

    #[test]
    fn a_route_that_does_not_exist_is_a_404() {
        assert_eq!(verdict_of("GET", "/nope"), Verdict::Unknown);
        assert_eq!(verdict_of("GET", "/contents/a/b/c"), Verdict::Unknown);
    }

    #[test]
    fn a_route_that_exists_under_another_verb_is_a_405() {
        assert_eq!(verdict_of("POST", "/site"), Verdict::WrongVerb);
        assert_eq!(verdict_of("GET", "/auth/login"), Verdict::WrongVerb);
    }

    #[test]
    fn a_route_that_exists_and_is_answered_is_known() {
        assert_eq!(verdict_of("GET", "/contents/abc"), Verdict::Known);
        // And one that is not answered yet is still a route: its turn has not
        // come, which is a different thing from not existing.
        assert_eq!(verdict_of("GET", "/site"), Verdict::Known);
        assert_eq!(verdict_of("PUT", "/contents/abc"), Verdict::Known);
    }

    #[test]
    fn parameters_match_one_segment() {
        assert!(matches("/contents/{id}", "/contents/abc"));
        assert!(!matches("/contents/{id}", "/contents"));
        assert!(!matches("/contents/{id}", "/contents/abc/media"));
        // A parameter is one *non-empty* segment, which is what a wildcard is
        // in the Go router too: `/contents/` is not `/contents/{id}` with an
        // empty id, it is a route that does not exist.
        assert!(!matches("/contents/{id}", "/contents/"));
        assert!(!matches(
            "/taxonomies/{taxonomy}/terms/{term}",
            "/taxonomies/t/terms/"
        ));
        assert!(matches(
            "/contents/{id}/media/{name}",
            "/contents/abc/media/a.png"
        ));
    }

    #[test]
    fn a_parameter_is_read_out_whole() {
        assert_eq!(
            capture("/contents/{id}", "/contents/01ABC"),
            Some("01ABC".to_owned())
        );
        assert_eq!(capture("/contents/{id}", "/contents"), None);
        assert_eq!(capture("/contents/{id}", "/site"), None);
    }

    #[test]
    fn a_parameter_is_decoded_before_it_is_handed_over() {
        // The first character of an id, escaped: the same id.
        assert_eq!(
            capture("/contents/{id}", "/contents/%301J8"),
            Some("01J8".to_owned())
        );
        // A slash that belongs to the value rather than to the path.
        assert_eq!(
            capture("/contents/{id}", "/contents/a%2Fb"),
            Some("a/b".to_owned())
        );
        // Text outside ASCII arrives as bytes and stays text.
        assert_eq!(
            capture("/contents/{id}", "/contents/%E4%B8%AD"),
            Some("中".to_owned())
        );
        // An escape that is not one leaves nothing to look up.
        assert_eq!(capture("/contents/{id}", "/contents/%zz"), None);
        assert_eq!(capture("/contents/{id}", "/contents/a%4"), None);
        // A percent that was escaped is a percent.
        assert_eq!(
            capture("/contents/{id}", "/contents/100%25"),
            Some("100%".to_owned())
        );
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
