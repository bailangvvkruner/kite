//! `kite-index dump <db>` prints the read model as text.
//!
//! A development tool, not a product command: it exists so the Go writer and a
//! Rust reader can be diffed, and its output is not a contract anyone may depend
//! on. Exit codes follow the usual convention anyway (0 ok, 2 usage, 1 failure)
//! because scripts are the ones that call it.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, path] if cmd == "dump" => match dump(path).await {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("kite-index: {err}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: kite-index dump <db>");
            ExitCode::from(2)
        }
    }
}

async fn dump(path: &str) -> kite_index::Result<String> {
    let conn = kite_index::open(path).await?;
    kite_index::dump::render(&conn).await
}
