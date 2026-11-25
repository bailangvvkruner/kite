//! The link between this project and GitHub, as far as it lives on this
//! computer.
//!
//! The studio's publish panel opens on this question: is this site connected,
//! to which repository, and with a token from where. Answering it costs no
//! network -- the token is a file or a variable, the repository is what the
//! remote says -- which is the point: a panel that needs GitHub up before it can
//! say anything shows a spinner where an answer exists.
//!
//! What a *connect* does is the other half and is not here: it creates a
//! repository, turns Pages on and pushes, all of which are answers only GitHub
//! can give. Until that is ported this module answers the two questions that
//! can be answered without asking anyone.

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
const TOKEN_FILE: &str = ".kite/secrets/github.json";

/// Supplies the token instead, for a container or CI, and wins over the file.
const TOKEN_ENV: &str = "KITE_GITHUB_TOKEN";

/// As `GitHubState.Token` says it: the environment wins, then the file.
const TOKEN_SAVED: &str = "saved";
const TOKEN_ENVIRONMENT: &str = "environment";

/// `GET /api/v1/github`.
pub async fn linked(state: &State) -> Response {
    let project = state.project().await;
    if !published_here(state, &project.config.publish.publisher) {
        return nothing_to_connect();
    }
    answering(&project.root)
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
    answering(&project.root)
}

/// The link as it stands, which both routes answer with.
fn answering(root: &Path) -> Response {
    match api::succeed(&described(root)) {
        Ok(response) => response,
        Err(err) => contents::internal(err.into()),
    }
}

/// A project that publishes nothing through a repository has nothing to link.
fn nothing_to_connect() -> Response {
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
fn published_here(state: &State, publisher: &str) -> bool {
    state.writable && matches!(publisher, "" | "git")
}

/// What is known about the link, worked out from this computer alone.
fn described(root: &Path) -> GitHubState {
    let (_, source) = token(root);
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
    if !remote.is_empty()
        && let Ok(url) = git.looking(&["remote", "get-url", &remote])
        && let Some(repo) = github_repo(&url)
    {
        out.repo = repo;
        out.remote = remote;
    }

    out.new_token_url = new_token_url(&out.repo);
    out
}

/// The token this project pushes with, and where it comes from.
fn token(root: &Path) -> (String, &'static str) {
    if let Ok(value) = std::env::var(TOKEN_ENV) {
        let given = value.trim();
        if !given.is_empty() {
            return (given.to_owned(), TOKEN_ENVIRONMENT);
        }
    }
    match read_account(root) {
        Ok(account) if !account.token.is_empty() => (account.token, TOKEN_SAVED),
        // A file that cannot be read is not a token, and saying "saved" about it
        // would promise a push that cannot authenticate.
        _ => (String::new(), ""),
    }
}

/// What the token file holds. Only two of its fields are asked for here: the
/// rest describe the account to GitHub and are written when a site is
/// connected.
#[derive(Debug, Default, Deserialize)]
struct Account {
    #[serde(default)]
    token: String,
    #[serde(default)]
    login: String,
}

/// The saved account, or nothing when the file is not there.
fn read_account(root: &Path) -> Result<Account, std::io::Error> {
    let path = root.join(TOKEN_FILE);
    match std::fs::read(&path) {
        Ok(data) => Ok(serde_json::from_slice(&data).unwrap_or_default()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Account::default()),
        Err(err) => Err(err),
    }
}

/// Takes the saved token away. One that is not there is already what was asked
/// for.
fn remove(root: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(root.join(TOKEN_FILE)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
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
fn new_token_url(repo: &str) -> String {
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
        assert_eq!(token(&dir), ("from-file".to_owned(), TOKEN_SAVED));
        assert_eq!(described(&dir).login, "ada");

        // The environment is how a container is given a token, and it is not
        // something this project saved.
        unsafe { std::env::set_var(TOKEN_ENV, "  from-env  ") };
        assert_eq!(token(&dir), ("from-env".to_owned(), TOKEN_ENVIRONMENT));
        // The login stays: it belongs to the file, which is still there.
        assert_eq!(described(&dir).login, "ada");
        unsafe { std::env::remove_var(TOKEN_ENV) };

        std::fs::remove_file(dir.join(TOKEN_FILE)).unwrap();
        assert_eq!(token(&dir), (String::new(), ""));
        assert_eq!(described(&dir).login, "");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
