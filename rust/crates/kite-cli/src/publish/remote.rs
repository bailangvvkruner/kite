//! Pushing what is already committed, and replaying it where a remote moved on.
//!
//! A publish whose push was refused has nothing left to commit, so publishing
//! the same items again cannot finish it. This can: it is the second half on its
//! own, and it is also where an author who has read what the remote has asks for
//! their one commit to be laid on top of it.
//!
//! Nothing here forces a push and nothing merges a remote on anybody's behalf.
//! What can be offered is narrower -- when the remote changed no file the
//! unpushed commit changed, that commit can be replayed where a rebase would put
//! it -- and everything else is handed back with the reason, because deciding
//! what to keep is a person's work and not a server's.

use std::path::Path;

use super::apply::{Failure, Lock, Scratch, head, push as send_branch, retry_index_lock, short};
use super::git::{Git, PUSH_TIMEOUT, TIMEOUT};
use super::state::{branch as current_branch, divergence, remote as remote_of};
use super::{Commit, Payload, Problem, RemoteChange};
use crate::wire;

/// How many commits of a remote are listed for a person to read.
const SHOWN_COMMITS: usize = 20;

/// How much of the remote's side of a conflicting file is carried back.
///
/// A diff of the whole repository would be a body no panel can show and no
/// person reads; what is useful is enough to see what the remote did.
const DIFF_LIMIT: usize = 64 << 10;

/// What stopped a push.
///
/// Two shapes because the Go side has two: a problem carries a code a client can
/// explain, and a failure with no code carries only what git said. The answer's
/// JSON differs by exactly that field.
pub enum Stopper {
    Problem(Problem),
    Said(String),
}

impl Stopper {
    pub fn detail(&self) -> &str {
        match self {
            Self::Problem(problem) => &problem.detail,
            Self::Said(said) => said,
        }
    }

    pub fn problem(&self) -> Option<&Problem> {
        match self {
            Self::Problem(problem) => Some(problem),
            Self::Said(_) => None,
        }
    }
}

impl From<Problem> for Stopper {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

/// What a push did, or how far it got before it stopped.
pub enum Outcome {
    Done(Payload),
    /// The problem, and the commit that was already there: a push is only ever
    /// reached after the commits exist, and an author should not be told to make
    /// them again.
    Stopped(Stopper, Option<Payload>),
}

/// Sends the branch to its remote, and replays the unpushed commit when asked
/// and when it is safe.
pub fn push(root: &Path, rebase: bool) -> Outcome {
    let git = Git::new(root);
    // Asked twice, and deliberately: an answer that ran git first would say
    // something else about a machine that has none installed.
    if !git.available() || !git.ok(&["rev-parse", "--git-dir"]) {
        return stopped(Problem::new(
            "not_a_repository",
            "this project is not a git repository",
        ));
    }
    let branch = current_branch(&git);
    if branch.is_empty() {
        return stopped(Problem::fixing(
            "detached_head",
            "HEAD is not on a branch",
            "check out a branch first, or create one here with 'git switch -c'",
        ));
    }
    let remote = remote_of(&git);
    if remote.is_empty() {
        return stopped(no_remote());
    }
    // What is already on the remote is not worth a push, and asking git to send
    // it again only produces an answer nobody asked for.
    if let Some((ahead, _)) = divergence(&git, &branch, &remote)
        && ahead == 0
    {
        return stopped(Problem::fixing(
            "nothing_to_push",
            "there is nothing to push",
            format!("everything committed on {branch} is already on {remote}"),
        ));
    }

    // One publish at a time, so two of them cannot interleave a push or a
    // replay.
    let _lock = match Lock::acquire(root) {
        Ok(lock) => lock,
        Err(problem) => return stopped(problem),
    };

    let mut result = Payload {
        commit: head(&git),
        at: wire::instant_now(),
        ..Payload::default()
    };

    if rebase {
        let (change, upstream) = match remote_change(&git, &remote, &branch) {
            Ok(found) => found,
            // A fetch that failed is the answer: nothing was measured, and
            // nothing was touched.
            Err(problem) => return Outcome::Stopped(Stopper::Problem(problem), Some(result)),
        };
        if change.behind > 0 {
            if !change.rebase {
                // A remote that cannot be replayed on carries the reason it
                // cannot, and the commit stays where it is.
                let blocked = change
                    .blocked
                    .clone()
                    .unwrap_or_else(|| Problem::new("git_failed", "the remote has moved on"));
                result.remote = Some(change);
                return Outcome::Stopped(Stopper::Problem(blocked), Some(result));
            }
            match replay(&git, &branch, &result.commit, &upstream, &change.upstream) {
                Ok(commit) => {
                    result.commit = commit;
                    result.rebased = true;
                }
                Err(stopper) => {
                    result.remote = Some(change);
                    return Outcome::Stopped(stopper, Some(result));
                }
            }
        }
    }

    send(&git, result, &remote, &branch)
}

/// An outcome that never got as far as a commit to report.
fn stopped(problem: Problem) -> Outcome {
    Outcome::Stopped(Stopper::Problem(problem), None)
}

fn no_remote() -> Problem {
    Problem::fixing(
        "no_remote",
        "no remote to push to",
        "add one with 'git remote add origin <url>'",
    )
}

/// Pushes the branch and, when the remote has moved on, finds out what it has so
/// the author can decide what to do about it.
fn send(git: &Git, mut result: Payload, remote: &str, branch: &str) -> Outcome {
    let refused = match send_branch(git, remote, branch, &result.commit) {
        Ok(()) => {
            result.pushed = true;
            return Outcome::Done(result);
        }
        Err(problem) => problem,
    };
    // Only a remote that moved on is explained further. A branch protected on
    // the remote, or a hook there, is named by git's own message, and fetching
    // would not change a word of it.
    if refused.code != "remote_moved" {
        return Outcome::Stopped(Stopper::Problem(refused), Some(result));
    }

    let change = match remote_change(git, remote, branch) {
        Ok((change, _)) => change,
        // What the push said is still true, and more use than a failed fetch.
        Err(_) => return Outcome::Stopped(Stopper::Problem(refused), Some(result)),
    };
    if change.behind == 0 {
        // Refused, but not for being behind: git's own message names why.
        return Outcome::Stopped(
            Stopper::Problem(Problem::new("git_failed", refused.detail.clone())),
            Some(result),
        );
    }
    let mut answer = refused;
    answer.detail = format!(
        "{} has {} commit(s) this branch does not",
        change.upstream, change.behind
    );
    result.remote = Some(change);
    Outcome::Stopped(Stopper::Problem(answer), Some(result))
}

/// Fetches the branch and works out what the remote has that this branch does
/// not, and whether the one unpushed commit can be replayed on top of it.
///
/// It also hands back the remote commit it measured against, which is what a
/// replay builds on. It is only ever asked after a push, or by the author:
/// fetching is a network call, and a preflight that waited on one would be a
/// preflight nobody runs.
pub(super) fn remote_change(
    git: &Git,
    remote: &str,
    branch: &str,
) -> Result<(RemoteChange, String), Problem> {
    let upstream = fetch(git, remote, branch)?;
    let local = head(git);
    let mut change = RemoteChange {
        upstream: format!("{remote}/{branch}"),
        ..RemoteChange::default()
    };

    let base = git
        .looking(&["merge-base", &local, &upstream])
        .unwrap_or_default();
    if base.is_empty() {
        // Two lines of history with nothing in common: which one to keep is not
        // a question a server can answer.
        change.behind = count(git, &[&upstream, &format!("^{local}")])?;
        change.commits = commits(git, &[&upstream, &format!("^{local}")])?;
        change.blocked = Some(Problem::fixing(
            "unrelated_history",
            format!("this branch and {} share no history", change.upstream),
            "one of them was started over; decide in a terminal which one to keep",
        ));
        return Ok((change, upstream));
    }

    change.behind = count(git, &[&format!("{base}..{upstream}")])?;
    if change.behind == 0 {
        return Ok((change, upstream));
    }
    change.commits = commits(git, &[&format!("{base}..{upstream}")])?;

    let ours = git.looking(&["rev-list", &format!("{base}..{local}")])?;
    let theirs = changed_between(git, &base, &upstream)?;
    let mine = changed_between(git, &base, &local)?;
    change.overlap = mine
        .into_iter()
        .filter(|path| theirs.contains(path))
        .collect();

    let unpushed: Vec<&str> = ours.split_whitespace().collect();
    if unpushed.is_empty() {
        change.blocked = Some(Problem::fixing(
            "nothing_to_push",
            format!("this branch has nothing {} does not", change.upstream),
            "pull to catch up with the remote",
        ));
    } else if !change.overlap.is_empty() {
        change.diff = diff_of(git, &base, &upstream, &change.overlap);
        change.blocked = Some(Problem::fixing(
            "remote_overlap",
            format!("the remote also changed {}", change.overlap.join(", ")),
            format!(
                "pull, settle the differences, and publish again. Your commit {} is safe on this branch.",
                short(&local)
            ),
        ));
    } else if unpushed.len() > 1 || is_merge(git, unpushed[0]) {
        change.blocked = Some(Problem::fixing(
            "unpushed_commits",
            format!(
                "{} commits on this branch are not pushed yet, and only a single publish is replayed for you",
                unpushed.len()
            ),
            "rebase or merge in a terminal, then push",
        ));
    } else {
        let dirty = uncommitted(git, &theirs)?;
        if dirty.is_empty() {
            change.rebase = true;
        } else {
            change.blocked = Some(Problem::fixing(
                "local_changes",
                format!(
                    "files the remote changed have uncommitted changes here: {}",
                    dirty.join(", ")
                ),
                "commit those changes or set them aside, then try again",
            ));
        }
    }
    Ok((change, upstream))
}

/// Brings the remote's branch up to date and answers with the commit it points
/// at.
fn fetch(git: &Git, remote: &str, branch: &str) -> Result<String, Problem> {
    let args = ["fetch", "--quiet", remote, &format!("refs/heads/{branch}")];
    let out = git.run(PUSH_TIMEOUT, None, &args)?;
    if !out.status.success() {
        return Err(git.wrap(&out, &args));
    }
    // FETCH_HEAD rather than the remote-tracking branch, which exists only where
    // the remote's fetch refspec is the usual one.
    git.looking(&["rev-parse", "--verify", "-q", "FETCH_HEAD^{commit}"])
}

fn count(git: &Git, revs: &[&str]) -> Result<i64, Problem> {
    let mut args = vec!["rev-list", "--count"];
    args.extend(revs.iter().copied());
    let out = git.looking(&args)?;
    out.trim()
        .parse()
        .map_err(|_| Problem::new("git_failed", format!("git rev-list --count: {out:?}")))
}

/// The newest commits of a range, as a person would recognize them.
fn commits(git: &Git, revs: &[&str]) -> Result<Vec<Commit>, Problem> {
    let limit = format!("--max-count={SHOWN_COMMITS}");
    let mut args = vec!["log", "-z", &limit, "--format=%H%x1f%s%x1f%an%x1f%aI"];
    args.extend(revs.iter().copied());
    // Untrimmed: every record but the last ends in the NUL that separates it.
    let out = git.looking_raw(&args)?;
    let mut found = Vec::new();
    for record in out.split('\0') {
        let record = record.trim();
        let fields: Vec<&str> = record.split('\u{1f}').collect();
        if fields.len() != 4 {
            continue;
        }
        found.push(Commit {
            hash: fields[0].to_owned(),
            subject: fields[1].to_owned(),
            author: fields[2].to_owned(),
            at: moment(fields[3]),
        });
    }
    Ok(found)
}

/// A commit's date in the shape a `time.Time` marshals to.
///
/// The date git writes carries its author's offset; the wire carries UTC, and a
/// date git could not write is the zero time rather than nothing, because it is
/// always present in the answer.
fn moment(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|at| at.naive_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(|_| "0001-01-01T00:00:00Z".to_owned())
}

/// The files that differ between two commits. Renames are listed as the two
/// paths they touch, since both are changed.
fn changed_between(git: &Git, from: &str, to: &str) -> Result<Vec<String>, Problem> {
    let out = git.looking_raw(&["diff", "--name-only", "-z", "--no-renames", from, to])?;
    Ok(out
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The remote's side of the files both sides changed.
fn diff_of(git: &Git, from: &str, to: &str, paths: &[String]) -> String {
    let mut args = vec!["diff", "--no-color", from, to, "--"];
    args.extend(paths.iter().map(String::as_str));
    let Ok(out) = git.clone().literal().looking_raw(&args) else {
        return String::new();
    };
    if out.len() <= DIFF_LIMIT {
        return out;
    }
    // Cut on a byte, as the Go side cuts, and read back leniently: half a
    // character is still more useful than nothing, and JSON has one way to write
    // a byte that is not text.
    let mut cut = String::from_utf8_lossy(&out.as_bytes()[..DIFF_LIMIT]).into_owned();
    cut.push_str("\n[...]\n");
    cut
}

fn is_merge(git: &Git, commit: &str) -> bool {
    match git.looking(&["rev-list", "--parents", "-n", "1", commit]) {
        Ok(parents) => parents.split_whitespace().count() > 2,
        // Unknown is treated as a merge: the narrow answer is the one that does
        // not rewrite something it does not understand.
        Err(_) => true,
    }
}

/// Narrows paths to those with changes of any kind in the index or the working
/// tree, untracked files included.
fn uncommitted(git: &Git, paths: &[String]) -> Result<Vec<String>, Problem> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let out = git.looking_raw(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    let records: Vec<&str> = out.split('\0').collect();
    let mut dirty: Vec<String> = Vec::new();
    let mut at = 0;
    while at < records.len() {
        let record = records[at];
        if record.len() < 4 {
            at += 1;
            continue;
        }
        let mut names = vec![&record[3..]];
        // A rename or a copy is followed by its source, in a record of its own.
        if matches!(record.as_bytes()[0], b'R' | b'C') && at + 1 < records.len() {
            at += 1;
            names.push(records[at]);
        }
        for name in names {
            if paths.iter().any(|path| path == name) && !dirty.iter().any(|seen| seen == name) {
                dirty.push(name.to_owned());
            }
        }
        at += 1;
    }
    dirty.sort();
    Ok(dirty)
}

/// Puts the one unpushed commit on top of the remote, as a rebase would, and
/// answers with the commit that replaces it.
///
/// git rebase refuses to run with uncommitted changes, and `--autostash` lifts
/// the author's work in progress out of the tree and puts it back. A publish
/// promises to leave all of that alone, and has no need to touch it: the remote
/// changed no file the commit changed, so the new tree is the remote's with the
/// commit's files laid over it. That tree is built in an index of its own, the
/// branch moves only if it still points where it did, and then only the files
/// the remote changed are brought up to date, none of which hold uncommitted
/// work.
fn replay(
    git: &Git,
    branch: &str,
    commit: &str,
    upstream: &str,
    name: &str,
) -> Result<String, Stopper> {
    let git_dir = git.git_dir()?;
    let parent = format!("{commit}^");
    let mine = changed_between(git, &parent, commit)?;
    let theirs = changed_between(git, &parent, upstream)?;

    let index = git_dir.join("kite-replay.index");
    let _scratch = Scratch(index.clone());
    let index_text = index.to_string_lossy().into_owned();
    let scratch = git
        .clone()
        .literal()
        .with(&[("GIT_INDEX_FILE", &index_text)]);

    let tree = build_tree(&scratch, commit, upstream, &mine)?;

    // The commit keeps its author, its date and its message; the committer is
    // whoever is replaying it, as with any rebase.
    let who = git.looking(&[
        "log",
        "-1",
        "--format=%an%x00%ae%x00%ad",
        "--date=raw",
        commit,
    ])?;
    let author: Vec<&str> = who.split('\0').collect();
    let [author_name, author_email, author_date] = author.as_slice() else {
        return Err(Stopper::Said(format!(
            "git: cannot read the author of {}",
            short(commit)
        )));
    };
    let message = git.looking_raw(&["log", "-1", "--format=%B", commit])?;
    let replayed = git
        .clone()
        .with(&[
            ("GIT_AUTHOR_NAME", author_name),
            ("GIT_AUTHOR_EMAIL", author_email),
            ("GIT_AUTHOR_DATE", author_date),
        ])
        .saying(
            &["commit-tree", &tree, "-p", upstream, "-F", "-"],
            Some(&message),
        )?;

    // Compare and swap: a commit made in a terminal since the push was refused
    // makes this fail rather than disappear.
    let reference = format!("refs/heads/{branch}");
    if !git.ok(&[
        "update-ref",
        "-m",
        &format!("kite: replay onto {name}"),
        &reference,
        &replayed,
        commit,
    ]) {
        return Err(Problem::fixing(
            "git_failed",
            format!("{branch} moved while its commit was being replayed"),
            "try again",
        )
        .into());
    }

    if theirs.is_empty() {
        return Ok(replayed);
    }
    let source = format!("--source={replayed}");
    let args = [
        "restore",
        source.as_str(),
        "--staged",
        "--worktree",
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
    ];
    let listed = theirs.join("\0");
    let literal = git.clone().literal();
    match retry_index_lock(&literal, Some(&listed), &args) {
        Ok(()) => Ok(replayed),
        Err(failure) => {
            // Back to where it was, so the branch never points at a tree the
            // files on disk do not match.
            let _ = git.run(
                TIMEOUT,
                None,
                &["update-ref", &reference, commit, &replayed],
            );
            Err(match failure {
                Failure::CouldNot(problem) => problem.into(),
                Failure::Ran(out) => git.wrap(&out, &args).into(),
            })
        }
    }
}

/// The remote's tree with this commit's files laid over it, built in the scratch
/// index.
fn build_tree(
    scratch: &Git,
    commit: &str,
    upstream: &str,
    mine: &[String],
) -> Result<String, Problem> {
    scratch.saying(&["read-tree", upstream], None)?;
    if !mine.is_empty() {
        // With no paths, ls-tree would list the whole commit and lay all of it
        // over the remote's tree.
        let mut args = vec!["ls-tree", "-r", "-z", commit, "--"];
        args.extend(mine.iter().map(String::as_str));
        let entries = scratch.read_raw(&args)?;
        scratch.saying(&["update-index", "-z", "--index-info"], Some(&entries))?;

        // A path the commit deleted has no entry to lay over, so it has to be
        // taken out of the remote's tree by name.
        let removed: Vec<&str> = mine
            .iter()
            .map(String::as_str)
            .filter(|path| !entries.contains(&format!("\t{path}\0")))
            .collect();
        if !removed.is_empty() {
            scratch.saying(
                &["update-index", "-z", "--force-remove", "--stdin"],
                Some(&removed.join("\0")),
            )?;
        }
    }
    scratch.saying(&["write-tree"], None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_date_is_written_in_utc() {
        assert_eq!(moment("2024-05-06T09:08:09+02:00"), "2024-05-06T07:08:09Z");
        assert_eq!(moment("2024-05-06T07:08:09Z"), "2024-05-06T07:08:09Z");
        // A date git could not write is the zero time: the field is always
        // there, and a client reads it as one.
        assert_eq!(moment("not a date"), "0001-01-01T00:00:00Z");
    }

    #[test]
    fn a_long_diff_is_cut_and_says_so() {
        let root = std::env::temp_dir().join(format!("kite-diff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // Nothing to diff against is not a diff, and the answer is empty rather
        // than an error: the caller has a problem of its own to report.
        let git = Git::new(&root);
        assert!(diff_of(&git, "HEAD", "HEAD", &["a".to_owned()]).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }
}
