//! Signing in, and signing out.
//!
//! These are the two routes that mint and drop a cookie, and the only two that
//! answer without one. Signing in is where the shape of a session is decided:
//! the token, how long it lasts, and whether the browser is asked to keep it past
//! the window it was opened in.
//!
//! The password itself is never compared here: it is handed to the guard, which
//! costs one argon2 verification and counts the failures against the same
//! allowance a change of password does.

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::account;
use crate::api;
use crate::auth;
use crate::contents::State;
use crate::wire;

/// `POST /api/v1/auth/login`.
///
/// One message for a wrong name and a wrong password, because telling them apart
/// would turn the form into a way to ask whether an account exists.
pub async fn login(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if !state.guard.required() {
        return api::fail(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "this server has no account to sign in to",
        );
    }
    let creds: Credentials = match api::read(body).await {
        Ok(creds) => creds,
        Err(response) => return *response,
    };

    let issued = match state
        .guard
        .sign_in(&creds.user, &creds.password, creds.remember)
        .await
    {
        Ok(issued) => issued,
        Err(why) => return account::refused_sign_in(why),
    };

    let info = wire::SessionInfo {
        required: true,
        authenticated: true,
        user: issued.session.user.clone(),
        // The same instant a cookie carries, spelled the same way, so that a
        // client reading the answer and a client reading the cookie cannot
        // disagree about when the session ends.
        expires_at: Some(wire::instant(issued.session.expires)),
    };
    match api::succeed(&info) {
        Ok(response) => account::with_cookie(response, &issued.cookie(auth::secure(headers))),
        Err(err) => crate::contents::internal(err.into()),
    }
}

/// `POST /api/v1/auth/logout`.
///
/// Says nothing about whether there was a session to end: signing out of one that
/// has already expired is not an error a client can do anything with.
pub async fn logout(headers: &HeaderMap) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) =
        axum::http::HeaderValue::from_str(&auth::cleared_cookie(auth::secure(headers)))
    {
        response
            .headers_mut()
            .insert(axum::http::header::SET_COOKIE, value);
    }
    response
}

/// A sign-in attempt.
#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Credentials {
    user: String,
    password: String,
    /// Keeps the session past the browser window, for a person on their own
    /// machine who would rather not sign in every morning.
    remember: bool,
}
