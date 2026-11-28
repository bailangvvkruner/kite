//! GitHub's API, as far as connecting needs it.
//!
//! Four questions, one request each: who the token belongs to, whether it can
//! see the repository, whether the repository is empty, and whether Pages is
//! on. Every answer is either the fact or a [Problem] a person can act on.
//!
//! The codes are the Go side's, because a client switches on them: `github_token`
//! for a token GitHub would not take, `github_repo` for a repository it cannot
//! see, `github_unreachable` for a network that did not answer, and `github_pages`
//! for Pages a plan does not include. Only the last one is a warning rather than
//! a refusal -- a site can still be pushed, and Pages turned on by hand.

use std::io::Read as _;
use std::time::Duration;

use serde::Deserialize;

use super::Problem;

/// Where GitHub's API is, when nothing says otherwise.
pub const API: &str = "https://api.github.com";

/// How long one request may take. A request that never answers is a button
/// that never finishes, which is worse than a refusal.
const TIMEOUT: Duration = Duration::from_secs(20);

/// How much of an answer is read. Every one of these is a few hundred bytes;
/// the limit is what stops an address that answers with something else from
/// being a way to spend this server's memory.
const LIMIT: u64 = 1 << 20;

/// The account a token belongs to.
#[derive(Debug, Default, Deserialize)]
pub struct User {
    pub login: String,
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: Option<String>,
}

/// A GitHub Pages site, as the API describes one.
#[derive(Debug, Default, Deserialize)]
struct Pages {
    #[serde(default)]
    build_type: String,
    #[serde(default)]
    html_url: String,
}

/// GitHub's API, asked on behalf of one token.
pub struct Client {
    api: String,
    token: String,
}

impl Client {
    /// `api` is where the API is, empty for GitHub's own.
    pub fn new(api: &str, token: &str) -> Self {
        let api = if api.is_empty() { API } else { api };
        Self {
            api: api.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
        }
    }

    /// Who the token belongs to.
    pub fn user(&self) -> Result<User, Problem> {
        let answer = self.call("GET", "/user", None)?;
        if answer.status != 200 {
            return Err(refused(answer.status, &answer.said));
        }
        serde_json::from_slice(&answer.body).map_err(|err| {
            Problem::new(
                "github_unreachable",
                format!("GitHub's answer about the token could not be read: {err}"),
            )
        })
    }

    /// Whether the token can see the repository at all.
    pub fn visible(&self, repo: &str) -> Result<(), Problem> {
        let answer = self.call("GET", &format!("/repos/{repo}"), None)?;
        match answer.status {
            200 => Ok(()),
            404 => Err(Problem::fixing(
                "github_repo",
                format!("the token cannot see {repo}"),
                "check that the repository exists and that the token was given access to it",
            )),
            status => Err(refused(status, &answer.said)),
        }
    }

    /// Whether the repository has no commits yet, which GitHub answers by
    /// refusing to list them.
    pub fn empty(&self, repo: &str) -> Result<bool, Problem> {
        let answer = self.call("GET", &format!("/repos/{repo}/commits?per_page=1"), None)?;
        match answer.status {
            409 => Ok(true),
            200 => Ok(false),
            status => Err(refused(status, &answer.said)),
        }
    }

    /// Turns Pages on with GitHub Actions as its source, or moves it there, and
    /// answers where the site will be served. A refusal is returned as one: the
    /// caller decides that it is a warning rather than a reason to stop.
    pub fn pages(&self, repo: &str) -> Result<Result<String, Problem>, Problem> {
        let path = format!("/repos/{repo}/pages");
        let mut answer = self.call("GET", &path, None)?;
        let asked = match answer.status {
            // Pages has never been on for this repository.
            404 => Some(("POST", r#"{"build_type":"workflow"}"#)),
            // On, but built from a branch: the workflow this connect writes is
            // the source now, or the run it starts builds nothing.
            200 if build_type(&answer.body) != "workflow" => {
                Some(("PUT", r#"{"build_type":"workflow"}"#))
            }
            _ => None,
        };
        if let Some((method, body)) = asked {
            answer = self.call(method, &path, Some(body))?;
            // A switch answers with nothing, so what Pages now says is asked
            // again rather than assumed from a 2xx.
            if method == "PUT" && answer.status < 300 {
                answer = self.call("GET", &path, None)?;
            }
        }
        if answer.status >= 300 {
            let mut fix = "turn it on under Settings -> Pages -> Source -> GitHub Actions";
            if answer.status == 403 || answer.status == 404 {
                fix = "give the token Pages: read and write, or turn it on under Settings -> \
                       Pages -> Source -> GitHub Actions";
            }
            return Ok(Err(Problem::fixing(
                "github_pages",
                format!("GitHub did not turn Pages on: {}", answer.said),
                fix,
            )));
        }
        Ok(Ok(pages_url(&answer.body)))
    }

    /// One request, and all three of what it did.
    fn call(&self, method: &str, path: &str, body: Option<&str>) -> Result<Answer, Problem> {
        let mut asked = ureq::request(method, &format!("{}{path}", self.api))
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28")
            .set("Authorization", &format!("Bearer {}", self.token))
            .timeout(TIMEOUT);
        if body.is_some() {
            asked = asked.set("Content-Type", "application/json");
        }
        let sent = match body {
            Some(json) => asked.send_string(json),
            None => asked.call(),
        };
        // A status that is not a success arrives as an error carrying the
        // response, and its body is where GitHub says why.
        let response = match sent {
            Ok(response) => response,
            Err(ureq::Error::Status(_, response)) => response,
            Err(err) => {
                return Err(Problem::fixing(
                    "github_unreachable",
                    format!("GitHub could not be reached: {err}"),
                    "check that this machine can reach api.github.com",
                ));
            }
        };
        let status = response.status();
        let mut body = Vec::new();
        let read = response.into_reader().take(LIMIT).read_to_end(&mut body);
        if let Err(err) = read {
            return Err(Problem::new(
                "github_unreachable",
                format!("GitHub's answer could not be read: {err}"),
            ));
        }
        // Only a failure's body is read for a message, as the Go side reads it.
        let said = if status >= 300 {
            said(&body, status, response_text(status))
        } else {
            String::new()
        };
        Ok(Answer { status, said, body })
    }
}

/// One answer, kept whole: a caller reads the status, what GitHub said, and the
/// body, and asks for nothing twice.
struct Answer {
    status: u16,
    said: String,
    body: Vec<u8>,
}

/// GitHub's own message for a failure, or its status line when it gave none.
fn said(body: &[u8], status: u16, reason: &str) -> String {
    #[derive(Default, Deserialize)]
    struct Sad {
        #[serde(default)]
        message: String,
    }
    let parsed: Sad = serde_json::from_slice(body).unwrap_or_default();
    if parsed.message.is_empty() {
        format!("{status} {reason}")
    } else {
        parsed.message
    }
}

/// The reason half of a status line, which is only reported when GitHub's own
/// message is missing.
fn response_text(status: u16) -> &'static str {
    match status {
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        _ => "Error",
    }
}

/// What an answer of GitHub's that is neither a success nor one a step expects
/// stands for.
fn refused(status: u16, said: &str) -> Problem {
    if status == 401 {
        return Problem::fixing(
            "github_token",
            format!("GitHub refused the token: {said}"),
            "make a new fine-grained token and connect again",
        );
    }
    Problem::fixing(
        "github_unreachable",
        format!("GitHub answered {status}: {said}"),
        "try again in a moment",
    )
}

/// The build type Pages says it uses, and nothing when it did not say.
fn build_type(body: &[u8]) -> String {
    serde_json::from_slice::<Pages>(body)
        .map(|pages| pages.build_type)
        .unwrap_or_default()
}

/// Where Pages serves the repository, once it is on.
fn pages_url(body: &[u8]) -> String {
    serde_json::from_slice::<Pages>(body)
        .map(|pages| pages.html_url)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_token_and_an_unreachable_api_are_told_apart() {
        // The two are the same 401-shaped event to a client only if they share
        // a code, and one of them is something the author can fix in a minute.
        assert_eq!(refused(401, "Bad credentials").code, "github_token");
        assert_eq!(refused(500, "Server Error").code, "github_unreachable");
    }

    #[test]
    fn a_failure_with_no_message_of_its_own_is_named_by_its_status() {
        assert_eq!(said(b"", 404, response_text(404)), "404 Not Found");
        assert_eq!(
            said(
                br#"{"message":"Git Repository is empty."}"#,
                409,
                "Conflict"
            ),
            "Git Repository is empty."
        );
    }
}
