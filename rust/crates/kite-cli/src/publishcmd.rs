//! `kite publish`: commit content, and push it when asked to.
//!
//! This is the command line's face on what the studio has asked
//! `POST /api/v1/publish` for since S28. Nothing is decided here that the API
//! does not already decide: the plan, the refusal sentences and the words
//! spoken after a publish all come from the same module, so an author who
//! publishes from a terminal and one who publishes from the panel get the same
//! answer to the same repository.
//!
//! What this file owns is only the shape a person reads: a plan printed, the
//! warnings separated from the problems, and the hash shortened to the eight
//! characters a terminal can afford.

use std::path::Path;

use clap::Args;

use crate::project;
use crate::publish::{
    Applied, Outcome, Payload, Plan, RemoteChange, Request, apply, look, push_committed, repository,
};

/// `kite publish`: commit content, and push it when asked to.
#[derive(Debug, Args)]
pub struct Publish {
    /// what to publish, project relative
    ///
    /// Commits exactly the paths given and nothing else: what you have staged
    /// stays staged, and every other change stays where it is.
    paths: Vec<String>,

    /// commit message
    #[arg(short = 'm', long)]
    message: Option<String>,

    /// push the commit to the remote
    #[arg(long)]
    push: bool,

    /// when the remote has moved on without touching this commit, put it on top
    /// and push
    #[arg(long)]
    rebase: bool,

    /// report what would happen and stop
    #[arg(long = "dry-run")]
    dry_run: bool,

    /// go ahead despite warnings
    #[arg(long)]
    force: bool,

    /// publish everything uncommitted that Kite manages
    #[arg(long)]
    all: bool,

    /// commit without running the repository's commit hooks
    #[arg(long = "no-verify")]
    no_verify: bool,
}

pub fn run(cmd: Publish, json: bool) -> std::process::ExitCode {
    match publish(&cmd, json) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(Stop(reason)) => {
            eprintln!("kite: {reason}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Why a publish stopped: one sentence a shell can read.
///
/// A publish that stops after printing its plan has already explained itself --
/// the plan is the explanation -- so the sentence carried here is the one line
/// the Go side also writes, and it is printed once.
struct Stop(String);

fn publish(cmd: &Publish, json: bool) -> Result<(), Stop> {
    let root = project::open_root().map_err(|err| Stop(format!("{err:#}")))?;
    let project = project::Project::open(&root).map_err(|err| Stop(format!("{err:#}")))?;

    // A project that publishes by something other than a repository: the same
    // refusal the API gives, because a CLI that decided otherwise would be a
    // second opinion about what this project is.
    if !matches!(project.config.publish.publisher.as_str(), "" | "git") {
        return Err(Stop(
            "publish: this project has no publisher configured".to_owned(),
        ));
    }

    let mut paths = cmd.paths.clone();
    if cmd.all {
        // The paths are the ones the panel would show, so that `--all` and the
        // panel's "Publish" button cannot mean different things.
        paths.extend(repository(&root).dirty);
    }
    if paths.is_empty() {
        if !cmd.push {
            return Err(Stop(
                "publish: name what to publish, pass --all, or pass --push to push what is \
                 committed"
                    .to_owned(),
            ));
        }
        return push_committed_now(&root, cmd.rebase, json);
    }

    let req = Request {
        paths,
        message: cmd.message.clone().unwrap_or_default(),
        push: cmd.push,
        force: cmd.force,
        skip_hooks: cmd.no_verify,
    };
    let plan = look(&root, &project.config.publish.message, &req);

    if json && cmd.dry_run {
        return write_json(&plan);
    }
    if !json {
        describe(&plan);
    }

    if !plan.problems.is_empty() {
        return Err(Stop("publish: refused".to_owned()));
    }
    if cmd.dry_run {
        return Ok(());
    }
    if !plan.warnings.is_empty() && !cmd.force {
        return Err(Stop(
            "publish: pass --force to go ahead despite the warnings above".to_owned(),
        ));
    }

    let (mut result, failure) = match apply(&root, &plan) {
        Applied::Done(done) => (done, None),
        Applied::Stopped(problem, done) => match done {
            Some(done) => (done, Some(problem)),
            None => {
                if !json {
                    describe_plan(&plan);
                }
                return Err(Stop(problem.detail));
            }
        },
    };

    // Asked for up front, a push refused only because the remote moved on
    // elsewhere is a step rather than a stop: the commit stands, and it can be
    // replayed on top of what arrived.
    if cmd.rebase
        && failure.is_some()
        && result.remote.as_ref().is_some_and(|remote| remote.rebase)
        && let Outcome::Done(replayed) = push_committed(&root, true)
    {
        result = replayed;
    }

    // A push can fail after its commit succeeded, so what did happen is said
    // before the failure that followed it.
    if json {
        if let Some(problem) = failure.as_ref() {
            let _ = write_json(&result);
            return Err(Stop(problem.detail.clone()));
        }
        report(&result, json);
        return write_json(&result);
    }
    report(&result, json);
    match failure {
        None => Ok(()),
        Some(_) => Err(Stop("publish: committed, but not pushed".to_owned())),
    }
}

/// Pushes what is already committed, for a publish whose push did not go
/// through: publishing the same paths again finds nothing to commit.
fn push_committed_now(root: &Path, rebase: bool, json: bool) -> Result<(), Stop> {
    match push_committed(root, rebase) {
        Outcome::Done(done) => {
            if json {
                return write_json(&done);
            }
            pushed_word(&done);
            Ok(())
        }
        Outcome::Stopped(stopper, done) => {
            if json {
                if let Some(done) = done.as_ref() {
                    let _ = write_json(done);
                }
                return Err(Stop(stopper.detail().to_owned()));
            }
            if let Some(done) = done.as_ref() {
                pushed_word(done);
                return Err(Stop("publish: not pushed".to_owned()));
            }
            Err(Stop(stopper.detail().to_owned()))
        }
    }
}

/// What a push that carried nothing to commit says.
fn pushed_word(done: &Payload) {
    if !done.pushed {
        return;
    }
    let how = match done.rebased {
        true => ", on top of the remote's new commits",
        false => "",
    };
    println!("\n  pushed {}{how}", short(&done.commit));
    if let Some(remote) = done.remote.as_ref() {
        describe_remote(remote);
    }
}

/// The plan, printed once, when a publish stopped before it could say anything
/// else about itself.
fn describe_plan(plan: &Plan) {
    let paths = plan.carried();
    for path in paths {
        println!("  {path}");
    }
    if !paths.is_empty() {
        println!("\n  {:?} on {}", plan.message, plan.branch);
    }
    for problem in &plan.problems {
        println!("\n  {}", problem.detail);
    }
}

/// Prints a plan the way a person reads it: what will happen, then what stands
/// in the way.
fn describe(plan: &Plan) {
    let paths = plan.carried();
    for path in paths {
        println!("  {path}");
    }
    if !paths.is_empty() {
        println!("\n  {:?} on {}", plan.message, plan.branch);
        if plan.push {
            println!("  pushing to {}", plan.remote);
        }
    }
    for warning in &plan.warnings {
        println!("\n  warning: {}", warning.detail);
        if !warning.fix.is_empty() {
            println!("           {}", warning.fix);
        }
    }
    for problem in &plan.problems {
        println!("\n  {}", problem.detail);
        if !problem.fix.is_empty() {
            println!("  {}", problem.fix);
        }
    }
}

fn report(result: &Payload, json: bool) {
    if json || result.commit.is_empty() {
        return;
    }
    if result.rebased {
        println!(
            "\n  committed {}, on top of the remote's new commits",
            short(&result.commit)
        );
    } else {
        println!("\n  committed {}", short(&result.commit));
    }
    if result.pushed {
        println!("  pushed");
    }
    if let Some(remote) = result.remote.as_ref() {
        describe_remote(remote);
    }
}

/// Says what a remote that moved on has, and what to do.
fn describe_remote(remote: &RemoteChange) {
    println!(
        "\n  {} has {} commit(s) this branch does not:",
        remote.upstream, remote.behind
    );
    let shown = std::cmp::min(remote.commits.len(), 5);
    for commit in &remote.commits[..shown] {
        println!(
            "    {} {} ({})",
            short(&commit.hash),
            commit.subject,
            commit.author
        );
    }
    let more = remote.behind - shown as i64;
    if more > 0 {
        println!("    and {more} more");
    }

    if remote.rebase {
        println!("\n  none of them change what you published, so your commit can go on top:");
        println!("    kite publish --push --rebase");
        return;
    }
    if let Some(blocked) = remote.blocked.as_ref() {
        println!("\n  {}", blocked.detail);
        if !blocked.fix.is_empty() {
            println!("  {}", blocked.fix);
        }
    }
    if !remote.diff.is_empty() {
        println!("\n{}", remote.diff);
    }
}

/// The first eight characters of a hash, which is what fits in a terminal.
fn short(hash: &str) -> &str {
    &hash[..std::cmp::min(8, hash.len())]
}

fn write_json<T: serde::Serialize>(value: &T) -> Result<(), Stop> {
    match crate::indexcmd::write_json(value) {
        Ok(()) => Ok(()),
        Err(err) => Err(Stop(format!("{err}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn a_hash_is_shortened_to_what_a_terminal_has_room_for() {
        assert_eq!(short("0123456789abcdef"), "01234567");
        // An abbreviated answer stays what it is rather than panicking: git
        // prints `HEAD` itself when a branch has no commit yet.
        assert_eq!(short("abc"), "abc");
        assert_eq!(short(""), "");
    }
}
