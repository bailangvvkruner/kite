//! Asking git which files a checkout moved.
//!
//! A pull, checkout or rebase rewrites many files at once. Comparing the two
//! commits tells us exactly which ones, so switching branches costs work
//! proportional to the diff rather than to the size of the site. An empty
//! answer means "nothing extra to force": the stat walk still covers
//! everything.
//!
//! This is `internal/index/git.go`, and it has to answer what that answers,
//! because it decides which rows a pass re-reads. A pass that trusts stat over
//! git keeps a row whose content a checkout replaced, and that row is one the
//! Go side would have rewritten — the same files, two indexes.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Mirrors `gitTimeout` in `internal/index/git.go`: a slow or wedged
/// repository can never block an interactive command.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The commit `HEAD` names, or `None` when the tree is not a repository and
/// when git is not installed.
pub fn head(root: &Path) -> Option<String> {
    run(root, &["rev-parse", "HEAD"]).filter(|head| !head.is_empty())
}

/// The content paths that differ between two commits.
///
/// `None` means git could not say — the old commit may be gone after a rebase
/// or a shallow fetch. Not knowing the diff is safe: the stat walk is still
/// authoritative.
pub fn changed(root: &Path, previous: &str, current: &str) -> Option<BTreeSet<String>> {
    let out = run(
        root,
        &["diff", "--name-only", previous, current, "--", "content"],
    )?;
    Some(parse(&out))
}

/// Every non-empty line of a `--name-only` listing, trimmed.
fn parse(out: &str) -> BTreeSet<String> {
    out.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Runs one read-only git command and returns its stdout, trimmed.
///
/// Every failure — git missing, not a repository, a non-zero exit, a command
/// that outlived the timeout, output that is not UTF-8 — is `None`, because
/// indexing has to work in a directory that is not a repository and on a
/// machine with no git at all.
fn run(root: &Path, args: &[&str]) -> Option<String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        // Never let git block on a credential or editor prompt inside a server,
        // and never take the index's lock for a read.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;

    // The pipe is drained on its own thread. A diff over a thousand files fills
    // it, and a process that blocked on a full pipe would time itself out and
    // report "no answer" for a repository that was answering fine.
    let mut pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    });

    let deadline = Instant::now() + TIMEOUT;
    let finished = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => break false,
        }
    };
    if !finished {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let status = child.wait().ok()?;
    let bytes = reader.join().ok()?;
    if !status.success() {
        return None;
    }
    String::from_utf8(bytes)
        .ok()
        .map(|out| out.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A listing is one path a line, and git names paths with forward slashes on
    // every platform, which is how the scanner spells them too.
    #[test]
    fn a_listing_is_one_path_a_line() {
        let out = parse("content/posts/a/index.md\n\ncontent/posts/b/index.md\n");
        assert_eq!(
            out,
            ["content/posts/a/index.md", "content/posts/b/index.md"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        );
        assert!(parse("").is_empty());
        assert!(parse("\n \n").is_empty());
    }
}
