//! How far the content has got, as far as this computer can tell.

use std::path::Path;

use axum::response::Response;

use super::{DONE, DeliveryState, Git, NOT_APPLICABLE, PENDING, Problem, WATCHED};
use crate::api;
use crate::contents::{self, State};
use crate::wire;

/// Reports how far the content has got.
pub async fn delivery(state: &State) -> Response {
    let project = state.project().await;

    // The configured publisher decides the shape of the answer: a project that
    // publishes nothing says so with four steps and no repository, rather than
    // leaving a button that half works.
    let out = match project.config.publish.publisher.as_str() {
        "" | "git" => repository(&project.root),
        _ => unpublished(),
    };

    match api::succeed(&out) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// A project that publishes by something other than a repository: nothing of
/// the delivery has happened, and none of it can.
fn unpublished() -> DeliveryState {
    DeliveryState {
        local: DONE,
        committed: NOT_APPLICABLE,
        pushed: NOT_APPLICABLE,
        deployed: NOT_APPLICABLE,
        ..DeliveryState::default()
    }
}

/// How far a repository has got, as far as this computer can tell.
///
/// The command line asks this too, for `kite publish --all`: the paths a
/// publish would carry are the same paths the panel lists, and two answers to
/// that question would be two ideas of what a publish is.
pub fn repository(root: &Path) -> DeliveryState {
    let git = Git::new(root);
    let mut out = DeliveryState {
        local: DONE,
        committed: PENDING,
        pushed: PENDING,
        deployed: PENDING,
        checked_at: wire::instant_now(),
        ..DeliveryState::default()
    };

    // A project that is not a repository publishes nothing through one. It is
    // an ordinary way to work: an author may commit and push themselves. A git
    // that is not installed at all answers the same way, because there is
    // nothing a publish could do about it either.
    if !git.ok(&["rev-parse", "--git-dir"]) {
        out.committed = NOT_APPLICABLE;
        out.pushed = NOT_APPLICABLE;
        out.deployed = NOT_APPLICABLE;
        return out;
    }

    out.branch = branch(&git);
    out.remote = remote(&git);

    // What a publish would carry. Asking git this is also the first thing that
    // can fail in a way worth reporting: a wedged index, a permission, a
    // repository in the middle of something.
    match dirty_content(&git) {
        Ok(dirty) => out.dirty = dirty,
        Err(problem) => {
            out.last_error = Some(problem);
            return out;
        }
    }
    if out.dirty.is_empty() {
        out.committed = DONE;
    }

    // Without a branch or a remote there is nothing to compare, and a push is
    // not a step that could happen rather than one that has happened.
    let Some((ahead, behind)) = divergence(&git, &out.branch, &out.remote) else {
        out.pushed = NOT_APPLICABLE;
        out.deployed = NOT_APPLICABLE;
        return out;
    };
    out.ahead = ahead;
    out.behind = behind;
    if ahead == 0 && out.dirty.is_empty() {
        out.pushed = DONE;
    }

    // Whether a deployment finished is something the host knows and this
    // repository does not. Asking it is a slice of its own -- a cached,
    // rate-limited conversation with GitHub and with the site's own build stamp
    // -- and until it is here the honest answer is that this side does not
    // report it, which is what `not_applicable` says on the panel.
    out.deployed = NOT_APPLICABLE;
    out
}

/// The paths a publish would carry, as git spells them.
///
/// The output is read raw rather than trimmed: a porcelain line begins with two
/// status characters, and for a file that is changed but not staged the first of
/// them is a space. Trimming shifts every field left and quietly renames the
/// first path in the list.
fn dirty_content(git: &Git) -> Result<Vec<String>, Problem> {
    let mut args: Vec<&str> = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--",
    ];
    args.extend_from_slice(WATCHED);
    let out = git.looking_raw(&args)?;

    Ok(porcelain(&out))
}

/// The paths in a porcelain status, in the order git listed them.
///
/// Two status characters, a space, and then the path; a rename carries its old
/// name in a record of its own, which `-z` keeps separate.
pub fn porcelain(out: &str) -> Vec<String> {
    out.split('\0')
        .filter(|entry| entry.len() >= 4)
        .map(|entry| String::from_utf8_lossy(&entry.as_bytes()[3..]).into_owned())
        .collect()
}

/// How far the branch and its upstream have drifted apart, using only what is
/// already fetched.
///
/// Nothing here reaches the network: a state that waited on a fetch would be a
/// state nobody waits for. A branch with no upstream tracked yet is not an
/// error, it is the absence of an answer.
pub fn divergence(git: &Git, branch: &str, remote: &str) -> Option<(i64, i64)> {
    if branch.is_empty() || remote.is_empty() {
        return None;
    }
    let range = format!("{branch}...{remote}/{branch}");
    let out = git
        .looking(&["rev-list", "--left-right", "--count", &range])
        .ok()?;
    let mut fields = out.split_whitespace();
    let ahead = fields.next()?.parse().ok()?;
    let behind = fields.next()?.parse().ok()?;
    Some((ahead, behind))
}

/// The branch this checkout is on, or nothing when HEAD is detached.
pub fn branch(git: &Git) -> String {
    git.looking(&["symbolic-ref", "--short", "-q", "HEAD"])
        .unwrap_or_default()
}

/// The remote to publish to: the branch's own upstream when it has one, and
/// otherwise the only remote there is.
///
/// Several remotes and no upstream is a decision only the author can make, so
/// the answer is nothing rather than a guess.
pub fn remote(git: &Git) -> String {
    if let Ok(out) = git.looking(&["rev-parse", "--abbrev-ref", "@{upstream}"])
        && !out.is_empty()
        && let Some((name, _)) = out.split_once('/')
    {
        return name.to_owned();
    }
    let Ok(out) = git.looking(&["remote"]) else {
        return String::new();
    };
    let names: Vec<&str> = out.split_whitespace().collect();
    if names.contains(&"origin") {
        return "origin".to_owned();
    }
    match names.as_slice() {
        [only] => (*only).to_owned(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_that_publishes_nothing_says_so_in_four_steps() {
        let out = unpublished();
        assert_eq!(out.local, DONE);
        assert_eq!(out.committed, NOT_APPLICABLE);
        assert_eq!(out.pushed, NOT_APPLICABLE);
        assert_eq!(out.deployed, NOT_APPLICABLE);
        // No repository was looked at, so there is no moment to report.
        assert_eq!(out.checked_at, None);
    }

    #[test]
    fn a_porcelain_line_keeps_its_leading_status_characters() {
        // " M content/x" is changed but not staged: the first character is a
        // space, and it is part of the answer.
        assert_eq!(
            porcelain(" M content/posts/x/index.md\0?? content/new/\0"),
            vec!["content/posts/x/index.md", "content/new/"]
        );
    }
}
