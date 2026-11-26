//! A development tool, not a product surface: `kite-index` exists so that the
//! Rust read model can be compared against the Go one. The product binary is
//! `kite`; this one is allowed to be small.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "kite-index", version, about = "Inspect a kite read model")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the read model as text, in the form both implementations produce.
    Dump {
        /// Path to the database, usually .kite/cache/index.db.
        db: PathBuf,
    },

    /// Say which remembered files the read model no longer describes.
    Verify {
        /// Site root, the directory that holds `content/`.
        root: PathBuf,
    },

    /// Bring a site's read model into agreement with its files.
    Write {
        /// Site root, the directory that holds `content/`.
        root: PathBuf,

        /// Discard every row and index from scratch, which must produce the
        /// same database as an incremental pass.
        #[arg(long)]
        rebuild: bool,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kite-index: {err:#}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.command {
        Command::Dump { db } => {
            let index = kite_index::Index::open(&db).await?;
            let mut out = String::new();
            kite_index::dump::render(&index, &mut out).await?;
            print!("{out}");
        }
        Command::Verify { root } => {
            let index = kite_index::Index::open(root.join(".kite/cache/index.db")).await?;
            let mut out = String::new();
            kite_index::verify::render(&index, &root, &mut out).await?;
            print!("{out}");
        }
        Command::Write { root, rebuild } => {
            let config = kite_site::config::load(&root)?;
            let kinds = kite_site::types::kinds(&config)?;
            let writer = kite_index::write::Writer::open(&root).await?;
            let (stats, problems) = if rebuild {
                writer.rebuild(&kinds).await?
            } else {
                writer.reconcile(&kinds).await?
            };
            println!(
                "indexed {} file(s), {} skipped, {} removed, {} problem(s)",
                stats.indexed, stats.skipped, stats.removed, stats.problems
            );
            for problem in &problems {
                println!("  {}: {}", problem.path, problem.reason);
            }
        }
    }
    Ok(())
}
