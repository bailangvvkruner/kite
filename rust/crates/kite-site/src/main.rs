//! `kite-site` — a project, as text.
//!
//! This is a development tool, not a product: nothing the Go binary does calls
//! it. It exists so that a slice of the read model can be compared against the
//! Go implementation byte for byte before any of it is put behind
//! `--impl=rust`.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "kite-site", about = "Read a Kite project and print it")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the resolvable configuration of the project at ROOT.
    Config {
        /// The project root, the directory holding kite.yaml.
        root: PathBuf,
    },
    /// Print every content item the project at ROOT has.
    Items {
        /// The project root, the directory holding kite.yaml.
        root: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Items { root } => match kite_site::config::load(&root) {
            Ok(config) => {
                print!("{}", kite_site::items::render(&root, &config));
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Command::Config { root } => match kite_site::config::load(&root) {
            Ok(config) => {
                print!("{}", kite_site::dump::render(&config));
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
    }
}
