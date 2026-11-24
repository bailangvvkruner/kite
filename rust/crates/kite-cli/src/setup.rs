//! `GET /api/v1/setup`: whether this server is still waiting for an owner.
//!
//! It is the gate the studio opens with, before anything else: a server nobody
//! has claimed shows the form that claims it, and every other server shows the
//! sign-in screen. That makes "not required" the answer a working studio needs,
//! and it is the only answer this implementation can give.
//!
//! The Go side asks two questions to get there. It counts as waiting when the
//! studio was asked for on an address other machines can reach and no account
//! exists -- a container, typically, with nowhere to run `kite auth` in. Then
//! whoever reaches the form first becomes the owner. This binary has no
//! accounts at all, so it cannot be in that state: `kite serve` refuses any
//! address but this machine (see [crate::serve]), which is the same rule
//! without the window. Saying "required": false is therefore the truth about
//! this server, rather than a placeholder for the Go side's answer.

use axum::response::Response;

use crate::api;
use crate::contents::internal;
use crate::wire;

/// `GET /api/v1/setup`.
pub async fn get() -> Response {
    match api::succeed(&wire::SetupState { required: false }) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    #[tokio::test]
    async fn a_server_with_no_accounts_is_never_waiting_for_one() {
        let response = get().await;
        assert_eq!(response.status(), StatusCode::OK);
    }
}
