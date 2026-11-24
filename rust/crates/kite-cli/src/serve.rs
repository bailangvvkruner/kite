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
}

impl Serve {
    pub async fn run(self) -> anyhow::Result<()> {
        let listener = tokio::net::TcpListener::bind((self.addr.as_str(), self.port)).await?;
        let local = listener.local_addr()?;
        // One line, and early: whatever starts this from a test or a script has
        // to be able to find the port that was picked.
        println!("serving http://{local}");
        if !crate::web::built() {
            eprintln!("  this build has no admin: (cd web && pnpm build) and rebuild");
        }
        axum::serve(listener, crate::web::router()).await?;
        Ok(())
    }
}
