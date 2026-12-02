//! `kite completion`: the script a shell needs to complete these commands.
//!
//! The script is generated from the parser, not written beside it: a completion
//! that offered a flag clap would refuse is worse than no completion at all, and
//! the only way to keep the two in step is for one to produce the other.
//!
//! What is *not* reproduced is cobra's script. The Go side emits cobra's
//! four-hundred-line bash completion; this emits clap's, which completes the
//! same commands and flags in a different spelling. That is D349, the same
//! decision that covers the help text: a renderer is the framework's, and
//! reproducing a second framework's renderer would be writing a shell-script
//! generator to disagree with the one that already fits the parser.
//!
//! The *behaviour* is cobra's, and that is what this file is careful about. A
//! shell name is an argument here rather than a subcommand, because the Go
//! side's answers are: no shell named prints the list and succeeds, and a shell
//! this build cannot write for prints the same list and succeeds too. A
//! subcommand would have made the second answer an error with a usage dump,
//! which is a different contract from the one scripts have.

use std::process::ExitCode;

use clap::{Args, CommandFactory};
use clap_complete::{Shell, generate};

use crate::Cli;

/// `kite completion`: generate the autocompletion script for a shell.
#[derive(Debug, Args)]
#[command(after_help = "Shells:\n  bash, zsh, fish, powershell")]
pub struct Completion {
    /// the shell to write a script for: bash, zsh, fish or powershell
    shell: Option<String>,
}

pub fn run(cmd: Completion, _json: bool) -> ExitCode {
    // `-j` is ignored: a completion script is a shell program, and there is no
    // other spelling of one.
    let shell = cmd.shell.as_deref().map(shell_for);

    let Some(shell) = shell.flatten() else {
        // No shell named, or one this build cannot write for: both print the
        // list and both succeed. A shell it cannot write for is a question
        // about which ones it can, not a failure.
        let mut root = Cli::command();
        if let Some(at) = root.find_subcommand_mut("completion") {
            let _ = at.print_help();
        }
        return ExitCode::SUCCESS;
    };

    let mut root = Cli::command();
    // The binary's own name, not the path it was run from: a completion script
    // names the command a shell is completing, and a path with a folder in it
    // completes a command nobody can type.
    let name = root.get_name().to_owned();
    generate(shell, &mut root, name, &mut std::io::stdout());
    ExitCode::SUCCESS
}

/// The generator's shell for a name, or nothing when this build has none.
///
/// The four are the ones the Go side writes for; a fifth that a version of the
/// generator grows is not offered until somebody decides it should be.
fn shell_for(name: &str) -> Option<Shell> {
    match name {
        "bash" => Some(Shell::Bash),
        "zsh" => Some(Shell::Zsh),
        "fish" => Some(Shell::Fish),
        "powershell" | "pwsh" => Some(Shell::PowerShell),
        _ => None,
    }
}
