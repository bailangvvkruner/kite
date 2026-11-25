//! Where the content has got to.
//!
//! One read: the state of the repository this project publishes through, which
//! is the answer the studio's Ship button is built from. Whether there is
//! anything to commit, whether what was committed is on the remote, and how far
//! the branch has drifted from it -- a studio asks all three whenever an item
//! is open, because "publish" means something different in each case.
//!
//! Every question here is answered by the git binary, in the author's own
//! repository. Nothing about a repository is reimplemented: it is configured
//! with their credential helper, their signing key, their hooks and their
//! filters, and a library that reads the object database itself would be
//! reading a repository that is not quite theirs.

use std::path::{Path, PathBuf};
use std::process::Command;

use axum::response::Response;
use serde::Serialize;

use crate::api;
use crate::contents::{self, State};
use crate::wire;

/// How far one stage of delivery has got, in the words the Go side uses.
///
/// These travel as text rather than as a number because a client switches on
/// them, and because `not_applicable` is not "zero": a store that publishes by
/// writing a database has no commit to make, which is a different answer from a
/// commit that has not been made yet.
const PENDING: &str = "pending";
const DONE: &str = "done";
const NOT_APPLICABLE: &str = "not_applicable";

/// What a publish would ever carry.
///
/// Only these paths: the rest of the working tree is the author's business, and
/// reporting it would make the panel look like a publish intends to commit
/// things it never will. Themes and plugins are here because the admin installs
/// them, and a site using one nobody committed would build on no machine but
/// this one.
const WATCHED: &[&str] = &[
    "content",
    "static",
    "themes",
    "plugins",
    "kite.yaml",
    "kite.lock",
];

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

/// Something a publish found, whether or not it stops the publish.
#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    /// Stable and machine readable; the detail and the fix are for a person.
    pub code: String,
    pub detail: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fix: String,
}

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
fn repository(root: &Path) -> DeliveryState {
    let git = Git {
        root: root.to_path_buf(),
    };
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
    let out = git.read_raw(&args)?;

    Ok(out
        .split('\0')
        // Two status characters, a space, and then the path.
        .filter(|entry| entry.len() >= 4)
        .map(|entry| String::from_utf8_lossy(&entry.as_bytes()[3..]).into_owned())
        .collect())
}

/// How far the branch and its upstream have drifted apart, using only what is
/// already fetched.
///
/// Nothing here reaches the network: a state that waited on a fetch would be a
/// state nobody waits for. A branch with no upstream tracked yet is not an
/// error, it is the absence of an answer.
fn divergence(git: &Git, branch: &str, remote: &str) -> Option<(i64, i64)> {
    if branch.is_empty() || remote.is_empty() {
        return None;
    }
    let range = format!("{branch}...{remote}/{branch}");
    let out = git
        .read(&["rev-list", "--left-right", "--count", &range])
        .ok()?;
    let mut fields = out.split_whitespace();
    let ahead = fields.next()?.parse().ok()?;
    let behind = fields.next()?.parse().ok()?;
    Some((ahead, behind))
}

/// The branch this checkout is on, or nothing when HEAD is detached.
fn branch(git: &Git) -> String {
    git.read(&["symbolic-ref", "--short", "-q", "HEAD"])
        .unwrap_or_default()
}

/// The remote to publish to: the branch's own upstream when it has one, and
/// otherwise the only remote there is.
///
/// Several remotes and no upstream is a decision only the author can make, so
/// the answer is nothing rather than a guess.
fn remote(git: &Git) -> String {
    if let Ok(out) = git.read(&["rev-parse", "--abbrev-ref", "@{upstream}"])
        && !out.is_empty()
        && let Some((name, _)) = out.split_once('/')
    {
        return name.to_owned();
    }
    let Ok(out) = git.read(&["remote"]) else {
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

/// The git binary, run in one repository.
struct Git {
    root: PathBuf,
}

impl Git {
    /// A command that inspects the repository: one that only looks, and so
    /// never takes the index lock. A status check that could collide with the
    /// author's own git command in a terminal beside it is a status check that
    /// makes someone's `git commit` fail.
    fn looking(&self, args: &[&str]) -> Command {
        let mut command = self.command(args);
        command.env("GIT_OPTIONAL_LOCKS", "0");
        command
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.root).args(args);
        // Git is never asked anything on its standard input: what it wants to
        // know comes from the repository, and an author's password prompt has
        // nobody in a server to answer it. A command that inherits this
        // process's input waits on whatever is on the other end of it.
        command.stdin(std::process::Stdio::null());
        // Whether a warning goes to the person reading it in the panel or only
        // into a log, English is the language the messages are matched in.
        command.env("LANGUAGE", "en");
        // A server asked for a password has nobody to ask. Every way of asking
        // is closed off, so that a hang becomes an error.
        command.env("GIT_TERMINAL_PROMPT", "0");
        command.env("SSH_ASKPASS_REQUIRE", "never");
        command.env("GIT_ASKPASS", self.root.join(".kite").join("no-askpass"));
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        command
    }

    fn read(&self, args: &[&str]) -> Result<String, Problem> {
        Ok(self.read_raw(args)?.trim().to_owned())
    }

    fn read_raw(&self, args: &[&str]) -> Result<String, Problem> {
        let out = self
            .looking(args)
            .output()
            .map_err(|err| self.wrap(&err.to_string(), args, ""))?;
        if !out.status.success() {
            return Err(self.wrap(
                &out.status.to_string(),
                args,
                &String::from_utf8_lossy(&out.stderr),
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Whether a command succeeded, for the many questions whose whole answer
    /// is the exit status.
    fn ok(&self, args: &[&str]) -> bool {
        self.listening(args)
            .status()
            .is_ok_and(|status| status.success())
    }

    fn listening(&self, args: &[&str]) -> Command {
        let mut command = self.command(args);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        command
    }

    /// Turns a failed command into the answer a caller can act on.
    ///
    /// Git's own message is almost always more useful than anything this could
    /// say instead, so it is carried through; what is added is what the author
    /// can do about it.
    fn wrap(&self, failure: &str, args: &[&str], stderr: &str) -> Problem {
        let detail = match stderr.trim() {
            "" => failure.to_owned(),
            said => said.to_owned(),
        };
        if detail.contains("refusing to allow") && detail.contains("workflow") {
            return Problem {
                code: "no_credentials".to_owned(),
                detail,
                fix: "give the token Workflows: read and write, which a push that changes \
                      .github/workflows needs"
                    .to_owned(),
            };
        }
        if credential_failure(&detail) {
            return Problem {
                code: "no_credentials".to_owned(),
                detail,
                fix: "git could not authenticate without asking. Run the same push once in a \
                      terminal so your credential helper stores it, or connect a repository on \
                      GitHub with a token on the Deploy page."
                    .to_owned(),
            };
        }
        Problem {
            code: "git_failed".to_owned(),
            detail: format!("git {}: {detail}", args.join(" ")),
            fix: String::new(),
        }
    }
}

/// The ways git reports that it needed to ask and could not.
///
/// Matched on text because git offers no exit code for it; that is also why the
/// messages are asked for in English.
fn credential_failure(detail: &str) -> bool {
    const MARKERS: &[&str] = &[
        "terminal prompts disabled",
        "could not read Username",
        "could not read Password",
        "Authentication failed",
        "Permission denied (publickey)",
        "Host key verification failed",
        "no askpass",
    ];
    MARKERS.iter().any(|marker| detail.contains(marker))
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
    fn a_failure_to_authenticate_has_one_name() {
        for said in [
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            "Permission denied (publickey).",
            "fatal: Authentication failed for 'https://github.com/a/b.git/'",
        ] {
            assert!(credential_failure(said), "{said}");
        }
        assert!(!credential_failure("fatal: not a git repository"));
    }
}
