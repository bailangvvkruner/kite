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

    /// store what the studio sends, instead of only showing the site
    ///
    /// Passed down by the Go server when it hands the API over, so that a
    /// writable deployment stays writable. This binary refuses the writes
    /// themselves until they are ported; the flag answers whether the
    /// deployment takes them, which is what the studio asks.
    #[arg(long)]
    write: bool,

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
        // A studio with no account is open to whoever can reach it. The Go side
        // answers that address by guiding the first visitor through setup;
        // this binary can read an account but cannot yet create one, nor sign
        // anybody in, so a studio on a public address would have no way back in.
        // Refusing is the honest version of the same rule, and it is re-decided
        // in the slice that ports signing in.
        if reachable_from_elsewhere(&self.addr) {
            anyhow::bail!(
                "serve: {addr} can be reached from other machines and this implementation cannot \
                 yet sign anyone in, so the studio would be open to anyone;\n       bind 127.0.0.1 (or ::1) for now",
                addr = self.addr
            );
        }
        if self.exit_with_stdin {
            watch_owner();
        }
        let listener = tokio::net::TcpListener::bind((self.addr.as_str(), self.port)).await?;
        let local = listener.local_addr()?;
        // The project is read before the handshake, not after: a parent that
        // was told "serving" should not then discover this binary cannot open
        // the very project it was started in.
        let may_open = !reachable_from_elsewhere(&self.addr);
        let state = crate::contents::State::open(&std::env::current_dir()?, self.write, may_open).await?;
        // One line, and early: whatever starts this from a test or a script has
        // to be able to find the port that was picked.
        println!("serving http://{local}");
        if !crate::web::built() {
            eprintln!("  this build has no admin: (cd web && pnpm build) and rebuild");
        }
        // The admin's files first; everything else is the API or a 404. The
        // request comes along because two routes answer about it rather than
        // about the project: `GET /auth/session` reads the cookie, and a save
        // reads the body it stores.
        let api = move |request: axum::extract::Request| {
            let state = std::sync::Arc::clone(&state);
            async move { crate::api::handle(state, request).await }
        };
        axum::serve(listener, crate::web::router().fallback(api)).await?;
        Ok(())
    }
}

/// Whether an address is one other machines can reach.
///
/// The same question the Go side asks before it decides whether a studio needs
/// an account: a name is not an address, so only a literal loopback address or
/// `localhost` counts as this machine.
fn reachable_from_elsewhere(addr: &str) -> bool {
    if addr.eq_ignore_ascii_case("localhost") {
        return false;
    }
    match addr.parse::<std::net::IpAddr>() {
        Ok(ip) => !ip.is_loopback(),
        // Something that is not an address at all is not this machine either:
        // a name can resolve to anywhere.
        Err(_) => true,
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

#[cfg(test)]
mod tests {
    use super::reachable_from_elsewhere;

    #[test]
    fn this_machine_is_not_elsewhere() {
        assert!(!reachable_from_elsewhere("127.0.0.1"));
        assert!(!reachable_from_elsewhere("::1"));
        assert!(!reachable_from_elsewhere("localhost"));
        assert!(!reachable_from_elsewhere("LOCALHOST"));
    }

    #[test]
    fn anything_else_is_elsewhere() {
        assert!(reachable_from_elsewhere("0.0.0.0"));
        assert!(reachable_from_elsewhere("192.168.1.10"));
        assert!(reachable_from_elsewhere("::"));
        // A name might resolve to a public address, so it is not this machine
        // until somebody proves it.
        assert!(reachable_from_elsewhere("example.com"));
    }
}
