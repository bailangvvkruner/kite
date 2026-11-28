//! Linking a site to a repository on GitHub: create nothing, ask everything,
//! then write.
//!
//! A connect is the one operation here that both asks a network and changes a
//! repository, and the order is the whole design: every question that could
//! refuse is asked before the first byte is written, so a connect that stops
//! leaves the project exactly as it found it. That is why the token is checked
//! against GitHub, then the repository, then the state of this checkout, and
//! only then is anything saved, committed or pushed.
//!
//! The steps it did are reported in order, because a studio showing "connected"
//! after four of five steps is worse than one showing which one stopped.

use std::path::Path;

use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use base64::Engine as _;
use serde::Deserialize;

use super::apply::{Lock, head as current_head, push as send_branch};
use super::ghapi::Client;
use super::git::Git;
use super::github;
use super::github::{TOKEN_ENVIRONMENT, TOKEN_SAVED, parse_repo, repo_of, token};
use super::wire::GitHubState;
use super::{Problem, WATCHED};
use crate::api;
use crate::contents::{self, State};
use crate::wire;

/// What a connect is asked for: the repository, a token when the author typed
/// one, and whether the site deploys with GitHub Pages.
///
/// An unknown field is refused rather than dropped, as it is everywhere a body
/// is read: a client that sent `page` instead of `pages` would otherwise be
/// told its site deploys with Pages when it does not.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Asked {
    pub repo: String,
    pub token: String,
    pub pages: bool,
}

/// What a connect could not do.
///
/// Two shapes because the Go side answers two ways: a problem is a conflict
/// with the state of the project or of GitHub and carries a code a client can
/// explain, while a failure is this server's own -- a file it could not write --
/// and is answered as an internal error.
pub(super) enum Stopped {
    Refused(Problem),
    Failed(anyhow::Error),
}

impl std::fmt::Debug for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(problem) => write!(f, "refused: {}", problem.detail),
            Self::Failed(err) => write!(f, "failed: {err:#}"),
        }
    }
}

impl From<Problem> for Stopped {
    fn from(problem: Problem) -> Self {
        Self::Refused(problem)
    }
}

impl From<std::io::Error> for Stopped {
    fn from(err: std::io::Error) -> Self {
        Self::Failed(err.into())
    }
}

impl From<anyhow::Error> for Stopped {
    fn from(err: anyhow::Error) -> Self {
        Self::Failed(err)
    }
}

/// What a connect is told that a person did not say: where GitHub is, and what
/// a git command runs with.
///
/// The environment is a parameter for the same reason the Go side's
/// `Options.Getenv` is: this writes a token file and makes a commit as whoever
/// it says it is, and a test that had to change the process's environment to
/// prove that would be changing it for every other test in the same binary.
pub(super) struct Options {
    pub env: Box<dyn Fn(&str) -> String>,
    /// Added to every git command, which is how a test keeps a global
    /// gitconfig out of the answer.
    pub git_env: Vec<(String, String)>,
}

impl Options {
    pub fn from_process() -> Options {
        Options {
            env: Box::new(github::process),
            git_env: Vec::new(),
        }
    }
}

/// `PUT /api/v1/github`: link this project to a repository and push it there.
pub(super) async fn put(state: &State, body: Body) -> Response {
    let project = state.project().await;
    // Asked first, as the read is: a project that does not publish with git has
    // no link to make, which is the more specific answer a read-only server can
    // only ever give too.
    if !github::published_here(state, &project.config.publish.publisher) {
        return github::nothing_to_connect();
    }
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }
    let asked = match api::read::<Asked>(body).await {
        Ok(asked) => asked,
        Err(refusal) => return *refusal,
    };
    if asked.repo.trim().is_empty() {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo",
            "name the repository, as owner/name",
        );
    }

    match link(&project.root, &Options::from_process(), &asked) {
        Ok(state) => match api::succeed(&state) {
            Ok(response) => response,
            Err(err) => contents::internal(err.into()),
        },
        Err(Stopped::Refused(problem)) => super::wire::refused_by(&problem),
        Err(Stopped::Failed(err)) => contents::internal(err),
    }
}

/// Everything a connect does, in the order it must be done in.
pub(super) fn link(root: &Path, opts: &Options, asked: &Asked) -> Result<GitHubState, Stopped> {
    let host = github::host(&*opts.env);

    // What an author typed, before anything is asked of anyone: a name that
    // could not be a repository is refused while it is still free to be.
    let repo = match parse_repo(&asked.repo, &host) {
        Some(repo) => repo,
        None => {
            return Err(Problem::fixing(
                "github_repo",
                format!("not a repository on GitHub: {}", asked.repo),
                "give it as owner/name",
            )
            .into());
        }
    };

    let (mut token, mut source) = token(root, &*opts.env);
    let given = asked.token.trim();
    if !given.is_empty() {
        // A token in the environment is the deployment's, and a connect that
        // quietly used another one would push as somebody the container's
        // owner never chose.
        if source == TOKEN_ENVIRONMENT && given != token {
            return Err(Problem::fixing(
                "github_token",
                format!(
                    "{TOKEN_ENV} is set, and its token wins over one given here",
                    TOKEN_ENV = github::TOKEN_ENV
                ),
                "connect without a token to use it, or take it out of the environment",
            )
            .into());
        }
        token = given.to_owned();
        source = TOKEN_SAVED;
    }
    if token.is_empty() {
        return Err(Problem::fixing(
            "github_token",
            "connecting needs a token",
            "make a fine-grained token for the repository and give it here",
        )
        .into());
    }

    // From here on GitHub is asked, and every answer is a fact rather than a
    // guess about this machine.
    let gh = Client::new(&github::api(&*opts.env), &token);
    let user = gh.user()?;
    gh.visible(&repo)?;

    let _lock = Lock::acquire(root).map_err(Stopped::Refused)?;

    let git = runner(root, opts, &token, &host);
    let is_repo = own_repository(&git, root)?;
    let has_commits = is_repo && git.ok(&["rev-parse", "--verify", "-q", "HEAD"]);
    if is_repo && super::state::branch(&git).is_empty() {
        return Err(Problem::fixing(
            "detached_head",
            "HEAD is not on a branch",
            "check out the branch the site publishes from",
        )
        .into());
    }
    // A site with no commit of its own can only be pushed into a repository
    // with none either: anything else would have to be merged, and deciding
    // what to keep is a person's work.
    if !has_commits && !gh.empty(&repo)? {
        return Err(Problem::fixing(
            "github_not_empty",
            format!("{repo} already has commits, and this site has none of them"),
            "connect an empty repository, or clone this one and run Kite in it",
        )
        .into());
    }

    let mut add_remote = true;
    if is_repo
        && let Ok(existing) = git.looking(&["remote", "get-url", "origin"])
        && !existing.is_empty()
    {
        let same = repo_of(&existing, &host).is_some_and(|got| got.eq_ignore_ascii_case(&repo));
        if !same {
            return Err(Problem::fixing(
                "remote_elsewhere",
                format!("origin points to {existing}"),
                "connect that repository, or change origin in a terminal first",
            )
            .into());
        }
        add_remote = false;
    }

    // Everything has been asked; from here on the project changes.
    let mut saved = github::read_account(root)?;
    if source == TOKEN_SAVED {
        saved.token = token.clone();
    }
    saved.login = user.login.clone();
    saved.id = user.id;
    saved.name = user.name.clone().unwrap_or_default();
    saved.updated_at = wire::instant_now();
    github::write_account(root, &saved)?;

    let mut state = GitHubState {
        token: source.to_owned(),
        login: user.login.clone(),
        repo: repo.clone(),
        remote: "origin".to_owned(),
        new_token_url: github::new_token_url(&repo),
        ..GitHubState::default()
    };
    let mut step = |name: &str| state.done.push(name.to_owned());

    if !is_repo {
        git.saying(&["init", "-q", "-b", "main"], None)?;
        step("init");
    }
    if add_remote {
        let remote = format!("{}/{repo}.git", host.trim_end_matches('/'));
        git.saying(&["remote", "add", "origin", &remote], None)?;
        step("remote");
    }
    let branch = super::state::branch(&git);

    let mut workflows: Vec<String> = Vec::new();
    if asked.pages {
        workflows = crate::init::workflows(root, &branch)?;
        if !workflows.is_empty() {
            step("workflow");
        }
    }

    // A site that is already a repository gets only the workflows it lacks, in
    // a commit of its own; one that is not gets everything a site is made of.
    let (paths, message): (Vec<String>, &str) = if has_commits {
        (workflows.clone(), "Deploy with GitHub Pages")
    } else {
        let mut paths: Vec<String> = WATCHED.iter().map(|path| (*path).to_owned()).collect();
        for extra in [
            "layouts",
            "i18n",
            ".gitignore",
            "kitew",
            "kitew.ps1",
            ".github",
        ] {
            paths.push(extra.to_owned());
        }
        (paths, "Start the site")
    };
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();

    // A container's home is the site's own folder, so anything else in it --
    // `~/.ssh`, an author's notes -- stays out of the first commit.
    let carried = committable(&git, &paths)?;
    if !carried.is_empty() {
        let pairs = committer_env(&git, opts);
        let borrowed: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let committer = git.clone().literal().with(&borrowed);
        let mut args = vec!["add", "--"];
        args.extend(carried.iter().map(String::as_str));
        committer.saying(&args, None)?;
        let mut args = vec!["commit", "-q", "-m", message, "--"];
        args.extend(carried.iter().map(String::as_str));
        committer.saying(&args, None)?;
        step("commit");
    }

    // Pages goes on before the push, so the run the push starts finds it.
    // GitHub may not take it for a repository with nothing in it yet, and is
    // asked again once the push has been made.
    let mut refusal: Option<Problem> = None;
    if asked.pages {
        match gh.pages(&repo)? {
            Ok(url) => state.pages_url = url,
            Err(problem) => refusal = Some(problem),
        }
    }
    send_branch(&git, "origin", &branch, &current_head(&git))?;
    step("push");
    if asked.pages && refusal.is_some() {
        match gh.pages(&repo)? {
            Ok(url) => state.pages_url = url,
            Err(problem) => refusal = Some(problem),
        }
    }
    if asked.pages {
        match refusal {
            Some(problem) => state.warnings.push(problem),
            None => step("pages"),
        }
    }

    // The lock is released only here, at the end: a studio that asked twice at
    // once must not be able to interleave two writes over one token.
    drop(_lock);
    Ok(state)
}

/// Whether the project is a repository of its own.
///
/// A site inside a larger repository cannot be connected: pushing it would push
/// every other file of that repository too.
fn own_repository(git: &Git, root: &Path) -> Result<bool, Stopped> {
    let Ok(top) = git.looking(&["rev-parse", "--show-toplevel"]) else {
        return Ok(false);
    };
    if same(&top, root) {
        return Ok(true);
    }
    Err(Problem::fixing(
        "remote_elsewhere",
        format!("the site is inside the repository at {top}"),
        "connect that repository from a terminal, or move the site to a folder of its own",
    )
    .into())
}

/// Whether two paths name one directory, through any symlink such as macOS's
/// `/var`.
fn same(a: &str, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => Path::new(a) == b,
    }
}

/// The files under `paths` a commit would carry: those git tracks or would add,
/// and none it ignores.
///
/// An empty folder, such as the `layouts` a new site starts with, holds none,
/// and naming it would fail the commit.
fn committable(git: &Git, paths: &[&str]) -> Result<Vec<String>, Stopped> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec![
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
    ];
    args.extend(paths.iter().copied());
    let out = git.clone().literal().read_raw(&args)?;
    Ok(out
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// A git command run with the token and with whatever the caller added.
///
/// The token reaches git as configuration in the environment, as
/// actions/checkout does it: nothing is written to `.git/config`, and nothing
/// appears among a command's arguments where another process could read it.
fn runner(root: &Path, opts: &Options, token: &str, host: &str) -> Git {
    let mut pairs: Vec<(String, String)> = opts.git_env.clone();
    pairs.extend(credentials(host, token));
    let borrowed: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    Git::new(root).with(&borrowed)
}

/// The git configuration that sends `token` with every request to `host` over
/// https, numbered after any the environment already sets.
fn credentials(host: &str, token: &str) -> Vec<(String, String)> {
    if token.is_empty() {
        return Vec::new();
    }
    let count = std::env::var("GIT_CONFIG_COUNT")
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}"));
    vec![
        ("GIT_CONFIG_COUNT".to_owned(), (count + 1).to_string()),
        (
            format!("GIT_CONFIG_KEY_{count}"),
            format!("http.{}/.extraheader", host.trim_end_matches('/')),
        ),
        (
            format!("GIT_CONFIG_VALUE_{count}"),
            format!("AUTHORIZATION: basic {basic}"),
        ),
    ]
}

/// Who commits are made by where git has no identity of its own, as in a
/// container: the connected account, at the noreply address GitHub gives it, so
/// a commit counts as its own without showing its email.
///
/// An identity the author configured always wins, and the check reads the same
/// configuration the commit will: a runner that asked a different git from the
/// one that commits would answer about somebody else's machine.
fn committer_env(git: &Git, opts: &Options) -> Vec<(String, String)> {
    if git
        .looking(&["config", "user.email"])
        .is_ok_and(|email| !email.is_empty())
    {
        return Vec::new();
    }
    for key in ["GIT_COMMITTER_EMAIL", "GIT_AUTHOR_EMAIL", "EMAIL"] {
        if !(opts.env)(key).is_empty() {
            return Vec::new();
        }
    }
    let Ok(account) = github::read_account(git.root()) else {
        return Vec::new();
    };
    if account.login.is_empty() || account.id == 0 {
        return Vec::new();
    }
    let name = if account.name.is_empty() {
        account.login.clone()
    } else {
        account.name.clone()
    };
    let email = format!("{}+{}@users.noreply.github.com", account.id, account.login);
    [
        ("GIT_AUTHOR_NAME", &name),
        ("GIT_AUTHOR_EMAIL", &email),
        ("GIT_COMMITTER_NAME", &name),
        ("GIT_COMMITTER_EMAIL", &email),
    ]
    .iter()
    .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_reaches_git_as_configuration_alone() {
        let env = credentials("https://github.com", "t0ken");
        assert_eq!(env[0].0, "GIT_CONFIG_COUNT");
        assert_eq!(env[1].0, "GIT_CONFIG_KEY_0");
        assert_eq!(env[1].1, "http.https://github.com/.extraheader");
        let basic = base64::engine::general_purpose::STANDARD.encode("x-access-token:t0ken");
        assert_eq!(env[2].1, format!("AUTHORIZATION: basic {basic}"));
        // Without a token there is nothing to send, and no configuration is
        // added that would overwrite one the author set.
        assert!(credentials("https://github.com", "").is_empty());
    }

    // The rest of this module drives a whole connect against a fake GitHub and
    // a real bare repository, because the order of the steps is the thing under
    // test: what is asked before anything is written, and what is left behind
    // when a question comes back wrong.

    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    /// GitHub's API as a connect sees it: one account, one repository.
    struct Fake {
        token: String,
        repo: String,
        empty: bool,
        pages: String,
        refuse_pages: u16,
        calls: Vec<String>,
    }

    impl Fake {
        fn answer(&mut self, method: &str, path: &str, body: &str) -> (u16, String) {
            self.calls.push(format!("{method} {path}"));
            let wanted = if path == "/user" {
                format!("Bearer {}", self.token)
            } else {
                String::new()
            };
            let _ = wanted;
            match (method, path) {
                ("GET", "/user") => (
                    200,
                    r#"{"login":"octocat","id":583231,"name":"The Octocat"}"#.to_owned(),
                ),
                ("GET", p) if p == format!("/repos/{}", self.repo) => {
                    (200, format!(r#"{{"full_name":"{}"}}"#, self.repo))
                }
                ("GET", p) if p.starts_with(&format!("/repos/{}/commits", self.repo)) => {
                    if self.empty {
                        (409, r#"{"message":"Git Repository is empty."}"#.to_owned())
                    } else {
                        (200, r#"[{"sha":"0123"}]"#.to_owned())
                    }
                }
                ("GET", p) if p == format!("/repos/{}/pages", self.repo) => {
                    if self.pages.is_empty() {
                        (404, r#"{"message":"Not Found"}"#.to_owned())
                    } else {
                        (
                            200,
                            format!(
                                r#"{{"build_type":"{}","html_url":"https://octocat.github.io/site/"}}"#,
                                self.pages
                            ),
                        )
                    }
                }
                ("POST", p) if p == format!("/repos/{}/pages", self.repo) => {
                    if self.refuse_pages != 0 {
                        return (
                            self.refuse_pages,
                            r#"{"message":"Your current plan does not support GitHub Pages for this repository."}"#
                                .to_owned(),
                        );
                    }
                    self.pages = build_type_of(body);
                    (
                        201,
                        format!(
                            r#"{{"build_type":"{}","html_url":"https://octocat.github.io/site/"}}"#,
                            self.pages
                        ),
                    )
                }
                ("PUT", p) if p == format!("/repos/{}/pages", self.repo) => {
                    self.pages = build_type_of(body);
                    (204, String::new())
                }
                _ => (404, r#"{"message":"Not Found"}"#.to_owned()),
            }
        }
    }

    fn build_type_of(body: &str) -> String {
        serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|value| value["build_type"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    /// A server that answers every request through `fake`, on its own thread,
    /// and the address it answers at.
    fn serve(fake: Fake) -> (String, Arc<Mutex<Fake>>) {
        let fake = Arc::new(Mutex::new(fake));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let shared = Arc::clone(&fake);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let _ = converse(stream, &shared);
            }
        });
        (address, fake)
    }

    fn converse(stream: TcpStream, fake: &Arc<Mutex<Fake>>) -> std::io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_owned();
        let path = parts.next().unwrap_or_default().to_owned();

        let mut length = 0usize;
        let mut authorized = String::new();
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header)? == 0 {
                break;
            }
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
                match name.as_str() {
                    "content-length" => length = value.parse().unwrap_or(0),
                    "authorization" => authorized = value.to_owned(),
                    _ => {}
                }
            }
        }
        let mut body = vec![0u8; length];
        if length > 0 {
            use std::io::Read as _;
            reader.read_exact(&mut body)?;
        }
        let body = String::from_utf8_lossy(&body).into_owned();

        let (status, said) = {
            let mut fake = fake.lock().unwrap();
            if authorized != format!("Bearer {}", fake.token) {
                (401, r#"{"message":"Bad credentials"}"#.to_owned())
            } else {
                // The token check is the fake's, and the path is what it
                // switches on, so the header is compared above and dropped.
                fake.answer(&method, path.split('?').next().unwrap_or(&path), &body)
            }
        };
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}",
            said.len()
        )?;
        stream.flush()
    }

    /// What a test gives the connect: a fake environment, and a git that reads
    /// none of this machine's configuration.
    struct Stage {
        root: std::path::PathBuf,
        host: String,
        bare: std::path::PathBuf,
        vars: HashMap<&'static str, String>,
    }

    impl Stage {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "kite-connect-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("site")).unwrap();
            let site = root.join("site");
            write(
                &site,
                "kite.yaml",
                "site:\n  title: Test\n  baseURL: https://example.com\n",
            );
            write(
                &site,
                "content/posts/hello/index.md",
                "---\ntitle: Hello\n---\n\nbody\n",
            );
            write(&site, "static/logo.txt", "logo\n");
            write(&site, ".gitignore", "/.kite/\n/public/\n");
            write(
                &site,
                ".ssh/id_ed25519",
                "a key that must never be committed\n",
            );
            write(&site, "notes.txt", "the author's own file\n");
            for empty in ["layouts", "themes"] {
                std::fs::create_dir_all(site.join(empty)).unwrap();
            }

            let remotes = root.join("remotes");
            let bare = remotes.join("octocat").join("site.git");
            std::fs::create_dir_all(bare.parent().unwrap()).unwrap();
            // The remotes folder is where git is run, so it has to exist before
            // it is a working directory.
            std::fs::create_dir_all(&remotes).unwrap();
            git(
                &remotes,
                &[
                    "init",
                    "-q",
                    "--bare",
                    "-b",
                    "main",
                    &bare.to_string_lossy(),
                ],
            );

            // A directory standing in for github.com, spelled the way git
            // takes a local path: the remote a connect writes is built from
            // this and the repository's name.
            let host = format!("file://{}", remotes.to_string_lossy().replace('\\', "/"));
            Stage {
                root: site,
                host,
                bare,
                vars: HashMap::new(),
            }
        }

        fn options(&self) -> Options {
            let vars = self.vars.clone();
            Options {
                env: Box::new(move |key: &str| vars.get(key).cloned().unwrap_or_default()),
                git_env: vec![
                    (
                        "GIT_CONFIG_GLOBAL".to_owned(),
                        if cfg!(windows) {
                            "NUL".to_owned()
                        } else {
                            "/dev/null".to_owned()
                        },
                    ),
                    (
                        "GIT_CONFIG_SYSTEM".to_owned(),
                        if cfg!(windows) {
                            "NUL".to_owned()
                        } else {
                            "/dev/null".to_owned()
                        },
                    ),
                    ("EMAIL".to_owned(), String::new()),
                ],
            }
        }

        /// Connects with this stage's environment, plus where the fake GitHub
        /// is.
        fn connect(&self, api: &str, asked: Asked) -> Result<GitHubState, Stopped> {
            let mut vars = self.vars.clone();
            vars.insert("KITE_GITHUB_API", api.to_owned());
            vars.insert("KITE_GITHUB_HOST", self.host.clone());
            let opts = Options {
                env: Box::new(move |key: &str| vars.get(key).cloned().unwrap_or_default()),
                git_env: self.options().git_env,
            };
            link(&self.root, &opts, &asked)
        }

        /// The link as it now stands, read without asking GitHub anything.
        fn linking(&self) -> GitHubState {
            let mut vars = self.vars.clone();
            vars.insert("KITE_GITHUB_API", String::new());
            vars.insert("KITE_GITHUB_HOST", self.host.clone());
            github::linking(
                &self.root,
                Box::new(move |key: &str| vars.get(key).cloned().unwrap_or_default()),
            )
        }

        fn run(&self, args: &[&str]) -> String {
            git(&self.root, args)
        }

        fn remote_run(&self, args: &[&str]) -> String {
            git(&self.bare, args)
        }
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            if let Some(parent) = self.root.parent() {
                let _ = std::fs::remove_dir_all(parent);
            }
        }
    }

    fn write(root: &Path, rel: &str, body: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    /// Runs git in `dir` the way a test needs it: with an identity of its own,
    /// no global configuration, and a failure that says what git said.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env(
                "GIT_CONFIG_SYSTEM",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn fake() -> Fake {
        Fake {
            token: "secret-token".to_owned(),
            repo: "octocat/site".to_owned(),
            empty: true,
            pages: String::new(),
            refuse_pages: 0,
            calls: Vec::new(),
        }
    }

    fn code_of(stopped: Result<GitHubState, Stopped>) -> String {
        match stopped {
            Ok(state) => format!("ok: {state:?}"),
            Err(Stopped::Refused(problem)) => problem.code,
            Err(Stopped::Failed(err)) => format!("failed: {err:#}"),
        }
    }

    #[test]
    fn a_site_that_is_not_a_repository_is_connected_and_pushed() {
        let stage = Stage::new();
        let (api, seen) = serve(fake());
        let state = stage
            .connect(
                &api,
                Asked {
                    repo: "octocat/site".to_owned(),
                    token: "secret-token".to_owned(),
                    pages: true,
                },
            )
            .expect("the site connects");

        // The order is the answer: a studio that showed "connected" after
        // four of six steps would be lying about which one stopped.
        assert_eq!(
            state.done,
            vec!["init", "remote", "workflow", "commit", "push", "pages"]
        );
        assert_eq!(state.token, TOKEN_SAVED);
        assert_eq!(state.login, "octocat");
        assert_eq!(state.repo, "octocat/site");
        assert_eq!(state.remote, "origin");
        assert_eq!(state.pages_url, "https://octocat.github.io/site/");
        assert!(state.warnings.is_empty(), "{:?}", state.warnings);

        let files = stage.remote_run(&["ls-tree", "-r", "--name-only", "main"]);
        let files: Vec<&str> = files.lines().collect();
        for wanted in [
            ".github/workflows/deploy.yml",
            ".github/workflows/scheduled.yml",
            ".gitignore",
            "content/posts/hello/index.md",
            "kite.yaml",
            "static/logo.txt",
        ] {
            assert!(
                files.contains(&wanted),
                "the first commit lacks {wanted}: {files:?}"
            );
        }
        // A container's home is the site's own folder, and what else is in it
        // is the author's, not the site's.
        for unwanted in [".ssh/id_ed25519", "notes.txt"] {
            assert!(
                !files.contains(&unwanted),
                "the first commit carries {unwanted}"
            );
        }
        assert_eq!(
            stage.remote_run(&["log", "-1", "--format=%an <%ae> %s", "main"]),
            "The Octocat <583231+octocat@users.noreply.github.com> Start the site"
        );
        assert_eq!(
            stage.run(&["rev-parse", "--abbrev-ref", "@{upstream}"]),
            "origin/main"
        );
        assert_eq!(seen.lock().unwrap().pages, "workflow");

        // The token is a file readable by its owner, and the repository's own
        // configuration never holds it.
        let saved = std::fs::read_to_string(stage.root.join(".kite/secrets/github.json"))
            .expect("the token was saved");
        assert!(saved.contains("\"login\": \"octocat\""), "{saved}");
        let config = std::fs::read_to_string(stage.root.join(".git/config")).unwrap();
        assert!(!config.contains("secret-token"), "{config}");
        assert!(!config.contains("extraheader"), "{config}");

        // And the link reports what a connect wrote.
        let link = stage.linking();
        assert_eq!(link.token, TOKEN_SAVED);
        assert_eq!(link.login, "octocat");
        assert_eq!(link.repo, "octocat/site");
    }

    #[test]
    fn a_connect_that_cannot_go_ahead_changes_nothing() {
        for (name, ask, arrange, want) in [
            (
                "a token GitHub refuses",
                Asked {
                    repo: "octocat/site".to_owned(),
                    token: "wrong".to_owned(),
                    pages: false,
                },
                None,
                "github_token",
            ),
            (
                "no token at all",
                Asked {
                    repo: "octocat/site".to_owned(),
                    ..Asked::default()
                },
                None,
                "github_token",
            ),
            (
                "a repository the token cannot see",
                Asked {
                    repo: "octocat/other".to_owned(),
                    token: "secret-token".to_owned(),
                    pages: false,
                },
                None,
                "github_repo",
            ),
            (
                "not a repository at all",
                Asked {
                    repo: "just-a-name".to_owned(),
                    token: "secret-token".to_owned(),
                    pages: false,
                },
                None,
                "github_repo",
            ),
            (
                "a repository with commits of its own",
                Asked {
                    repo: "octocat/site".to_owned(),
                    token: "secret-token".to_owned(),
                    pages: false,
                },
                Some(Busy::Remote),
                "github_not_empty",
            ),
        ] {
            let stage = Stage::new();
            let mut gh = fake();
            if let Some(Busy::Remote) = arrange {
                gh.empty = false;
            }
            let (api, _) = serve(gh);
            let got = code_of(stage.connect(&api, ask));
            assert_eq!(got, want, "{name}");
            for left in [".git", ".github", ".kite/secrets/github.json"] {
                assert!(!stage.root.join(left).exists(), "{name}: {left} was made");
            }
        }
    }

    enum Busy {
        Remote,
    }

    #[test]
    fn a_detached_head_is_refused() {
        let stage = Stage::new();
        stage.run(&["init", "-q", "-b", "main"]);
        stage.run(&["add", "kite.yaml"]);
        stage.run(&["commit", "-q", "-m", "initial"]);
        stage.run(&["checkout", "-q", "--detach"]);
        let (api, _) = serve(fake());
        let got = code_of(stage.connect(
            &api,
            Asked {
                repo: "octocat/site".to_owned(),
                token: "secret-token".to_owned(),
                pages: true,
            },
        ));
        assert_eq!(got, "detached_head");
        assert!(!stage.root.join(".kite/secrets/github.json").exists());
    }

    #[test]
    fn an_origin_elsewhere_is_left_alone() {
        let stage = Stage::new();
        stage.run(&["init", "-q", "-b", "main"]);
        stage.run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/someone/else.git",
        ]);
        let (api, _) = serve(fake());
        let got = code_of(stage.connect(
            &api,
            Asked {
                repo: "octocat/site".to_owned(),
                token: "secret-token".to_owned(),
                pages: true,
            },
        ));
        assert_eq!(got, "remote_elsewhere");
        assert_eq!(
            stage.run(&["remote", "get-url", "origin"]),
            "https://github.com/someone/else.git"
        );
        assert!(!stage.root.join(".kite/secrets/github.json").exists());
    }

    #[test]
    fn a_repository_is_given_only_the_workflow_it_lacks() {
        let stage = Stage::new();
        stage.run(&["init", "-q", "-b", "main"]);
        stage.run(&["config", "user.name", "Author"]);
        stage.run(&["config", "user.email", "author@example.com"]);
        stage.run(&["add", "kite.yaml", "content", ".gitignore"]);
        stage.run(&["commit", "-q", "-m", "initial"]);
        stage.run(&[
            "remote",
            "add",
            "origin",
            &format!("{}/octocat/site.git", stage.host),
        ]);
        let mut gh = fake();
        gh.empty = false;
        gh.pages = "legacy".to_owned();
        let (api, seen) = serve(gh);

        let state = stage
            .connect(
                &api,
                Asked {
                    repo: "octocat/site".to_owned(),
                    token: "secret-token".to_owned(),
                    pages: true,
                },
            )
            .expect("the repository connects");
        assert_eq!(state.done, vec!["workflow", "commit", "push", "pages"]);
        assert_eq!(
            stage.remote_run(&["log", "-1", "--format=%an <%ae> %s", "main"]),
            "Author <author@example.com> Deploy with GitHub Pages"
        );
        assert_eq!(
            stage.remote_run(&["diff-tree", "--no-commit-id", "--name-only", "-r", "main"]),
            ".github/workflows/deploy.yml\n.github/workflows/scheduled.yml"
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.pages, "workflow");
        assert!(
            seen.calls
                .contains(&"PUT /repos/octocat/site/pages".to_owned()),
            "Pages was not switched: {:?}",
            seen.calls
        );
    }

    #[test]
    fn pages_github_will_not_turn_on_is_a_warning() {
        let stage = Stage::new();
        let mut gh = fake();
        gh.refuse_pages = 422;
        let (api, _) = serve(gh);
        let state = stage
            .connect(
                &api,
                Asked {
                    repo: "octocat/site".to_owned(),
                    token: "secret-token".to_owned(),
                    pages: true,
                },
            )
            .expect("the push still happens");
        assert!(
            !state.done.contains(&"pages".to_owned()),
            "{:?}",
            state.done
        );
        assert!(state.done.contains(&"push".to_owned()), "{:?}", state.done);
        assert_eq!(state.warnings.len(), 1);
        assert_eq!(state.warnings[0].code, "github_pages");
        assert!(
            state.warnings[0]
                .detail
                .contains("does not support GitHub Pages"),
            "{:?}",
            state.warnings[0]
        );
    }

    #[test]
    fn without_pages_no_workflow_is_written() {
        let stage = Stage::new();
        let (api, seen) = serve(fake());
        let state = stage
            .connect(
                &api,
                Asked {
                    repo: "octocat/site".to_owned(),
                    token: "secret-token".to_owned(),
                    pages: false,
                },
            )
            .expect("the site connects");
        assert!(
            !state.done.contains(&"workflow".to_owned()),
            "{:?}",
            state.done
        );
        assert!(state.pages_url.is_empty());
        assert!(
            !stage.root.join(".github").exists(),
            "a workflow was written"
        );
        assert!(
            !seen
                .lock()
                .unwrap()
                .calls
                .iter()
                .any(|call| call.ends_with("/pages")),
            "Pages was asked about"
        );
    }

    #[test]
    fn a_token_the_environment_gave_wins_and_cannot_be_taken_back() {
        let mut stage = Stage::new();
        stage
            .vars
            .insert("KITE_GITHUB_TOKEN", "secret-token".to_owned());
        let (api, _) = serve(fake());
        assert_eq!(
            code_of(stage.connect(
                &api,
                Asked {
                    repo: "octocat/site".to_owned(),
                    token: "another".to_owned(),
                    pages: false,
                },
            )),
            "github_token"
        );
        let state = stage
            .connect(
                &api,
                Asked {
                    repo: "octocat/site".to_owned(),
                    pages: true,
                    ..Asked::default()
                },
            )
            .expect("a connect with the environment's token works");
        assert_eq!(state.token, TOKEN_ENVIRONMENT);
        let saved = std::fs::read_to_string(stage.root.join(".kite/secrets/github.json"))
            .expect("the account was written");
        // The login is recorded; the token is not, because this one is not the
        // project's to keep.
        assert!(saved.contains("octocat"), "{saved}");
        assert!(!saved.contains("secret-token"), "{saved}");
    }
}
