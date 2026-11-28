//! The two requests that make a publish: what it would do, and doing it.
//!
//! Both are answered by looking first and acting second, in the same request.
//! A plan is not held between them: it describes a moment, and a repository can
//! change between the moment it was described and the moment it is acted on.

use std::fmt;
use std::sync::Arc;

use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use super::apply::{Applied, apply};
use super::plan::plan as look;
use super::remote::Outcome;
use super::{Payload, Plan, Problem, Request};
use crate::api;
use crate::contents::{self, State};
use crate::draft::without_position;
use crate::project::Project;

/// What a caller can send to ask for a publish.
#[derive(Debug, Default)]
struct Asked {
    /// Items, by identity.
    ids: Vec<String>,
    /// Files, for anything that is not an item, such as the configuration.
    paths: Vec<String>,
    message: String,
    /// Sends the commit onward. Leaving the machine is a decision of its own,
    /// so it is asked for rather than assumed.
    push: bool,
    /// Proceeds despite warnings that have already been shown.
    force: bool,
    /// Commits without running the repository's hooks, for an author who has
    /// read why one refused and decided to publish anyway.
    skip_hooks: bool,
}

/// What a caller can send to ask for what is already committed to be sent.
#[derive(Debug, Default)]
struct Pushed {
    /// Replays the one unpushed commit on top of a remote that has moved on,
    /// when the remote changed nothing that commit changed. It is asked for,
    /// never assumed, because it rewrites that commit.
    rebase: bool,
}

/// Sends what is already committed.
///
/// A publish whose push failed has nothing left to commit, so publishing the
/// same items again cannot finish it. This can, and it is also where an author
/// who has read what a remote that moved on has asks for their commit to be
/// replayed on top of it.
pub async fn push(state: &Arc<State>, body: Body) -> Response {
    let project = state.project().await;
    if !matches!(project.config.publish.publisher.as_str(), "" | "git") {
        return api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "read_only",
            "this project has no publisher configured",
        );
    }
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }
    let pushed = match decode::<Pushed>(body).await {
        Ok(pushed) => pushed,
        Err((status, message)) => return api::fail(status, "invalid_request", &message),
    };

    // A replay brings in whatever the remote had, and the site should show it
    // then rather than whenever the watcher next notices. Nothing has to be
    // done here to make that true: everything a page is drawn from is read from
    // disk when it is asked for, so a replayed tree is already what this server
    // answers with.
    match super::remote::push(&project.root, pushed.rebase) {
        Outcome::Done(done) => answer(&done),
        Outcome::Stopped(stopper, done) => refused(
            "publish_failed",
            stopper.detail(),
            None,
            done.as_ref(),
            stopper.problem(),
        ),
    }
}

/// Reports what a publish would do, changing nothing.
pub async fn preflight(state: &Arc<State>, body: Body) -> Response {
    let (project, req) = match asked(state, body).await {
        Ok(pair) => pair,
        Err(refusal) => return *refusal,
    };
    let plan = look(&project.root, &project.config.publish.message, &req);
    match api::succeed(&plan) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// Preflights and then carries out the plan.
pub async fn post(state: &Arc<State>, body: Body) -> Response {
    let (project, req) = match asked(state, body).await {
        Ok(pair) => pair,
        Err(refusal) => return *refusal,
    };

    let plan = look(&project.root, &project.config.publish.message, &req);
    if let Some(first) = plan.problems.first() {
        return refused("publish_refused", &first.detail, Some(&plan), None, None);
    }
    // Warnings are shown once and then acknowledged, so that "you have staged
    // your own version of this file" is read rather than clicked past.
    if let Some(first) = plan.warnings.first()
        && !req.force
    {
        return refused(
            "publish_needs_confirmation",
            &first.detail,
            Some(&plan),
            None,
            None,
        );
    }

    match apply(&project.root, &plan) {
        Applied::Done(done) => answer(&done),
        Applied::Stopped(problem, done) => refused(
            "publish_failed",
            &problem.detail,
            Some(&plan),
            done.as_ref(),
            Some(&problem),
        ),
    }
}

/// A body read into a request, or the answer that says why it could not be.
///
/// The four questions are asked in the order the Go side asks them, and in that
/// order the answers differ: a project with no publisher says so before it
/// mentions that it is read only, and a request naming nothing is refused after
/// the body has been read rather than before.
async fn asked(state: &Arc<State>, body: Body) -> Result<(Arc<Project>, Request), Box<Response>> {
    let project = state.project().await;
    if !matches!(project.config.publish.publisher.as_str(), "" | "git") {
        return Err(Box::new(api::fail(
            StatusCode::NOT_IMPLEMENTED,
            "read_only",
            "this project has no publisher configured",
        )));
    }
    if !state.writable {
        return Err(Box::new(api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        )));
    }
    let body = match decode::<Asked>(body).await {
        Ok(asked) => asked,
        Err((status, message)) => {
            return Err(Box::new(api::fail(status, "invalid_request", &message)));
        }
    };

    let mut req = Request {
        paths: body.paths.clone(),
        message: body.message,
        push: body.push,
        force: body.force,
        skip_hooks: body.skip_hooks,
    };
    // An item is named by id; where its bytes live is the store's business, not
    // the caller's.
    let mut titles: Vec<String> = Vec::new();
    for id in &body.ids {
        let row = match contents::row_of(state, id).await {
            Ok(row) => row,
            Err(refusal) => return Err(refusal),
        };
        req.paths.push(row.locator);
        titles.push(row.title);
    }
    // A subject naming the post reads better in a log than one naming a
    // directory, and only the caller knows the title.
    if req.message.is_empty() && titles.len() == 1 && body.paths.is_empty() {
        req.message = format!("publish: {}", titles[0]);
    }
    if req.paths.is_empty() {
        return Err(Box::new(api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "ids",
            "name what to publish, with ids or paths",
        )));
    }
    Ok((project, req))
}

/// A publish that did not fully happen.
///
/// It carries the plan, so a client can show every reason at once, and what did
/// happen, because a push can fail after its commit succeeded.
#[derive(Serialize)]
struct Refused<'a> {
    error: Answer,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<&'a Plan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    done: Option<&'a Payload>,
    /// The publisher's own account of what stopped it, with a code a client can
    /// explain and what to do about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<&'a Problem>,
}

#[derive(Serialize)]
struct Answer {
    code: &'static str,
    message: String,
}

/// The link between this project and GitHub: where its token comes from -- never
/// the token -- and the repository its remote points to.
///
/// A connect also records what it did, in order, and where Pages serves the
/// site. Those are only ever written by a connect, and left out of every other
/// answer: an omitted field and an empty one are the same answer to a client,
/// and only one of them is what the Go side sends.
#[derive(Debug, Default, Serialize)]
pub struct GitHubState {
    /// `saved`, `environment`, or empty when there is no token at all.
    pub token: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub login: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub repo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote: String,
    /// GitHub's form for a fine-grained token, prefilled with what connecting
    /// needs. Always present, repository or not.
    pub new_token_url: String,

    /// What a connect did, in order: `init`, `remote`, `workflow`, `commit`,
    /// `pages` and `push`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
    /// Where Pages serves the site, once a connect has turned it on.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pages_url: String,
    /// What a connect could not do but did not stop for, such as Pages GitHub
    /// would not turn on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Problem>,
}

/// A refusal that comes from a publisher's own account of what stopped it: the
/// same conflict a publish answers with, with the problem but neither a plan nor
/// anything done.
///
/// A connect has no plan -- it is one action, not a set of paths -- and what it
/// did is not reported when it stopped, because it stopped before writing.
pub(super) fn refused_by(problem: &Problem) -> Response {
    refused("publish_failed", &problem.detail, None, None, Some(problem))
}

/// A refusal, which is a conflict with the state of the repository rather than a
/// fault in the request.
fn refused<'a>(
    code: &'static str,
    message: &str,
    plan: Option<&'a Plan>,
    done: Option<&'a Payload>,
    problem: Option<&'a Problem>,
) -> Response {
    answer_with(
        StatusCode::CONFLICT,
        &Refused {
            error: Answer {
                code,
                message: message.to_owned(),
            },
            plan,
            done,
            problem,
        },
    )
}

fn answer(payload: &Payload) -> Response {
    answer_with(StatusCode::OK, payload)
}

fn answer_with<T: Serialize>(status: StatusCode, value: &T) -> Response {
    match api::succeed_with(status, value) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// Reads a body, or says why it cannot be read.
async fn decode<T: serde::de::DeserializeOwned>(body: Body) -> Result<T, (StatusCode, String)> {
    let bytes = axum::body::to_bytes(body, MAX_BODY).await.map_err(|_| {
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            "the body is too large".to_owned(),
        )
    })?;
    // An empty body reaches Go's decoder as an end of file before anything else
    // can be said about it, and so does one of nothing but spaces.
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err((StatusCode::BAD_REQUEST, "malformed body: EOF".to_owned()));
    }
    match serde_json::from_slice::<T>(&bytes) {
        Ok(asked) => Ok(asked),
        // A second document after the first is refused in the same words,
        // whatever it is: the first has already been read.
        Err(err) if err.to_string().starts_with("trailing characters") => Err((
            StatusCode::BAD_REQUEST,
            "the body carries more than one document".to_owned(),
        )),
        Err(err) => Err((
            StatusCode::BAD_REQUEST,
            format!("malformed body: {}", without_position(&err)),
        )),
    }
}

/// The same size a save may be.
const MAX_BODY: usize = 8 << 20;

impl<'de> Deserialize<'de> for Pushed {
    fn deserialize<D>(deserializer: D) -> Result<Pushed, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Any rather than struct: `null` is a request with nothing in it on the
        // Go side, and a struct-only reader would refuse it before this sees it.
        deserializer.deserialize_any(One)
    }
}

/// The reader of a push request's JSON, key by key.
struct One;

impl<'de> Visitor<'de> for One {
    type Value = Pushed;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a push request")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Pushed, E> {
        Ok(Pushed::default())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Pushed, A::Error> {
        let mut out = Pushed::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "rebase" => out.rebase = map.next_value::<Option<bool>>()?.unwrap_or_default(),
                // An unknown field is refused for the same reason an unknown
                // query parameter is: silently dropping it lets a client believe
                // a value it sent is being honored.
                other => {
                    return Err(de::Error::custom(format!("json: unknown field {other:?}")));
                }
            }
        }
        Ok(out)
    }
}

impl<'de> Deserialize<'de> for Asked {
    fn deserialize<D>(deserializer: D) -> Result<Asked, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Any rather than struct: `null` is a request with nothing in it on the
        // Go side, and a struct-only reader would refuse it before this sees it.
        deserializer.deserialize_any(Shape)
    }
}

/// The one reader of a publish request's JSON, key by key.
struct Shape;

impl<'de> Visitor<'de> for Shape {
    type Value = Asked;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a publish request")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Asked, E> {
        Ok(Asked::default())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Asked, A::Error> {
        let mut out = Asked::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "ids" => out.ids = map.next_value::<Option<Vec<String>>>()?.unwrap_or_default(),
                "paths" => out.paths = map.next_value::<Option<Vec<String>>>()?.unwrap_or_default(),
                "message" => out.message = map.next_value::<Option<String>>()?.unwrap_or_default(),
                "push" => out.push = map.next_value::<Option<bool>>()?.unwrap_or_default(),
                "force" => out.force = map.next_value::<Option<bool>>()?.unwrap_or_default(),
                "skip_hooks" => {
                    out.skip_hooks = map.next_value::<Option<bool>>()?.unwrap_or_default();
                }
                // An unknown field is refused for the same reason an unknown
                // query parameter is: silently dropping it lets a client believe
                // a value it sent is being honored.
                other => {
                    return Err(de::Error::custom(format!("json: unknown field {other:?}")));
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn asked_of(text: &str) -> Result<Asked, (u16, String)> {
        match decode(Body::from(text.to_owned())).await {
            Ok(asked) => Ok(asked),
            Err((status, message)) => Err((status.as_u16(), message)),
        }
    }

    #[tokio::test]
    async fn a_publish_body_is_read_key_by_key() {
        let asked = asked_of(r#"{"ids":["a"],"push":true,"skip_hooks":true}"#)
            .await
            .unwrap();
        assert_eq!(asked.ids, vec!["a"]);
        assert!(asked.push);
        assert!(asked.skip_hooks);
        assert!(!asked.force);
    }

    #[tokio::test]
    async fn a_field_the_api_does_not_have_is_refused_rather_than_dropped() {
        assert_eq!(
            asked_of(r#"{"nope":1}"#).await.unwrap_err(),
            (
                400,
                r#"malformed body: json: unknown field "nope""#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn a_body_of_nothing_is_an_end_of_file() {
        assert_eq!(
            asked_of("  ").await.unwrap_err(),
            (400, "malformed body: EOF".to_owned())
        );
    }

    #[tokio::test]
    async fn null_is_a_request_with_nothing_in_it() {
        let asked = asked_of("null").await.unwrap();
        assert!(asked.ids.is_empty());
        assert!(!asked.push);
    }
}
