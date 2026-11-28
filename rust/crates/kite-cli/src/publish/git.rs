//! The git binary, run in one repository.
//!
//! Nothing about a repository is reimplemented here. It is configured with the
//! author's credential helper, their signing key, their hooks and their
//! .gitattributes filters, and a library that read the object database itself
//! would be reading a repository that is not quite theirs -- the first time an
//! author noticed would be when a file that should have become an LFS pointer
//! was stored whole.
//!
//! What is added is what a server needs and a terminal does not: a bound on how
//! long a command may take, and every way of asking a question closed off. A
//! process asked for a password has nobody to ask, and a request that waits
//! forever for one is the worst failure this module could produce.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use super::Problem;

/// How long one git command may take.
///
/// A wedged command inside a request is indistinguishable from a hung server,
/// and the one most likely to wedge is the one that reaches the network.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// And how long a push may take, which is the command that talks to a remote.
pub const PUSH_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// How often a running command is looked at, which is the cost of a deadline.
const POLL: Duration = Duration::from_millis(5);

/// The git binary, run in one repository.
#[derive(Clone)]
pub struct Git {
    root: PathBuf,
    /// Added to every command: the scratch index a replay works in, and the
    /// pathspecs that must be taken as spelled.
    extra: Vec<(String, String)>,
}

impl Git {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            extra: Vec::new(),
        }
    }

    /// The same repository, with more of an environment.
    pub fn with(mut self, env: &[(&str, &str)]) -> Self {
        for (key, value) in env {
            self.extra.push(((*key).to_owned(), (*value).to_owned()));
        }
        self
    }

    /// Whether git can be run at all.
    pub fn available(&self) -> bool {
        self.run(TIMEOUT, None, &["--version"]).is_ok()
    }

    /// The directory every command is run in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A command, with everything that makes a prompt impossible.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.root).args(args);
        // Git is never asked anything on its standard input that this process
        // does not hand it: what it wants to know comes from the repository.
        // The caller decides which of the two it is.
        // Whether a warning reaches the author in their own language or only
        // into a log, English is the language a failure is told apart in.
        command.env("LANGUAGE", "en");
        // A server asked for a password has nobody to ask. Every way of asking
        // is closed off, so that a hang becomes an error.
        command.env("GIT_TERMINAL_PROMPT", "0");
        command.env("SSH_ASKPASS_REQUIRE", "never");
        command.env("GIT_ASKPASS", self.root.join(".kite").join("no-askpass"));
        // Only when the author has not configured ssh themselves, so a custom
        // ssh command of theirs keeps working.
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        for (key, value) in &self.extra {
            command.env(key, value);
        }
        command
    }

    /// Runs a command and hands back all three of what it did.
    ///
    /// A command that ran and failed is an answer, not an error: what it said
    /// on its way out is the useful part, and only the caller knows whether a
    /// failure is expected.
    pub fn run(
        &self,
        limit: Duration,
        stdin: Option<&str>,
        args: &[&str],
    ) -> Result<Output, Problem> {
        let mut command = self.command(args);
        command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|err| self.unrunnable(&err, args))?;

        if let Some(text) = stdin
            && let Some(mut pipe) = child.stdin.take()
        {
            // Written before anything is read back. What is written this way is
            // a commit message and a list of paths, which fit in the pipe: a
            // write that could wait on the child would deadlock against a child
            // waiting on the write to end.
            let _ = pipe.write_all(text.as_bytes());
        }
        let out = child.stdout.take().map(draining);
        let err = child.stderr.take().map(draining);

        let deadline = Instant::now() + limit;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(err) => {
                    return Err(Problem::new(
                        "git_failed",
                        format!("git {}: {err}", args.join(" ")),
                    ));
                }
            }
            if Instant::now() >= deadline {
                // Whatever it was doing, it is not going to finish, and a
                // request cannot wait for it.
                let _ = child.kill();
                let _ = child.wait();
                return Err(Problem {
                    code: "git_failed".to_owned(),
                    detail: format!(
                        "git {} did not finish in time",
                        args.first().copied().unwrap_or("git")
                    ),
                    fix: "check whether the remote is reachable".to_owned(),
                });
            }
            std::thread::sleep(POLL);
        };

        Ok(Output {
            status,
            stdout: collected(out),
            stderr: collected(err),
        })
    }

    /// Runs a command for its exit status, for the many git questions whose
    /// whole answer is whether they succeeded.
    pub fn ok(&self, args: &[&str]) -> bool {
        self.run(TIMEOUT, None, args)
            .is_ok_and(|out| out.status.success())
    }

    /// Runs a command and answers with what it wrote, trimmed.
    pub fn saying(&self, args: &[&str], stdin: Option<&str>) -> Result<String, Problem> {
        let out = self.run(TIMEOUT, stdin, args)?;
        if !out.status.success() {
            return Err(self.wrap(&out, args));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// The same repository, with every path taken as spelled.
    ///
    /// A file name with a glob character in it would otherwise be a pattern,
    /// and could match files nobody named.
    pub fn literal(self) -> Self {
        self.with(&[("GIT_LITERAL_PATHSPECS", "1")])
    }

    /// The same, untrimmed, for output whose leading whitespace is data.
    ///
    /// A porcelain status line begins with two status characters, and for a
    /// file that is changed but not staged the first of them is a space.
    /// Trimming shifts every field left and quietly renames the first path.
    pub fn read_raw(&self, args: &[&str]) -> Result<String, Problem> {
        let out = self.run(TIMEOUT, None, args)?;
        if !out.status.success() {
            return Err(self.wrap(&out, args));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// The same, with the index left alone.
    ///
    /// A status check that took the index lock would collide with the author's
    /// own git command in a terminal beside it, which is a status check that
    /// makes someone's commit fail.
    pub fn looking_raw(&self, args: &[&str]) -> Result<String, Problem> {
        self.clone()
            .with(&[("GIT_OPTIONAL_LOCKS", "0")])
            .read_raw(args)
    }

    /// And trimmed, which is what most of them are read for.
    pub fn looking(&self, args: &[&str]) -> Result<String, Problem> {
        Ok(self.looking_raw(args)?.trim().to_owned())
    }

    /// The repository's git directory, absolute.
    pub fn git_dir(&self) -> Result<PathBuf, Problem> {
        let out = self.looking(&["rev-parse", "--absolute-git-dir"])?;
        if out.is_empty() {
            return Err(Problem::new("git_failed", "git: no git directory"));
        }
        Ok(PathBuf::from(out))
    }

    /// Turns a failed command into the answer a caller can act on.
    ///
    /// Git's own message is almost always more useful than anything this could
    /// say instead, so it is carried through; what is added is what the author
    /// can do about it.
    pub fn wrap(&self, out: &Output, args: &[&str]) -> Problem {
        self.wrapped(&out.stderr_text(), &out.status, args)
    }

    /// The same, for a failure that has no output: a command that would not
    /// start at all.
    fn unrunnable(&self, err: &std::io::Error, args: &[&str]) -> Problem {
        if err.kind() == std::io::ErrorKind::NotFound {
            // The one failure a server can do nothing about, and the caller is
            // told about it before it runs anything.
            return Problem::new("git_missing", "git is not installed");
        }
        Problem::new("git_failed", format!("git {}: {err}", args.join(" ")))
    }

    fn wrapped(&self, stderr: &str, status: &ExitStatus, args: &[&str]) -> Problem {
        let detail = match stderr.trim() {
            "" => status.to_string(),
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
        Problem::new("git_failed", format!("git {}: {detail}", args.join(" ")))
    }
}

/// What a command wrote, read from a thread of its own: a command that fills a
/// pipe while nobody reads it blocks, and one that blocks never exits.
fn draining<R: Read + Send + 'static>(mut pipe: R) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

fn collected(handle: Option<std::thread::JoinHandle<Vec<u8>>>) -> Vec<u8> {
    handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default()
}

/// An `Output`'s stderr as text, which is what a failure is read out of.
pub trait Said {
    fn stderr_text(&self) -> String;
}

impl Said for Output {
    fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// The ways git reports that it needed to ask and could not.
///
/// Matched on text because git offers no exit code for it; that is also why the
/// messages are asked for in English.
pub fn credential_failure(detail: &str) -> bool {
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

    #[test]
    fn a_binary_that_is_not_there_is_a_missing_git() {
        let nowhere = std::env::temp_dir().join(format!("kite-no-repo-{}", std::process::id()));
        let err = Git::new(&nowhere).unrunnable(
            &std::io::Error::from(std::io::ErrorKind::NotFound),
            &["rev-parse"],
        );
        // A missing binary and a machine that has none installed are the same
        // answer, and the caller is told before it looks for a repository.
        assert_eq!(err.code, "git_missing", "{err:?}");
    }
}
