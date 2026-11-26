//! The first run of a server nobody has claimed yet.
//!
//! A project made of files is installed by running a command in its directory,
//! and the questions are asked in the terminal it was started from. A server is
//! not: a container has no terminal to type into, and the person who brought it
//! up is looking at a browser. So the same installation is asked for through the
//! API instead, and these two endpoints are the whole of it.
//!
//! It is not an authenticated flow. Until it finishes there is no account for a
//! request to be checked against, so whoever reaches the form first becomes the
//! owner. What the flow does do is answer nothing else in the meantime:
//! [crate::api] refuses every other path, reads included, while
//! [Setup::pending] is true, so the window is one to claim an empty studio
//! rather than to read somebody's drafts. That window is the cost of being able
//! to install a server from a browser at all, and it is closed by giving the
//! server an account before it is reachable -- `kite auth set-password`, or
//! KITE_ADMIN_USER with KITE_ADMIN_PASSWORD -- which skips the flow entirely.
//!
//! The flow itself is started by [crate::serve], and only where the Go side
//! starts one: on an address other machines can reach, in a project with no
//! account. A studio on this machine alone is nobody else's business, and an
//! open one there is how it has always been.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::Value as Json;

use crate::account;
use crate::api;
use crate::auth;
use crate::contents::{self, State};
use crate::settings;
use crate::wire;

/// The addresses that answer while a server is waiting to be set up.
///
/// Everything else is refused, including reads. The session endpoint is here
/// because the studio asks it before it asks anything else, and the API
/// description because a client may be written against it before the server it
/// talks to has an owner.
pub const PATHS: &[&str] = &["/openapi.json", "/setup", "/auth/session"];

/// The first run of one server.
///
/// One flag, and it only ever goes one way: a server that has been set up does
/// not become unconfigured while it runs, because the account it just wrote is
/// the account it is now guarding with. A restart reads the file and starts
/// without a flow at all.
pub struct Setup {
    done: AtomicBool,
}

impl Setup {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            done: AtomicBool::new(false),
        })
    }

    /// Whether this server still has to be set up.
    pub fn pending(&self) -> bool {
        !self.done.load(Ordering::SeqCst)
    }

    /// Closes the flow. Nothing is written here: the account is on disk before
    /// this is called, and a failure anywhere before it leaves setup open and
    /// the form usable rather than a server nobody can sign in to.
    fn finish(&self) {
        self.done.store(true, Ordering::SeqCst);
    }
}

/// `GET /api/v1/setup`: whether this server still needs an owner, and what the
/// form starts from.
pub async fn get(state: &State) -> Response {
    match waiting(state) {
        // Not waiting: the rest of the answer is absent, and a client goes
        // straight to the studio.
        None => answer(&wire::SetupState::nothing()),
        Some(_) => answer(&wire::SetupState {
            required: true,
            // The project's own description, so that the form starts from the
            // real values rather than from blanks: this is the one moment when
            // the site's settings can be answered without an account, and it is
            // the site describing itself, not its content.
            site: Some(described(state).await),
            user: "admin".to_owned(),
            min_password_length: auth::MIN_PASSWORD_LENGTH,
            new_site: false,
        }),
    }
}

/// `POST /api/v1/setup`: describes the site, creates the one account that will
/// guard it, and signs it in.
///
/// The settings are written before the account, because writing the account is
/// what ends the flow: a failure anywhere leaves setup still open and the form
/// still usable, rather than a server nobody can sign in to.
pub async fn post(state: &State, headers: &HeaderMap, body: Body) -> Response {
    let Some(setup) = waiting(state) else {
        return already();
    };
    let request: Form = match api::read(body).await {
        Ok(request) => request,
        Err(response) => return *response,
    };

    // The same refusal a save gets, for the same reason: setup writes the site's
    // own description and an account, and a deployment started without `--write`
    // has nowhere to put either.
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }

    let values = match described_values(&request.site) {
        Ok(values) => values,
        Err((path, problem)) => {
            return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", &path, &problem);
        }
    };
    let user = match request.user.trim() {
        "" => "admin".to_owned(),
        named => named.to_owned(),
    };
    // Checked here as well as in the store, so that a password too short to keep
    // is refused before the site's own settings have been rewritten.
    if request.password.chars().count() < auth::MIN_PASSWORD_LENGTH as usize {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "password",
            &format!(
                "a password needs at least {} characters",
                auth::MIN_PASSWORD_LENGTH
            ),
        );
    }

    let project = state.project().await;
    if let Err(problem) = settings::write_setup(&project.root, &values) {
        return api::fail(StatusCode::BAD_REQUEST, "invalid_request", &problem);
    }

    let account = match auth::set_password(&project.root, &user, &request.password) {
        Ok(account) => account,
        Err(refusal) => return account::refused_account(refusal),
    };
    if let Err(refusal) = state.guard.adopt(account) {
        return account::refused_account(refusal);
    }
    setup.finish();

    // Signed in on the spot. Asking for the password again, one field below
    // where it was just chosen, would be ceremony rather than a check.
    let issued = match state.guard.start() {
        Ok(issued) => issued,
        Err(why) => return account::refused_sign_in(why),
    };
    let info = wire::SessionInfo {
        // The studio is still the studio that had to be claimed, and this
        // browser is now the one that claimed it.
        required: true,
        authenticated: true,
        user: issued.session.user.clone(),
        expires_at: Some(wire::instant(issued.session.expires)),
    };
    match api::succeed(&info) {
        Ok(response) => account::with_cookie(response, &issued.cookie(auth::secure(headers))),
        Err(err) => contents::internal(err.into()),
    }
}

/// The flow of this server, when it is still waiting.
fn waiting(state: &State) -> Option<&Arc<Setup>> {
    state.setup.as_ref().filter(|setup| setup.pending())
}

/// The site as the project describes it now, in the shape the form reads.
async fn described(state: &State) -> wire::SiteSettings {
    let project = state.project().await;
    let site = &project.config.site;
    wire::SiteSettings {
        title: site.title.clone(),
        description: site.description.clone(),
        base_url: site.base_url.clone(),
        language: site.language.clone(),
        author: site.author.clone(),
        ..wire::SiteSettings::default()
    }
}

/// The form as configuration values, refusing the ones the settings endpoint
/// would refuse and for the same reasons.
///
/// A description nobody wrote is left out rather than written empty: a key set
/// to "" in the configuration file reads as a decision, and this one would be an
/// unanswered optional question.
///
/// A refusal is the field and what is wrong with it, not an answer: the shape of
/// an answer is the caller's to choose, and a reply that is a whole response is
/// carried by every successful return as well.
///
/// Shared with [crate::first_site], which writes the same answers into the same
/// file for a folder that has no configuration to rewrite yet: a project made
/// in a browser should be refused exactly what a settings page would refuse.
pub(crate) fn described_values(
    site: &wire::SiteSettings,
) -> Result<Vec<(String, String)>, (String, String)> {
    let mut values: Vec<(String, String)> = vec![
        ("site.baseURL".to_owned(), site.base_url.trim().to_owned()),
        ("site.language".to_owned(), site.language.trim().to_owned()),
        ("site.title".to_owned(), site.title.trim().to_owned()),
    ];
    if let about = site.description.trim()
        && !about.is_empty()
    {
        values.push(("site.description".to_owned(), about.to_owned()));
    }
    if let who = site.author.trim()
        && !who.is_empty()
    {
        values.push(("site.author".to_owned(), who.to_owned()));
    }
    // Sorted, so that a form with two bad fields always names the same one first
    // rather than a different one on each attempt.
    values.sort();

    for (path, text) in &values {
        let problem = settings::check_setting(path, &Json::String(text.clone()));
        if !problem.is_empty() {
            return Err((path.clone(), problem));
        }
    }
    Ok(values)
}

/// The answer a second browser tab gets, and the answer this server gives when
/// it was never waiting at all.
fn already() -> Response {
    api::fail(
        StatusCode::CONFLICT,
        "already_set_up",
        "this server is already set up; sign in instead",
    )
}

fn answer(state: &wire::SetupState) -> Response {
    match api::succeed(state) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

impl wire::SetupState {
    /// Everything but `required`, absent.
    fn nothing() -> Self {
        Self {
            required: false,
            site: None,
            user: String::new(),
            min_password_length: 0,
            new_site: false,
        }
    }
}

/// What the form sends back.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Form {
    user: String,
    password: String,
    site: wire::SiteSettings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_is_refused_before_the_site_is_written_when_a_field_is_wrong() {
        let site = wire::SiteSettings {
            title: String::new(),
            base_url: "https://example.com".to_owned(),
            language: "en".to_owned(),
            ..wire::SiteSettings::default()
        };
        match described_values(&site) {
            Ok(_) => panic!("an empty title is not a site"),
            Err((path, problem)) => {
                assert_eq!(path, "site.title", "{problem}");
                assert!(!problem.is_empty(), "a refusal says what is wrong");
            }
        }
    }

    #[test]
    fn an_unanswered_optional_question_is_absent_rather_than_empty() {
        let site = wire::SiteSettings {
            title: "Kite".to_owned(),
            base_url: "https://example.com".to_owned(),
            language: "en".to_owned(),
            ..wire::SiteSettings::default()
        };
        let values = described_values(&site).expect("a described site is writable");
        let paths: Vec<&str> = values.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            paths,
            ["site.baseURL", "site.language", "site.title"],
            "a description nobody wrote must not be written empty"
        );
    }

    #[test]
    fn a_flow_that_has_finished_never_waits_again() {
        let setup = Setup::new();
        assert!(setup.pending());
        setup.finish();
        assert!(!setup.pending());
    }
}
