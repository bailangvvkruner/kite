//! `kite help`: the help a `--help` flag would have printed, as a command.
//!
//! `kite help` and `kite help build` are what a person types when they do not
//! know where `--help` goes, and `kite help nope` is what a script types by
//! mistake. The behaviour is cobra's, because the Go binary is a cobra program:
//! a known topic prints its help and succeeds, and an unknown one says so on
//! standard error, prints the root help, and still succeeds -- a mistyped help
//! topic is a question, not a failure.
//!
//! What this file does *not* do is reproduce cobra's help template. The wording
//! is clap's, because these are clap's commands; making it cobra's would mean
//! writing a help renderer beside the one clap already has, and any change to
//! either would then have to be found twice. That divergence is written down as
//! D349 in `docs/rust/LLM_HANDOFF.md`, and it is checked rather than ignored:
//! `TestHelpParity` compares the exit codes, the stream each answer goes to,
//! and which topic was answered.

use std::io::Write;
use std::process::ExitCode;

use clap::{Args, CommandFactory};

use crate::Cli;

/// `kite help`: print the help for a command, or for this one.
#[derive(Debug, Args)]
pub struct Help {
    /// the command to describe
    topic: Vec<String>,
}

pub fn run(cmd: Help, _json: bool) -> ExitCode {
    // `-j` changes nothing: help is text, and a script that asked for help in
    // JSON asked for something this command does not have.
    let mut root = Cli::command();
    // clap builds a subcommand's own commands when the subcommand's `Args` is
    // parsed, not when the root is built, so `help theme add` would find a
    // `theme` with nothing under it. `build()` on a clone of each is what the
    // parse path does, and doing it here is what makes the two paths agree.
    root.build();

    if cmd.topic.is_empty() {
        print_or_fail(root.clone());
        return ExitCode::SUCCESS;
    }

    let topic = cmd.topic.join(" ");
    // A topic is the command's name, then its subcommand's: `help theme add`
    // is as valid as `help theme`.
    let Some(mut found) = find(&mut root, &cmd.topic) else {
        // The sentence and the help go to stderr together: Go writes both to
        // one stream, and a script reading stdout for the answer it asked for
        // would otherwise be handed a document it did not ask for.
        let mut err = std::io::stderr();
        let _ = writeln!(err, "Unknown help topic [`{topic}`]");
        let _ = root.write_long_help(&mut err);
        let _ = writeln!(err);
        return ExitCode::SUCCESS;
    };

    let _ = found.print_help();
    ExitCode::SUCCESS
}

/// The command a topic names, if it names one.
fn find(root: &mut clap::Command, topic: &[String]) -> Option<clap::Command> {
    let mut found = root.clone();
    found.build();
    for name in topic {
        let next = found.find_subcommand_mut(name)?.clone();
        found = next;
        found.build();
    }
    Some(found)
}

fn print_or_fail(cmd: clap::Command) {
    let mut cmd = cmd;
    let _ = cmd.print_help();
}
