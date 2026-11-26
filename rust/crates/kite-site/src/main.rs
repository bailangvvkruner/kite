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
    /// Read the bodies given on stdin as a JSON array of strings, and print
    /// what a list shows of each, one JSON object a line.
    Skim,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Skim => match skim_stdin() {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("kite-site skim: {err}");
                ExitCode::FAILURE
            }
        },
        Command::Items { root } => match kite_site::config::load(&root) {
            Ok(config) => match kite_site::items::render(&root, &config) {
                Ok(text) => {
                    print!("{text}");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("kite-site items: {err}");
                    ExitCode::FAILURE
                }
            },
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

/// Reads the bodies from stdin, and prints what a list shows of each.
fn skim_stdin() -> Result<String, Box<dyn std::error::Error>> {
    let mut input = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)?;
    let bodies: Vec<String> = serde_json::from_str(&input)?;
    let mut out = String::new();
    for body in &bodies {
        let skim = kite_site::skim::skim(body);
        let line = serde_json::json!({
            "excerpt": skim.excerpt,
            "words": skim.words,
            "cjk": skim.cjk,
            "images": skim.images,
        });
        out.push_str(&serde_json::to_string(&line)?);
        out.push('\n');
    }
    Ok(out)
}
