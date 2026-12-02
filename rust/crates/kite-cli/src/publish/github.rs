//! The link between this project and GitHub, as far as it lives on this
//! computer.
//!
//! The studio's publish panel opens on this question: is this site connected,
//! to which repository, and with a token from where. Answering it costs no
//! network -- the token is a file or a variable, the repository is what the
//! remote says -- which is the point: a panel that needs GitHub up before it can
//! say anything shows a spinner where an answer exists.
//!
//! What a *connect* does is the other half, and lives in [`super::connect`]: it
//! asks GitHub about a token and a repository, and only then writes anything
//! down. What is here is what those two halves share -- the token, who it
//! belongs to, and how a repository address is spelled.

use std::path::Path;

use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;

use super::wire::GitHubState;
use super::{Git, state};
use crate::api;
use crate::contents::{self, State};

/// Where a token given in the studio is kept, relative to the project root: a
/// directory every project Kite creates ignores, readable by its owner alone.
pub const TOKEN_FILE: &str = ".kite/secrets/github.json";

/// Supplies the token instead, for a container or CI, and wins over the file.
pub const TOKEN_ENV: &str = "KITE_GITHUB_TOKEN";

/// Where repositories on GitHub are pushed to over https.
pub const HOST: &str = "https://github.com";

/// As `GitHubState.Token` says it: the environment wins, then the file.
pub const TOKEN_SAVED: &str = "saved";
pub const TOKEN_ENVIRONMENT: &str = "environment";

/// Reads one environment variable, as this process's own unless a caller says
/// otherwise.
///
/// The reader is a parameter for the same reason the Go side's `Options.Getenv`
/// is: a connect writes a token file and makes a commit as whoever it says it
/// is, and a test that had to change the process's environment to prove that
/// would be changing it for every other test in the same binary.
pub type Env<'a> = &'a dyn Fn(&str) -> String;

/// The process's own environment, trimmed of nothing: a caller trims what it
/// wants trimmed.
pub fn process(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

/// Where GitHub's API is, which a test points at a server of its own.
///
/// Named after the Go side's `Options.GitHubAPI`, which is likewise only ever
/// set by a test: nothing a person runs needs to say where GitHub is.
pub(super) fn api(env: Env) -> String {
    let named = env("KITE_GITHUB_API");
    if named.trim().is_empty() {
        return super::ghapi::API.to_owned();
    }
    named.trim().to_owned()
}

/// Where a connected repository is pushed to, `https://github.com` unless a
/// test points it at a directory.
pub(super) fn host(env: Env) -> String {
    let named = env("KITE_GITHUB_HOST");
    if named.trim().is_empty() {
        return HOST.to_owned();
    }
    named.trim().to_owned()
}

/// `GET /api/v1/github`.
pub async fn linked(state: &State) -> Response {
    let project = state.project().await;
    if !published_here(state, &project.config.publish.publisher) {
        return nothing_to_connect();
    }
    answering(&project.root, &process)
}

/// `DELETE /api/v1/github`.
///
/// Forgets the token the studio saved. One the environment gave cannot be
/// taken away from here, which is why the answer is the link as it now stands
/// rather than an empty body: the panel learns what is true after the removal,
/// not what the removal hoped for.
pub async fn forget(state: &State) -> Response {
    let project = state.project().await;
    // Asked first, as the Go side asks it: a project that has no such link to
    // forget is the more specific refusal, and the one a read-only server can
    // only ever give.
    if !published_here(state, &project.config.publish.publisher) {
        return nothing_to_connect();
    }
    if let Err(err) = remove(&project.root) {
        eprintln!("forget the github token: {err}");
        return contents::internal(err.into());
    }
    answering(&project.root, &process)
}

/// The link as it stands, which both routes answer with.
pub(super) fn answering(root: &Path, env: Env) -> Response {
    match api::succeed(&described(root, env)) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// The link as it stands, without an HTTP answer around it.
///
/// Two callers: `GET /api/v1/github` wraps it in a response, and
/// `kite github` prints it as a report. That is the point of it being here
/// rather than in either of them -- the panel and the terminal ask one
/// function what the link is.
pub fn linking(root: &Path, env: Box<dyn Fn(&str) -> String>) -> GitHubState {
    described(root, &*env)
}

/// A project that publishes nothing through a repository has nothing to link.
pub(super) fn nothing_to_connect() -> Response {
    api::fail(
        StatusCode::NOT_IMPLEMENTED,
        "read_only",
        "this project does not publish with git",
    )
}

/// Whether this server has a publisher that knows about GitHub.
///
/// The empty name is the default and means git, as it does everywhere a
/// publisher can be named. A server started to look at a project rather than
/// write to it has no publisher at all -- there is nothing here that could
/// connect, push or forget -- so it answers as a project that publishes nothing
/// through a repository, which is what the Go side's missing publisher says.
pub(super) fn published_here(state: &State, publisher: &str) -> bool {
    state.writable && matches!(publisher, "" | "git")
}

/// What is known about the link, worked out from this computer alone.
pub(super) fn described(root: &Path, env: Env) -> GitHubState {
    let (_, source) = token(root, env);
    let mut out = GitHubState {
        token: source.to_owned(),
        ..GitHubState::default()
    };

    // The login is what GitHub said when the site was connected, and it is only
    // worth reporting beside a token that came from that same file: a token from
    // the environment belongs to nobody this project has ever met.
    if !source.is_empty()
        && let Ok(account) = read_account(root)
    {
        out.login = account.login;
    }

    // The repository is whatever the remote points at. A remote that is not on
    // GitHub is not a mistake to report -- an author may push to a git server
    // of their own -- so the answer simply says nothing about where it goes.
    let git = Git::new(root);
    let remote = state::remote(&git);
    let host = host(env);
    if !remote.is_empty()
        && let Ok(url) = git.looking(&["remote", "get-url", &remote])
        && let Some(repo) = repo_of(&url, &host)
    {
        out.repo = repo;
        out.remote = remote;
    }

    out.new_token_url = new_token_url(&out.repo);
    out
}

/// The token this project pushes with, and where it comes from.
pub(super) fn token(root: &Path, env: Env) -> (String, &'static str) {
    let given = env(TOKEN_ENV);
    let given = given.trim();
    if !given.is_empty() {
        return (given.to_owned(), TOKEN_ENVIRONMENT);
    }
    match read_account(root) {
        Ok(account) if !account.token.is_empty() => (account.token, TOKEN_SAVED),
        // A file that cannot be read is not a token, and saying "saved" about it
        // would promise a push that cannot authenticate.
        _ => (String::new(), ""),
    }
}

/// What the token file holds: the token, and who it belongs to as GitHub said
/// when the site was connected.
///
/// Written by a connect and read by every question about the link, so the two
/// sides of this file are one shape. `version` is one and nothing else is
/// accepted: a file a future version wrote could mean anything, and this
/// program would be guessing at which half of it to believe.
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize)]
pub struct Account {
    #[serde(default)]
    pub version: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub login: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// When a connect last wrote this, in the shape a `time.Time` marshals to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

fn is_zero(value: &i64) -> bool {
    *value == 0
}

/// The saved account, or nothing when the file is not there.
///
/// A file that is there and cannot be read is an error, as it is on the Go side:
/// an author who edited it by hand asked for a project with no token, which the
/// questions about the link answer by reporting no token -- but a connect is
/// about to overwrite that file, and overwriting something unreadable is how an
/// author loses what they meant to keep.
pub fn read_account(root: &Path) -> Result<Account, std::io::Error> {
    let path = root.join(TOKEN_FILE);
    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Account::default()),
        Err(err) => return Err(err),
    };
    serde_json::from_slice(&data).map_err(|err| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("git: {TOKEN_FILE}: {err}"),
        )
    })
}

/// Saves the account through a temporary file, so an interrupted write cannot
/// leave half a token behind.
///
/// The folder is readable by its owner alone, and so is the file: this is a
/// credential, and a repository Kite creates ignores the folder it lives in so
/// that a `git add -A` cannot carry it anywhere.
pub fn write_account(root: &Path, account: &Account) -> std::io::Result<()> {
    let account = Account {
        version: 1,
        ..account.clone()
    };
    let mut body = serde_json::to_vec_pretty(&account)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    body.push(b'\n');

    let path = root.join(TOKEN_FILE);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        set_mode(dir, 0o700);
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &body)?;
    set_mode(&tmp, 0o600);
    if let Err(err) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// A file's permissions, which only a unix has any of: Windows decides who may
/// read a file from the folder it is in, and there is nothing here to set.
fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// Takes the saved token away, for the command that has a person behind it.
///
pub fn forget_file(root: &Path) -> std::io::Result<()> {
    remove(root)
}

/// Takes the saved token away. One that is not there is already what was asked
/// for.
fn remove(root: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(root.join(TOKEN_FILE)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// `owner/name` of the repository a remote's address is, when it is on the
/// host this project pushes to.
///
/// An address on GitHub itself is read by [`github_repo`], whatever the host is
/// configured as: a project cloned from GitHub keeps naming its repository even
/// where a test has pointed the pushes elsewhere. Everything else is read
/// against the configured host, which is how a test's own remote names one.
pub(super) fn repo_of(remote: &str, host: &str) -> Option<String> {
    if let Some(repo) = github_repo(remote) {
        return Some(repo);
    }
    if host == HOST {
        return None;
    }
    let rest = remote.strip_prefix(&format!("{}/", host.trim_end_matches('/')))?;
    parse_repo(rest, host)
}

/// `owner/name` read out of what an author typed: the name itself, or any
/// address git accepts for the repository on `host`.
pub(super) fn parse_repo(asked: &str, host: &str) -> Option<String> {
    let asked = asked.trim();
    let repo = match github_repo(asked) {
        Some(repo) => repo,
        None => {
            let prefix = format!("{}/", host.trim_end_matches('/'));
            let rest = asked.strip_prefix(&prefix).unwrap_or(asked);
            let rest = rest.trim_matches('/');
            rest.strip_suffix(".git").unwrap_or(rest).to_owned()
        }
    };
    let (owner, name) = repo.split_once('/')?;
    if !valid_owner(owner) || !valid_name(name) {
        return None;
    }
    Some(format!("{owner}/{name}"))
}

/// A GitHub account name, as GitHub itself spells one.
///
/// The shapes are checked here rather than trusted to the API: a name that
/// could not exist is refused before a network is asked about it, and before a
/// remote URL is built out of it.
fn valid_owner(owner: &str) -> bool {
    let bytes = owner.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 39
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `owner/name` of the repository a remote's address is, when it is on GitHub.
///
/// The ssh and https forms are both what `git clone` hands people, and
/// `ssh.github.com` is GitHub's ssh on port 443, for networks that block 22.
fn github_repo(remote: &str) -> Option<String> {
    let path = match remote.strip_prefix("git@github.com:") {
        Some(rest) => rest.to_owned(),
        None => {
            // `scheme://[user@]host[:port]/path`, read by hand rather than with
            // a URL crate: the addresses git produces are this shape, and the
            // only question here is which host is named.
            let (_, rest) = remote.split_once("://")?;
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host);
            let host = match host.split_once(':') {
                Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
                _ => host,
            };
            // Go lowercases nothing here; the comparison does, so that a remote
            // typed with capitals still names its repository.
            if !host.eq_ignore_ascii_case("github.com")
                && !host.eq_ignore_ascii_case("ssh.github.com")
            {
                return None;
            }
            format!("/{path}")
        }
    };
    let path = percent_decoded(path.trim_matches('/'));
    let path = path.strip_suffix(".git").unwrap_or(&path);
    let (owner, name) = path.split_once('/')?;
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    Some(format!("{owner}/{name}"))
}

/// What `%XX` in a path stands for: the path Go reads out of a URL is the
/// decoded one, and an escaped name would otherwise be reported escaped.
fn percent_decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// GitHub's form for a fine-grained token, filled in with what connecting
/// needs: pushing, the workflow files and Pages, for a year. The repository
/// itself is chosen on the form.
pub(super) fn new_token_url(repo: &str) -> String {
    let repo = repo.trim();
    let mut query = vec![
        ("contents", "write".to_owned()),
        (
            "description",
            "Lets Kite push this site and turn on GitHub Pages".to_owned(),
        ),
        ("expires_in", "365".to_owned()),
        // Trimmed, since a site with no repository yet names nothing after
        // "Kite" -- a trailing space would become a `+` in the address.
        ("name", format!("Kite {repo}").trim().to_owned()),
        ("pages", "write".to_owned()),
    ];
    if let Some((owner, _)) = repo.split_once('/') {
        query.push(("target_name", owner.to_owned()));
    }
    query.push(("workflows", "write".to_owned()));
    // Sorted by key, which is what Go's url.Values.Encode does; the order is
    // part of the address a browser opens.
    query.sort_by(|a, b| a.0.cmp(b.0));

    let mut out = String::from("https://github.com/settings/personal-access-tokens/new?");
    for (i, (key, value)) in query.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        out.push_str(key);
        out.push('=');
        out.push_str(&query_escape(value));
    }
    out
}

/// Go's `url.QueryEscape`: a space is `+`, and only an unreserved character
/// stands for itself.
fn query_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_is_read_out_of_every_address_git_hands_people() {
        for (remote, want) in [
            ("https://github.com/kite-plus/site.git", "kite-plus/site"),
            ("https://github.com/kite-plus/site", "kite-plus/site"),
            ("git@github.com:kite-plus/site.git", "kite-plus/site"),
            ("ssh://git@github.com/kite-plus/site.git", "kite-plus/site"),
            (
                "ssh://git@ssh.github.com:443/kite-plus/site",
                "kite-plus/site",
            ),
            ("https://github.com/kite-plus/site/", "kite-plus/site"),
            (
                "https://user:pass@github.com/kite-plus/site.git",
                "kite-plus/site",
            ),
            ("https://github.com:443/kite-plus/site", "kite-plus/site"),
        ] {
            assert_eq!(
                github_repo(remote).as_deref(),
                Some(want),
                "{remote} should name a repository"
            );
        }
    }

    #[test]
    fn an_address_that_is_not_on_github_names_nothing() {
        for remote in [
            "https://gitlab.com/kite-plus/site.git",
            "git@gitlab.com:kite-plus/site.git",
            "/srv/git/site.git",
            "https://github.com/kite-plus",
            "https://github.com/kite-plus/site/sub",
            "",
        ] {
            assert_eq!(github_repo(remote), None, "{remote} should name nothing");
        }
    }

    #[test]
    fn the_form_opens_on_the_permissions_connecting_needs() {
        let url = new_token_url("kite-plus/site");
        assert!(
            url.starts_with("https://github.com/settings/personal-access-tokens/new?"),
            "{url}"
        );
        // Sorted by key, as a browser would show them.
        let query = url.split_once('?').unwrap().1;
        let keys: Vec<&str> = query
            .split('&')
            .map(|pair| pair.split_once('=').unwrap().0)
            .collect();
        assert_eq!(
            keys,
            vec![
                "contents",
                "description",
                "expires_in",
                "name",
                "pages",
                "target_name",
                "workflows"
            ]
        );
        assert!(query.contains("name=Kite+kite-plus%2Fsite"), "{query}");
        assert!(query.contains("target_name=kite-plus"), "{query}");
    }

    #[test]
    fn a_project_with_no_repository_still_opens_the_form_unnamed() {
        let url = new_token_url("");
        assert!(url.contains("name=Kite&"), "{url}");
        assert!(!url.contains("target_name="), "{url}");
    }

    #[test]
    fn the_token_file_wins_over_nothing_and_the_environment_over_the_file() {
        let dir = std::env::temp_dir().join(format!("kite-github-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".kite/secrets")).unwrap();
        std::fs::write(
            dir.join(TOKEN_FILE),
            br#"{"version":1,"token":"from-file","login":"ada"}"#,
        )
        .unwrap();
        let vars: std::cell::RefCell<Vec<(&str, &str)>> = std::cell::RefCell::new(Vec::new());
        let env = |key: &str| {
            vars.borrow()
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
                .unwrap_or_default()
        };
        assert_eq!(token(&dir, &env), ("from-file".to_owned(), TOKEN_SAVED));
        assert_eq!(described(&dir, &env).login, "ada");

        // The environment is how a container is given a token, and it is not
        // something this project saved.
        vars.borrow_mut().push((TOKEN_ENV, "  from-env  "));
        assert_eq!(
            token(&dir, &env),
            ("from-env".to_owned(), TOKEN_ENVIRONMENT)
        );
        // The login stays: it belongs to the file, which is still there.
        assert_eq!(described(&dir, &env).login, "ada");
        vars.borrow_mut().clear();

        std::fs::remove_file(dir.join(TOKEN_FILE)).unwrap();
        assert_eq!(token(&dir, &env), (String::new(), ""));
        assert_eq!(described(&dir, &env).login, "");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_repository_is_read_out_of_what_an_author_types() {
        for (asked, want) in [
            ("kite-plus/site", Some("kite-plus/site")),
            (" kite-plus/site/ ", Some("kite-plus/site")),
            ("https://github.com/kite-plus/site", Some("kite-plus/site")),
            (
                "https://github.com/kite-plus/site.git",
                Some("kite-plus/site"),
            ),
            ("git@github.com:kite-plus/site.git", Some("kite-plus/site")),
            (
                "ssh://git@github.com/kite-plus/site",
                Some("kite-plus/site"),
            ),
            ("kite-plus/my.site", Some("kite-plus/my.site")),
            ("kite-plus", None),
            ("kite-plus/site/extra", None),
            ("../site", None),
            ("kite-plus/..", None),
            ("https://gitlab.com/kite-plus/site.git", None),
            ("-kite-plus/site", None),
        ] {
            assert_eq!(
                parse_repo(asked, HOST).as_deref(),
                want,
                "{asked} should be read as {want:?}"
            );
        }
    }

    #[test]
    fn a_remote_on_the_configured_host_names_its_repository_too() {
        // A test pushes to a directory standing in for github.com, and the
        // repository it names there is the one a connect is asked for.
        let host = "file:///tmp/remotes";
        assert_eq!(
            repo_of("file:///tmp/remotes/octocat/site.git", host).as_deref(),
            Some("octocat/site")
        );
        // An address on GitHub itself is read whatever the host says: a
        // project cloned from GitHub keeps naming its repository.
        assert_eq!(
            repo_of("https://github.com/octocat/site.git", host).as_deref(),
            Some("octocat/site")
        );
        assert_eq!(
            repo_of("file:///tmp/elsewhere/octocat/site.git", host),
            None
        );
    }
}
