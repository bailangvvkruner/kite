//! Moving content from the working tree to where it is served.
//!
//! Publishing is two steps on purpose. A plan only looks, and reports
//! everything it found wrong at once; applying acts on a plan that has already
//! been examined. Git publishing has many foreseeable failures -- a detached
//! head, a merge in progress, missing credentials, a remote that moved -- and
//! discovering one of them halfway through leaves a repository in a state
//! nobody asked for.
//!
//! Every question here is answered by the git binary, in the author's own
//! repository. See [`git`] for why nothing is reimplemented.

mod apply;
// `kite github connect` speaks to the same module the studio's panel does.
pub mod connect;
mod ghapi;
mod git;
pub mod github;
mod plan;
mod remote;
mod state;
pub mod wire;

pub use apply::{Applied, apply};
pub use git::Git;
pub use github::{forget, linked};
pub use plan::plan as look;
pub use remote::{Outcome, push as push_committed};
pub use state::{delivery, repository};
pub use wire::{post, preflight, push};

/// `PUT /api/v1/github`: link this project to a repository on GitHub.
pub async fn connect(
    state: &crate::contents::State,
    body: axum::body::Body,
) -> axum::response::Response {
    connect::put(state, body).await
}

use serde::Serialize;

/// How far one stage of delivery has got, in the words the Go side uses.
///
/// These travel as text rather than as a number because a client switches on
/// them, and because `not_applicable` is not "zero": a store that publishes by
/// writing a database has no commit to make, which is a different answer from a
/// commit that has not been made yet.
pub const PENDING: &str = "pending";
pub const DONE: &str = "done";
pub const NOT_APPLICABLE: &str = "not_applicable";

/// What a publish would ever carry.
///
/// Only these paths: the rest of the working tree is the author's business, and
/// reporting it would make the panel look like a publish intends to commit
/// things it never will. Themes and plugins are here because the admin installs
/// them, and a site using one nobody committed would build on no machine but
/// this one; `kite.lock` says where they came from, and a clone without it could
/// not tell.
pub const WATCHED: &[&str] = &[
    "content",
    "static",
    "themes",
    "plugins",
    "kite.yaml",
    "kite.lock",
];

/// Something a publish found, whether or not it stops the publish.
#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    /// Stable and machine readable; the detail and the fix are for a person.
    pub code: String,
    pub detail: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fix: String,
}

impl Problem {
    pub fn new(code: &str, detail: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            detail: detail.into(),
            fix: String::new(),
        }
    }

    pub fn fixing(code: &str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            detail: detail.into(),
            fix: fix.into(),
        }
    }
}

/// How far the content has traveled: the answer to `GET /publish`.
///
/// Deliberately not part of an item's status. Status is the author's intent --
/// "this should be public" -- and says nothing about whether a commit was made
/// or a push landed. Folding the two together is what makes "published" mean
/// two different things on the same screen.
#[derive(Debug, Default, Serialize)]
pub struct DeliveryState {
    pub local: &'static str,
    pub committed: &'static str,
    pub pushed: &'static str,
    pub deployed: &'static str,

    /// Where this project publishes to, when it does.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub branch: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote: String,

    /// Commits not yet pushed, and commits on the remote this branch has not
    /// seen. Both are always written, so a client never has to guess.
    pub ahead: i64,
    pub behind: i64,

    /// The paths a publish would carry, when there are any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dirty: Vec<String>,

    /// Where the host says the deployment is live, once it has said so.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub deployed_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub deploy_host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deploy_paused_until: Option<String>,

    /// What went wrong the last time this was asked, if anything did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<Problem>,

    /// When the answer was worked out. Absent for a project that has no
    /// repository to look at, because there is no moment worth reporting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
}

/// What a publish would do, produced by looking and changing nothing.
#[derive(Debug, Default, Serialize)]
pub struct Plan {
    pub publisher: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub branch: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote: String,
    pub message: String,

    /// Exactly what will be committed, project relative and slash separated.
    /// Nothing outside this list is touched, which is what lets a publish run
    /// while the author has other work in progress.
    ///
    /// Nothing rather than an empty list when the paths could not even be
    /// looked at: the Go side writes `null` there, and a client that treats the
    /// two alike still has to be told which one it is.
    pub paths: Option<Vec<String>>,

    /// Problems stop the publish; warnings do not, but a person should see them
    /// first. Both are collected rather than returned one at a time, so a
    /// repository that needs three things fixed says so once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Problem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Problem>,

    /// Whether the plan will reach the remote, which it will not when there is
    /// no remote configured.
    pub push: bool,

    /// Whether the commit will be made without running the repository's commit
    /// hooks, as the request asked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip_hooks: bool,
}

impl Plan {
    /// The paths the plan carries, which nothing and no paths both answer.
    pub fn carried(&self) -> &[String] {
        self.paths.as_deref().unwrap_or_default()
    }
}

/// What a publish did.
#[derive(Debug, Default, Serialize)]
pub struct Payload {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub commit: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub committed: Vec<String>,
    pub pushed: bool,
    /// When the commit was made, in the shape a `time.Time` marshals to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,

    /// Says the commit was replayed on top of the remote before it was pushed,
    /// so `commit` is not the hash it was first made with.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rebased: bool,

    /// What the remote had that this branch did not, when that is why a push
    /// was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteChange>,
}

/// What a remote has that this branch does not.
#[derive(Debug, Default, Serialize)]
pub struct RemoteChange {
    pub upstream: String,
    pub behind: i64,
    pub commits: Vec<Commit>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub overlap: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub diff: String,

    /// Whether the commit can be replayed on top of the remote; when it cannot,
    /// `blocked` says why.
    pub rebase: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Problem>,
}

/// One commit, as a person would recognize it.
#[derive(Debug, Serialize)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub at: String,
}

/// What a caller wants published.
#[derive(Debug, Default)]
pub struct Request {
    /// Project relative and slash separated. A caller resolves an item to its
    /// files; the publisher never decides for itself what "this post" means on
    /// disk.
    pub paths: Vec<String>,

    /// The commit message. Empty means the publisher composes one.
    pub message: String,

    /// Sends the commit to the remote. A publish that only commits is still a
    /// publish: whether it should leave the machine is the caller's decision,
    /// and must be an explicit one.
    pub push: bool,

    /// Allows applying a plan that carries warnings.
    pub force: bool,

    /// Commits without running the repository's commit hooks, for an author who
    /// has read why a hook refused and decided to publish anyway. Never
    /// assumed: a hook is the repository owner's rule.
    pub skip_hooks: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watched_paths_are_the_ones_a_publish_carries() {
        // A publish puts content where it is served from and nothing else. A
        // working tree with an uncommitted README is a working tree, not a
        // publish waiting to happen.
        assert_eq!(WATCHED[0], "content");
        assert!(WATCHED.contains(&"kite.yaml"));
        assert!(!WATCHED.contains(&"src"));
    }

    #[test]
    fn a_plan_that_carries_nothing_writes_paths_as_nothing() {
        let plan = Plan {
            paths: None,
            ..Plan::default()
        };
        let out = serde_json::to_string(&plan).unwrap();
        assert!(out.contains(r#""paths":null"#), "{out}");
        assert!(plan.carried().is_empty());
    }
}
