//! The Kite command line interface.
//!
//! Only `version` exists at this point, and that is deliberate: it is the one
//! command whose output can be diffed against the Go binary on day one, so it
//! is the first thing the two implementations are held to.

use clap::{CommandFactory, Parser, Subcommand};

mod version;

#[derive(Debug, Parser)]
#[command(
    name = "kite",
    about = "A modern open-source publishing platform",
    long_about = "Kite manages your content. Where it is deployed is a property of\n\
                  the content, not a different product.",
    disable_version_flag = true,
    disable_help_subcommand = true
)]
struct Cli {
    /// emit machine readable output
    #[arg(short = 'j', long = "json", global = true)]
    json: bool,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Print version information
    Version,
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();

    // No subcommand prints help and succeeds, which is what the Go binary does
    // for a root command that has no Run of its own. clap's default in this
    // situation is a usage error, so the behaviour is written out.
    let Some(cmd) = cli.cmd else {
        let mut out = Cli::command();
        let _ = out.print_help();
        println!();
        return std::process::ExitCode::SUCCESS;
    };

    match cmd {
        Cmd::Version => version::run(cli.json),
    }
}
