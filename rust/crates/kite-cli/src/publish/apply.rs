//! Acting on a plan: the commit, and the push that may follow it.
//!
//! The plan is re-examined by the caller before anything here runs, but it is
//! this module that has to leave the repository exactly as it found it when a
//! step fails halfway: a refused commit puts back the intent-to-add entries it
//! made, and a refused push leaves the commit where it is, on the branch, so
//! nothing an author made is lost.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use super::git::{Git, PUSH_TIMEOUT, Said, TIMEOUT};
use super::{Payload, Plan, Problem};
use crate::wire;

/// The advisory lock that keeps two publishes from interleaving.
const LOCK_PATH: &str = ".kite/publish.lock";

/// How long the wait for git's own index lock is, which the author's terminal
/// holds while their command runs.
const INDEX_LOCK_RETRIES: u32 = 5;
const INDEX_LOCK_BACKOFF: Duration = Duration::from_millis(50);

/// What a publish did, or how far it got before it stopped.
pub enum Applied {
    Done(Payload),
    /// A problem, and whatever did happen before it: a push can fail after the
    /// commit succeeded, and an author should not be invited to repeat a commit
    /// they already have.
    Stopped(Problem, Option<Payload>),
}

/// Carries out a plan.
pub fn apply(root: &Path, plan: &Plan) -> Applied {
    if let Some(first) = plan.problems.first() {
        return Applied::Stopped(first.clone(), None);
    }
    if plan.carried().is_empty() {
        return Applied::Stopped(
            Problem::new("nothing_to_publish", "there is nothing to publish"),
            None,
        );
    }

    // One publish at a time, so two of them cannot interleave a commit.
    let _lock = match Lock::acquire(root) {
        Ok(lock) => lock,
        Err(problem) => return Applied::Stopped(problem, None),
    };

    let git = Git::new(root);
    let recorded = if plan.skip_hooks {
        commit_without_hooks(&git, plan)
    } else {
        commit(&git, plan)
    };
    if let Err(problem) = recorded {
        return Applied::Stopped(problem, None);
    }

    let mut result = Payload {
        commit: head(&git),
        committed: plan.carried().to_vec(),
        pushed: false,
        at: wire::instant_now(),
        ..Payload::default()
    };
    if !plan.push {
        return Applied::Done(result);
    }
    match push(&git, &plan.remote, &plan.branch, &result.commit) {
        Ok(()) => {
            result.pushed = true;
            Applied::Done(result)
        }
        // The commit stands: it is on the branch and nothing is lost. A push
        // refused because the remote moved on is explained further, because
        // what it has is the thing the author needs to decide about: it is
        // fetched here rather than left to whoever prints the answer, so that
        // one publish and one `--push` describe the same remote the same way.
        Err(problem) => {
            if problem.code == "remote_moved"
                && let Ok((change, _)) =
                    super::remote::remote_change(&git, &plan.remote, &plan.branch)
            {
                result.remote = Some(change);
            }
            Applied::Stopped(problem, Some(result))
        }
    }
}

/// Records exactly the planned paths.
///
/// `git commit --only -- <paths>` is the whole trick, and it is git's own
/// feature rather than something built here. It commits the named paths and
/// nothing else: what the author has staged elsewhere stays staged, every other
/// dirty file stays dirty, their clean filters and LFS run, and their hooks
/// fire. Building a tree by hand would bypass all of that.
fn commit(git: &Git, plan: &Plan) -> Result<(), Problem> {
    // A file git has never seen cannot be named to `--only`, so new paths are
    // first registered with `git add -N`. That records the intent to add and
    // nothing else: it does not touch an entry the author already staged, which
    // a plain `git add` would overwrite.
    let known = tracked(git, plan.carried())?;
    let introduced: Vec<&str> = plan
        .carried()
        .iter()
        .map(String::as_str)
        .filter(|path| !known.iter().any(|seen| seen == path))
        .collect();
    if !introduced.is_empty() {
        let mut args = vec!["add", "--intent-to-add", "--"];
        args.extend(introduced.iter().copied());
        let out = git.run(TIMEOUT, None, &args)?;
        if !out.status.success() {
            return Err(git.wrap(&out, &args));
        }
    }

    let mut args = vec!["commit", "--only", "-m", plan.message.as_str(), "--"];
    args.extend(plan.carried().iter().map(String::as_str));
    let failure = match retry_index_lock(git, None, &args) {
        Ok(()) => return Ok(()),
        Err(failure) => failure,
    };

    // A hook can refuse, and then the intent-to-add entries are all that is
    // left of the attempt. Taking them back out leaves the repository exactly as
    // it was found, which is what makes a refused publish something an author
    // can ignore.
    forget(git, &introduced);

    match failure {
        Failure::CouldNot(problem) => Err(problem),
        Failure::Ran(out) => {
            let hooks = commit_hooks(git);
            if hooks.is_empty() {
                return Err(git.wrap(&out, &args));
            }
            Err(Problem::fixing(
                "hook_refused",
                format!(
                    "the repository's {} hook refused: {}",
                    hooks.join(" or "),
                    hook_said(&out.stderr_text())
                ),
                "fix what the hook reports, or publish without running the hooks",
            ))
        }
    }
}

/// Records the planned paths without running the repository's commit hooks, for
/// an author who has read why a hook refused and chosen to publish anyway.
///
/// Nothing the author has staged is involved, because the commit is built in an
/// index of its own. The paths still go through git, so clean filters and LFS
/// run; and the branch moves only if it still points where it did, which makes a
/// commit made in a terminal meanwhile fail this rather than disappear. Only
/// then are the published paths brought up to date in the real index, which
/// leaves every other entry in it as it was.
fn commit_without_hooks(git: &Git, plan: &Plan) -> Result<(), Problem> {
    let git_dir = git.git_dir()?;
    let branch = super::state::branch(git);
    if branch.is_empty() {
        return Err(Problem::new("detached_head", "HEAD is not on a branch"));
    }
    let reference = format!("refs/heads/{branch}");
    // An unborn branch has no commit yet: the first one starts from nothing and
    // may only be made while the branch still does not exist.
    let old = git
        .looking(&["rev-parse", "--verify", "-q", &reference])
        .unwrap_or_default();

    let index = git_dir.join("kite-publish.index");
    let _scratch = Scratch(index.clone());
    let ours = git
        .clone()
        .literal()
        .with(&[("GIT_INDEX_FILE", &index.to_string_lossy())]);

    if old.is_empty() {
        ours.saying(&["read-tree", "--empty"], None)?;
    } else {
        ours.saying(&["read-tree", &old], None)?;
    }
    let mut args = vec!["add", "--"];
    args.extend(plan.carried().iter().map(String::as_str));
    ours.saying(&args, None)?;
    let tree = ours.saying(&["write-tree"], None)?;

    let mut args = vec!["commit-tree", tree.as_str(), "-F", "-"];
    if !old.is_empty() {
        args.push("-p");
        args.push(&old);
    }
    // The message arrives on stdin rather than in an argument: it is the
    // author's text, and every limit a command line has is one it should not
    // meet.
    let made = git.saying(&args, Some(&format!("{}\n", plan.message)))?;

    if !git.ok(&["update-ref", "-m", "kite: publish", &reference, &made, &old]) {
        return Err(Problem::fixing(
            "git_failed",
            format!("{branch} moved while the publish was being committed"),
            "try again",
        ));
    }

    let mut args = vec!["update-index", "--add", "--remove", "--"];
    args.extend(plan.carried().iter().map(String::as_str));
    let updated = git.clone().literal().saying(&args, None);
    if let Err(problem) = updated {
        // Back to where it was, so the branch never holds a commit the index
        // disagrees with; a branch that had no commit goes back to none.
        if old.is_empty() {
            let _ = git.run(TIMEOUT, None, &["update-ref", "-d", &reference, &made]);
        } else {
            let _ = git.run(TIMEOUT, None, &["update-ref", &reference, &old, &made]);
        }
        return Err(problem);
    }
    Ok(())
}

/// The scratch index a commit without hooks is built in, removed when it is
/// done with.
pub(super) struct Scratch(pub(super) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(format!("{}.lock", self.0.display()));
    }
}

/// A command that ran and refused, or one that never ran.
pub(super) enum Failure {
    Ran(Output),
    CouldNot(Problem),
}

/// Runs a command that takes the index lock, waiting out the author's own git
/// command when it holds it.
///
/// The stale lock is never removed. `index.lock` belongs to git, and deleting
/// one that a running command owns corrupts the index it was protecting.
pub(super) fn retry_index_lock(
    git: &Git,
    stdin: Option<&str>,
    args: &[&str],
) -> Result<(), Failure> {
    let git_dir = git.git_dir().ok();
    let mut failure = None;
    for attempt in 0..INDEX_LOCK_RETRIES {
        match git.run(TIMEOUT, stdin, args) {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => failure = Some(Failure::Ran(out)),
            Err(problem) => {
                // A command that would not start is not waiting for a lock, so
                // there is nothing to wait for.
                return Err(Failure::CouldNot(problem));
            }
        }
        if !index_locked(git_dir.as_deref()) {
            break;
        }
        std::thread::sleep(backoff(attempt));
    }
    Err(failure.unwrap_or_else(|| Failure::CouldNot(Problem::new("git_failed", "git did not run"))))
}

/// How long to wait before asking git again, growing so that a burst of retries
/// does not stay in step, and jittered so that two processes do not either.
fn backoff(attempt: u32) -> Duration {
    let wait = INDEX_LOCK_BACKOFF * (1 << attempt);
    let jitter = wait / 2;
    let noise = Duration::from_nanos(
        (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|now| now.subsec_nanos())
            .unwrap_or(0) as u64)
            % jitter.as_nanos().max(1) as u64,
    );
    wait + noise
}

/// Whether another git command holds the index.
///
/// The check is on the file rather than on git's message, which git does not
/// promise to keep stable.
fn index_locked(git_dir: Option<&Path>) -> bool {
    git_dir.is_some_and(|dir| dir.join("index.lock").exists())
}

/// Lists the hooks that run on a commit and can refuse it.
fn commit_hooks(git: &Git) -> Vec<&'static str> {
    let Ok(dir) = git.looking(&["rev-parse", "--path-format=absolute", "--git-path", "hooks"])
    else {
        return Vec::new();
    };
    let mut active = Vec::new();
    for name in ["pre-commit", "prepare-commit-msg", "commit-msg"] {
        let Ok(info) = fs::metadata(Path::new(&dir).join(name)) else {
            continue;
        };
        if !info.is_dir() && runnable(&info) {
            active.push(name);
        }
    }
    active
}

/// Whether git would run what it found.
///
/// Git for Windows runs a hook that merely exists: there is no executable bit
/// for it to look at.
fn runnable(info: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        info.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = info;
        true
    }
}

/// The subset of paths git already knows about.
fn tracked(git: &Git, paths: &[String]) -> Result<Vec<String>, Problem> {
    let mut args = vec!["ls-files", "-z", "--"];
    args.extend(paths.iter().map(String::as_str));
    let out = git.looking_raw(&args)?;
    Ok(out
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Removes intent-to-add entries, restoring paths to untracked.
fn forget(git: &Git, paths: &[&str]) {
    if paths.is_empty() {
        return;
    }
    let mut args = vec!["rm", "--cached", "--ignore-unmatch", "-q", "--"];
    args.extend(paths.iter().copied());
    let _ = git.run(TIMEOUT, None, &args);
}

/// Sends the branch to its remote.
///
/// A push that would overwrite something is refused and handed back to the
/// author: what was rejected is still committed locally, so nothing is lost by
/// stopping.
pub(super) fn push(git: &Git, remote: &str, branch: &str, commit: &str) -> Result<(), Problem> {
    if remote.is_empty() || branch.is_empty() {
        return Err(Problem::fixing(
            "no_remote",
            "no remote to push to",
            "add one with 'git remote add origin <url>'",
        ));
    }

    let mut args = vec!["push", remote, branch];
    // An upstream is set on the first push so later ones need no arguments, and
    // so the branch reports ahead and behind counts.
    if git
        .looking(&["rev-parse", "--abbrev-ref", "@{upstream}"])
        .is_err()
    {
        args = vec!["push", "--set-upstream", remote, branch];
    }

    let out = git.run(PUSH_TIMEOUT, None, &args)?;
    if out.status.success() {
        return Ok(());
    }
    let said = out.stderr_text();
    let detail = said.trim();
    if detail.contains("non-fast-forward")
        || detail.contains("fetch first")
        || detail.contains("rejected")
    {
        return Err(Problem::fixing(
            "remote_moved",
            format!(
                "the remote has commits this branch does not: {}",
                first_line(detail)
            ),
            format!(
                "your commit {} is safe on this branch; nothing was overwritten",
                short(commit)
            ),
        ));
    }
    Err(git.wrap(&out, &args))
}

pub(super) fn head(git: &Git) -> String {
    git.looking(&["rev-parse", "HEAD"]).unwrap_or_default()
}

/// As much of a commit as a person reads.
pub(super) fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

/// The first line worth reading: git says where it was going first, and that is
/// never why it failed.
fn first_line(said: &str) -> String {
    said.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("To "))
        .unwrap_or(said.trim())
        .to_owned()
}

/// The first line of what a refusing hook wrote.
///
/// Git's own warnings come first on the same stream, such as the line ending
/// notice core.autocrlf prints, and they are not why the commit was refused.
fn hook_said(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty() && !line.starts_with("warning: ") && !line.starts_with("hint: ")
        })
        .map(str::to_owned)
        .unwrap_or_else(|| first_line(stderr))
}

/// The advisory lock, held for as long as a publish runs.
#[derive(Debug)]
pub(super) struct Lock {
    path: PathBuf,
}

impl Lock {
    /// Takes the lock, or reports who has it.
    ///
    /// The file is created exclusively, so whoever creates it holds the lock. A
    /// stale one is reported rather than removed: a lock nobody can explain is
    /// usually a process still running, and breaking it is how two publishes end
    /// up interleaved.
    pub(super) fn acquire(root: &Path) -> Result<Self, Problem> {
        let path = root.join(LOCK_PATH);
        if let Some(dir) = path.parent()
            && let Err(err) = fs::create_dir_all(dir)
        {
            return Err(Problem::new(
                "git_failed",
                format!("create {}: {err}", dir.display()),
            ));
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                // The owner is recorded so the message above can be acted on.
                let _ = writeln!(
                    file,
                    "pid {} at {}",
                    std::process::id(),
                    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
                );
                Ok(Self { path })
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(Problem::fixing(
                "locked",
                "another publish is in progress",
                format!(
                    "wait for it to finish. If nothing is running, remove {LOCK_PATH} yourself."
                ),
            )),
            Err(err) => Err(Problem::new(
                "git_failed",
                format!("create {LOCK_PATH}: {err}"),
            )),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusing_hook_is_quoted_rather_than_its_warnings() {
        // core.autocrlf prints a notice on the same stream, ahead of anything
        // the hook had to say.
        let stderr = "warning: in the working copy of 'a.md', LF will be replaced by CRLF\n\
                      e2e: no commits today\n";
        assert_eq!(hook_said(stderr), "e2e: no commits today");
    }

    #[test]
    fn a_push_that_was_rejected_reads_past_where_it_was_going() {
        let said = "To /tmp/remote.git\n ! [rejected]        main -> main (fetch first)\n\
                    error: failed to push some refs\n";
        assert_eq!(
            first_line(said),
            "! [rejected]        main -> main (fetch first)"
        );
    }

    #[test]
    fn a_lock_is_taken_once_and_released_when_the_publish_ends() {
        let root = std::env::temp_dir().join(format!("kite-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let first = Lock::acquire(&root).expect("the first publish takes the lock");
        let second = Lock::acquire(&root).expect_err("a second one does not");
        assert_eq!(second.code, "locked");
        assert!(second.detail.contains("another publish is in progress"));

        drop(first);
        Lock::acquire(&root).expect("the lock is released when the publish ends");
        fs::remove_dir_all(&root).ok();
    }
}
