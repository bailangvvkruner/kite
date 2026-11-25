//! What a publish would do, worked out without touching anything.
//!
//! Every check here answers a question with a real answer, never a guess. Where
//! a repository is in a state this program does not understand, the publish
//! stops: guessing wrong here means rewriting somebody's work, and no amount of
//! convenience is worth that.

use std::fs;
use std::path::Path;

use super::state::{branch, divergence, remote};
use super::{Git, Plan, Problem, Request};

/// The files git leaves behind while an operation is only half done.
///
/// Committing during one of them would fold this publish into whatever the
/// author is in the middle of.
const IN_FLIGHT: &[(&str, &str)] = &[
    ("MERGE_HEAD", "a merge"),
    ("REBASE_HEAD", "a rebase"),
    ("CHERRY_PICK_HEAD", "a cherry-pick"),
    ("REVERT_HEAD", "a revert"),
    ("BISECT_LOG", "a bisect"),
];

/// GitHub refuses a push carrying a file over the hard limit outright and warns
/// above the soft one. Finding that out from a rejected push, after the commit
/// is already made, is the failure this check moves earlier.
const HARD_FILE_LIMIT: u64 = 100 << 20;
const SOFT_FILE_LIMIT: u64 = 50 << 20;

/// The commit subject this request asks for.
pub fn message(req: &Request, configured: &str) -> String {
    if !req.message.is_empty() {
        return req.message.clone();
    }
    if !configured.is_empty() {
        return configured.to_owned();
    }
    match req.paths.len() {
        0 => "publish".to_owned(),
        1 => format!("publish: {}", item_name(&req.paths[0])),
        n => format!("publish: {n} files"),
    }
}

/// What to call a path in a commit subject.
///
/// A bundle and a single file are both named by the item they hold, so
/// `content/posts/hello` and `content/posts/hello.md` both come out as
/// `hello`.
fn item_name(path: &str) -> String {
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    let base = base_of(trimmed);
    let name = if base == "index.md" {
        base_of(dir_of(trimmed))
    } else {
        base
    };
    strip_ext(name)
}

/// The last element of a slash separated path, as Go's `path.Base` finds it.
fn base_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(at) => &path[at + 1..],
        None => path,
    }
}

/// Everything before the last element, as Go's `path.Dir` finds it.
fn dir_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(at) => &path[..at],
        None => ".",
    }
}

/// A name without its extension, as Go's `path.Ext` defines it.
fn strip_ext(name: &str) -> String {
    match name.rfind('.') {
        Some(at) => name[..at].to_owned(),
        None => name.to_owned(),
    }
}

/// Everything wrong with a repository, in one answer.
pub fn plan(root: &Path, configured: &str, req: &Request) -> Plan {
    let git = Git::new(root);
    let mut plan = Plan {
        publisher: "git".to_owned(),
        message: message(req, configured),
        skip_hooks: req.skip_hooks,
        ..Plan::default()
    };

    if !git.available() {
        plan.problems.push(Problem::fixing(
            "git_missing",
            "git is not installed",
            "install git, or commit and publish this project yourself",
        ));
        return plan;
    }
    if !git.ok(&["rev-parse", "--git-dir"]) {
        plan.problems.push(Problem::fixing(
            "not_a_repository",
            "this project is not a git repository",
            "run 'git init' here, or set publish.publisher to none",
        ));
        return plan;
    }
    let git_dir = match git.git_dir() {
        Ok(dir) => dir,
        Err(problem) => {
            plan.problems.push(problem);
            return plan;
        }
    };

    // content/ inside a submodule means the files this publish writes belong to
    // a different repository than the one being committed here.
    if let Ok(out) = git.looking(&["rev-parse", "--show-superproject-working-tree"])
        && !out.is_empty()
    {
        plan.problems.push(Problem::fixing(
            "submodule",
            format!("this repository is a submodule of {out}"),
            "publish from the outer repository instead",
        ));
    }

    // A detached head commits onto nothing a branch points at, so the work is
    // reachable only by hash and is lost on the next checkout.
    if !git.ok(&["symbolic-ref", "-q", "HEAD"]) {
        plan.problems.push(Problem::fixing(
            "detached_head",
            "HEAD is not on a branch",
            "check out a branch first, or create one here with 'git switch -c'",
        ));
    }

    if let Some((_, what)) = IN_FLIGHT
        .iter()
        .find(|(marker, _)| git_dir.join(marker).exists())
    {
        plan.problems.push(Problem::fixing(
            "operation_in_flight",
            format!("{what} is in progress"),
            "finish or abort it before publishing",
        ));
    }

    plan.branch = branch(&git);
    plan.remote = remote(&git);

    check_paths(&git, req, &mut plan);
    check_lfs(&git, &mut plan);
    check_sizes(root, &mut plan);
    check_remote(&git, req, &mut plan);
    plan
}

/// Keeps a publish to exactly what it was asked to publish.
fn check_paths(git: &Git, req: &Request, plan: &mut Plan) {
    let mut carry: Vec<String> = Vec::new();
    for asked in &req.paths {
        let clean = clean_path(asked);
        if clean.is_empty() || clean == "." || clean.starts_with("../") || is_absolute(&clean) {
            plan.problems.push(Problem::new(
                "git_failed",
                format!("refusing to publish a path outside the project: {asked}"),
            ));
            continue;
        }
        if !carry.contains(&clean) {
            carry.push(clean);
        }
    }
    // The order a commit carries its paths in is the order a status lists them,
    // so neither side depends on how the request happened to spell them.
    carry.sort();

    // Paths git sees no change in are dropped rather than refused: asking to
    // publish a post that is already committed should be a quiet success.
    let changed = match changed_paths(git, &carry) {
        Ok(changed) => changed,
        Err(problem) => {
            plan.problems.push(problem);
            return;
        }
    };
    plan.paths = Some(changed.clone());

    if changed.is_empty() {
        plan.problems.push(Problem::fixing(
            "nothing_to_publish",
            "there is nothing to publish",
            "everything asked for is already committed",
        ));
        return;
    }

    // The author may have staged their own version of a file this is about to
    // commit. Committing it would carry their staged content under this
    // commit's message, which is not what either of them meant.
    let mut args: Vec<&str> = vec!["diff", "--name-only", "--cached", "--"];
    args.extend(changed.iter().map(String::as_str));
    if let Ok(staged) = git.looking(&args)
        && !staged.is_empty()
    {
        plan.warnings.push(Problem::fixing(
            "staged_elsewhere",
            format!(
                "you have already staged changes to: {}",
                staged.replace('\n', ", ")
            ),
            "publishing will commit what is on disk, including what you staged",
        ));
    }
}

/// A set of paths narrowed to those git reports as changed, including files
/// that are not tracked yet.
fn changed_paths(git: &Git, paths: &[String]) -> Result<Vec<String>, Problem> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    // --porcelain is the one status format git promises not to change.
    let mut args: Vec<&str> = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--",
    ];
    args.extend(paths.iter().map(String::as_str));
    let out = git.looking_raw(&args)?;

    let mut changed: Vec<String> = Vec::new();
    for name in super::state::porcelain(&out) {
        if !name.is_empty() && !changed.contains(&name) {
            changed.push(name);
        }
    }
    changed.sort();
    Ok(changed)
}

/// Refuses to publish a file that should become an LFS pointer when git-lfs is
/// not installed.
///
/// Without the filter git stores the whole file where a pointer belongs. To the
/// repository's owner that is corruption, and it is silent.
fn check_lfs(git: &Git, plan: &mut Plan) {
    let mut args: Vec<&str> = vec!["check-attr", "filter", "-z", "--"];
    args.extend(plan.carried().iter().map(String::as_str));
    let Ok(out) = git.looking(&args) else {
        return;
    };
    if !out.contains("lfs") || git.ok(&["lfs", "version"]) {
        return;
    }
    plan.problems.push(Problem::fixing(
        "lfs_missing",
        "some of these files are tracked by git-lfs, which is not installed",
        "install git-lfs and run 'git lfs install', or publish these files yourself",
    ));
}

/// Reports files large enough for the host to object to.
fn check_sizes(root: &Path, plan: &mut Plan) {
    for rel in plan.carried().to_vec() {
        let Ok(info) = fs::metadata(root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)))
        else {
            continue; // a deletion has nothing to weigh
        };
        if info.is_dir() {
            continue;
        }
        if info.len() > HARD_FILE_LIMIT {
            plan.problems.push(Problem::fixing(
                "quota_exceeded",
                format!(
                    "{rel} is {}, over the 100MB a push may carry",
                    human_size(info.len())
                ),
                "track it with git-lfs, or keep it out of the repository",
            ));
        } else if info.len() > SOFT_FILE_LIMIT {
            plan.warnings.push(Problem::fixing(
                "quota_exceeded",
                format!(
                    "{rel} is {}, which most hosts will warn about",
                    human_size(info.len())
                ),
                "consider git-lfs for files this size",
            ));
        }
    }
}

/// A size for a sentence a person reads, not for arithmetic.
fn human_size(bytes: u64) -> String {
    let n = bytes as f64;
    if bytes >= 1 << 30 {
        format!("{:.1}GB", n / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1}MB", n / (1u64 << 20) as f64)
    } else if bytes >= 1 << 10 {
        format!("{:.1}KB", n / (1u64 << 10) as f64)
    } else {
        format!("{bytes}B")
    }
}

/// Reports what stands between this branch and the remote.
fn check_remote(git: &Git, req: &Request, plan: &mut Plan) {
    if !req.push {
        plan.push = false;
        return;
    }
    if plan.remote.is_empty() {
        plan.warnings.push(Problem::fixing(
            "no_remote",
            "this repository has no remote",
            "the commit will be made locally; add a remote to publish it",
        ));
        plan.push = false;
        return;
    }
    plan.push = true;

    // Commits the remote has that this branch does not. Pushing on top of them
    // is refused by git anyway; saying so now is the difference between a plan
    // and a surprise.
    if let Some((_, behind)) = divergence(git, &plan.branch, &plan.remote)
        && behind > 0
    {
        plan.warnings.push(Problem::fixing(
            "remote_moved",
            format!("{behind} commit(s) on the remote are not in this branch"),
            "the push will be refused; if they change none of these files, the commit can \
             then go on top of them, and otherwise pull first",
        ));
    }
}

/// A path as git would spell it: what Go's `filepath.Clean` then `ToSlash` say.
///
/// Lexical, like Go's own: nothing here looks at the disk.
fn clean_path(path: &str) -> String {
    let slashed = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let absolute = is_absolute(&slashed);
    let mut parts: Vec<&str> = Vec::new();
    for part in slashed.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if absolute => {}
            ".." => parts.push(".."),
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        return format!("/{joined}");
    }
    if joined.is_empty() {
        return ".".to_owned();
    }
    joined
}

/// Whether a path is absolute in the sense the machine it runs on means.
///
/// On Windows a leading slash is not enough: an absolute path starts with a
/// drive letter, or with the two of a UNC share.
fn is_absolute(path: &str) -> bool {
    if path.starts_with('/') {
        return !cfg!(windows);
    }
    if cfg!(windows) {
        let bytes = path.as_bytes();
        return bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'/' || bytes[2] == b'\\');
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_subject_names_the_item_rather_than_the_directory_it_lives_in() {
        assert_eq!(item_name("content/posts/hello"), "hello");
        assert_eq!(item_name("content/posts/hello/"), "hello");
        assert_eq!(item_name("content/posts/hello/index.md"), "hello");
        assert_eq!(item_name("content/posts/hello.md"), "hello");
        assert_eq!(item_name("kite.yaml"), "kite");
        assert_eq!(item_name("kite.lock"), "kite");
    }

    #[test]
    fn a_subject_is_composed_from_what_the_request_named() {
        let mut req = Request::default();
        assert_eq!(message(&req, ""), "publish");
        assert_eq!(message(&req, "content"), "content");

        req.paths = vec!["content/posts/hello".to_owned()];
        assert_eq!(message(&req, ""), "publish: hello");
        req.paths.push("static/a.png".to_owned());
        assert_eq!(message(&req, ""), "publish: 2 files");

        req.message = "a subject of my own".to_owned();
        assert_eq!(message(&req, "content"), "a subject of my own");
    }

    #[test]
    fn a_path_is_cleaned_the_way_git_would_spell_it() {
        assert_eq!(clean_path("./content/posts/a"), "content/posts/a");
        assert_eq!(clean_path("content//posts/a/"), "content/posts/a");
        assert_eq!(clean_path("content/posts/../a"), "content/a");
        assert_eq!(clean_path(""), ".");
        assert_eq!(clean_path("."), ".");
        assert_eq!(clean_path("../a"), "../a");
        assert!(!is_absolute(&clean_path("../a")));
    }

    #[test]
    fn a_size_is_written_the_way_a_person_reads_it() {
        assert_eq!(human_size(512), "512B");
        assert_eq!(human_size(2048), "2.0KB");
        assert_eq!(human_size(3 << 20), "3.0MB");
        assert_eq!(human_size(100 << 20), "100.0MB");
        assert_eq!(human_size(2 << 30), "2.0GB");
    }
}
