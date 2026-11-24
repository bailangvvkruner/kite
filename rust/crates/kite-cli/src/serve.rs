//! `kite serve`: the admin now, the API next.
//!
//! The flags keep the Go command's names and defaults so that a habit learned
//! against one binary works against the other.

use clap::Args;

#[derive(Debug, Args)]
pub struct Serve {
    /// address to listen on (default 127.0.0.1)
    #[arg(long, default_value = "127.0.0.1")]
    addr: String,

    /// port to listen on, or 0 to pick a free one
    #[arg(short = 'p', long, default_value_t = 1717)]
    port: u16,

    /// stop when the process that started this one is gone
    ///
    /// The migration flag: the Go server runs this binary as a child and hands
    /// it the API. A child that outlives its owner keeps the port and the
    /// project's files, and the next start finds both taken.
    #[arg(long, hide = true)]
    exit_with_stdin: bool,
}

impl Serve {
    pub async fn run(self) -> anyhow::Result<()> {
        if self.exit_with_stdin {
            watch_owner();
        }
        let listener = tokio::net::TcpListener::bind((self.addr.as_str(), self.port)).await?;
        let local = listener.local_addr()?;
        // The project is read before the handshake, not after: a parent that
        // was told "serving" should not then discover this binary cannot open
        // the very project it was started in.
        let state = crate::contents::State::open(&std::env::current_dir()?).await?;
        // One line, and early: whatever starts this from a test or a script has
        // to be able to find the port that was picked.
        println!("serving http://{local}");
        if !crate::web::built() {
            eprintln!("  this build has no admin: (cd web && pnpm build) and rebuild");
        }
        // The admin's files first; everything else is the API or a 404.
        let api = move |method, uri| {
            let state = std::sync::Arc::clone(&state);
            async move { crate::api::handle(state, method, uri).await }
        };
        axum::serve(listener, crate::web::router().fallback(api)).await?;
        Ok(())
    }
}

/// Exit when standard input closes.
///
/// The only portable way to be told the process on the other end of a pipe has
/// died: on Windows there is no signal for it, and on Unix the parent might be
/// killed with signal 9, which runs no handlers of its own. The pipe closes
/// either way, and a closed pipe is a fact rather than a notification.
fn watch_owner() {
    std::thread::spawn(|| {
        use std::io::Read as _;
        let mut rest = [0u8; 64];
        let mut stdin = std::io::stdin();
        loop {
            match stdin.read(&mut rest) {
                Ok(0) => std::process::exit(0),
                Ok(_) => {}
                Err(_) => std::process::exit(0),
            }
        }
    });
}
