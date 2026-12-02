//! `kite github`: link the site to a repository on GitHub.
//!
//! Three commands sit on one module: what the link is ([`crate::publish::github`],
//! and its `linking`), making it ([`crate::publish::connect`]), and taking the
//! token away. Nothing here decides anything the studio's publish panel does not
//! already decide -- `GET /api/v1/github` answers the same question with the
//! same `GitHubState` -- so a person linking from a terminal and one linking
//! from the panel cannot end up with two different ideas of what "connected" is.
//!
//! What this file owns is the shape a person reads: the steps a connect took,
//! separated from the warnings, and the address the site will be at once the
//! first deploy finishes.

use std::io::{self, IsTerminal, Read};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use serde::Serialize;

use crate::project;
use crate::publish::Problem;
use crate::publish::connect::{self, Asked, Stopped};
use crate::publish::github;

/// `kite github`: link the site to a repository on GitHub.
#[derive(Debug, Args)]
pub struct GitHub {
    #[command(subcommand)]
    cmd: Option<GitHubCmd>,
}

#[derive(Debug, Subcommand)]
enum GitHubCmd {
    /// Link the site to a repository on GitHub and push it there
    Connect(Connect),

    /// Forget the token kept for GitHub
    Disconnect,
}

pub fn run(cmd: GitHub, json: bool) -> ExitCode {
    match github_cmd(cmd, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Stop(reason)) => {
            eprintln!("kite: {reason}");
            ExitCode::FAILURE
        }
    }
}

struct Stop(String);

fn github_cmd(cmd: GitHub, json: bool) -> Result<(), Stop> {
    let root = project::open_root().map_err(|err| Stop(format!("{err:#}")))?;
    match cmd.cmd {
        // No subcommand says how the site is linked, which is the question the
        // studio's panel opens on.
        None => describe(&root, json),
        Some(GitHubCmd::Connect(cmd)) => connect(&root, &cmd, json),
        Some(GitHubCmd::Disconnect) => disconnect(&root, json),
    }
}

/// Says how the site is linked: where its token comes from, never the token,
/// and the repository its remote points to.
fn describe(root: &std::path::Path, json: bool) -> Result<(), Stop> {
    let state = github::linking(root, Box::new(github::process));
    if json {
        return write_json(&state);
    }

    match state.token.as_str() {
        github::TOKEN_ENVIRONMENT => println!("token: from {}", github::TOKEN_ENV),
        github::TOKEN_SAVED => println!("token: kept in {}", github::TOKEN_FILE),
        _ => println!("token: none; connect with 'kite github connect owner/name'"),
    }
    if !state.login.is_empty() {
        println!("account: {}", state.login);
    }
    if !state.repo.is_empty() {
        println!("repository: {}, as {}", state.repo, state.remote);
    } else {
        println!("repository: no remote on GitHub");
    }
    if state.token.is_empty() {
        println!("\nmake a token for it at\n  {}", state.new_token_url);
    }
    Ok(())
}

#[derive(Debug, Args)]
struct Connect {
    /// the repository to link, as owner/name
    repo: String,

    /// leave the deploy workflow and GitHub Pages alone, for a site another
    /// host builds
    #[arg(long = "no-pages")]
    no_pages: bool,

    /// read the token from standard input
    #[arg(long)]
    stdin: bool,
}

fn connect(root: &std::path::Path, cmd: &Connect, json: bool) -> Result<(), Stop> {
    // The token comes from the environment when it is there, and is asked for
    // otherwise: a container has no terminal to type into, and a token typed
    // into one is a token on screen.
    let mut token = String::new();
    if std::env::var(github::TOKEN_ENV)
        .unwrap_or_default()
        .is_empty()
    {
        token = read_token(cmd.stdin)?;
    }

    let options = connect::Options::from_process();
    let asked = Asked {
        repo: cmd.repo.clone(),
        token,
        pages: !cmd.no_pages,
    };
    let state = connect::link(root, &options, &asked).map_err(|err| match err {
        // What it would have had to refuse, it refuses before changing
        // anything, and the refusal says what to do about it.
        Stopped::Refused(problem) => Stop(explain(&problem)),
        Stopped::Failed(err) => Stop(format!("{err:#}")),
    })?;

    if json {
        let _ = json;
        return write_json(&state);
    }
    for step in &state.done {
        println!("{}", step_sentence(step));
    }
    for warning in &state.warnings {
        println!("warning: {}", warning.detail);
        if !warning.fix.is_empty() {
            println!("         {}", warning.fix);
        }
    }
    if !state.pages_url.is_empty() {
        println!(
            "\nonce the first deploy finishes, the site is at {}",
            state.pages_url
        );
    }
    Ok(())
}

fn disconnect(root: &std::path::Path, json: bool) -> Result<(), Stop> {
    github::forget_file(root).map_err(|err| Stop(format!("{err}")))?;

    // The state is read back after the file is gone, as Go's
    // `DisconnectGitHub` does: a token that came from the environment is still
    // there, and an answer that said `""` would be an answer that contradicted
    // itself.
    let state = github::linking(root, Box::new(github::process));
    if json {
        return write_json(&state);
    }

    if state.token == github::TOKEN_ENVIRONMENT {
        println!(
            "the token in {} is still used; take it out of the environment",
            github::TOKEN_ENV
        );
        return Ok(());
    }
    println!("the token is forgotten");
    Ok(())
}

/// What each step of a connect did, in the words the studio's panel uses.
fn step_sentence(step: &str) -> &'static str {
    match step {
        "init" => "started a git repository",
        "remote" => "added origin",
        "workflow" => "wrote the deploy workflow",
        "commit" => "committed the site",
        "push" => "pushed it to GitHub",
        "pages" => "turned GitHub Pages on, building with GitHub Actions",
        _ => "did something this binary does not name",
    }
}

/// A problem's detail and, when it has one, what to do about it.
fn explain(problem: &Problem) -> String {
    if problem.fix.is_empty() {
        problem.detail.clone()
    } else {
        format!("{}\n  {}", problem.detail, problem.fix)
    }
}

/// Asks for the token without echoing it, or reads it from a pipe.
fn read_token(stdin: bool) -> Result<String, Stop> {
    if stdin || !io::stdin().is_terminal() {
        let mut data = String::new();
        io::stdin()
            .read_to_string(&mut data)
            .map_err(|err| Stop(format!("could not read the token: {err}")))?;
        return Ok(data.trim().to_owned());
    }

    print!("token: ");
    // The token never reaches the terminal, so it cannot be left on screen.
    let typed = crate::authcmd::echo_off_read()
        .map_err(|err| Stop(format!("could not read the token: {err}")))?;
    println!();
    Ok(typed.trim().to_owned())
}

fn write_json<T: Serialize>(value: &T) -> Result<(), Stop> {
    crate::indexcmd::write_json(value).map_err(|err| Stop(format!("{err:#}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publish::Problem;

    #[test]
    fn a_problem_with_a_fix_says_both() {
        let problem = Problem::fixing("not_github", "no remote on GitHub", "run connect");
        assert_eq!(explain(&problem), "no remote on GitHub\n  run connect");
    }

    #[test]
    fn a_problem_without_a_fix_says_what_happened() {
        let problem = Problem::new("not_github", "no remote on GitHub");
        assert_eq!(explain(&problem), "no remote on GitHub");
    }

    #[test]
    fn every_step_a_connect_reports_has_a_sentence() {
        // The six steps the studio's panel names, and no seventh.
        for step in ["init", "remote", "workflow", "commit", "push", "pages"] {
            assert_ne!(
                step_sentence(step),
                "did something this binary does not name",
                "{step} has no sentence"
            );
        }
    }
}
