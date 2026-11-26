//! `kite serve`: the admin now, the API next.
//!
//! The flags keep the Go command's names and defaults so that a habit learned
//! against one binary works against the other.

use clap::Args;

/// `kite run`: the shortest path from a checkout to a page on screen.
///
/// It is [Serve] with the three answers an author at their own desk wants
/// already given -- the drafts are in, the studio may write, and a browser
/// opens on what was just served -- and the same two flags an author might
/// still want to change: where it listens.
#[derive(Debug, Args)]
pub struct Run {
    /// address to listen on (default 127.0.0.1)
    #[arg(long, default_value = "127.0.0.1")]
    addr: String,

    /// port to listen on, or 0 to pick a free one
    #[arg(short = 'p', long, default_value_t = 1717)]
    port: u16,

    /// do not open a browser
    #[arg(long)]
    no_open: bool,
}

impl Run {
    /// The server this command starts.
    pub fn into_serve(self) -> Serve {
        Serve {
            addr: self.addr,
            port: self.port,
            write: true,
            drafts: true,
            open: !self.no_open,
            exit_with_stdin: false,
            omit_index: false,
            // The one thing `run` does that `serve` does not: a folder with
            // nothing in it gets a site made in the browser. That is the
            // shortest path from a checkout to a page on screen, and on the
            // first run the checkout is a folder somebody just made.
            create: true,
        }
    }
}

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

    /// include unpublished content
    ///
    /// A page an author is still writing has to be at its address before it is
    /// published, or there is nothing to look at. A deployment never serves
    /// one: it is started without this, and the studio's preview is the way to
    /// see a draft from somewhere else.
    #[arg(long)]
    drafts: bool,

    /// open the site in a browser
    #[arg(long)]
    open: bool,

    /// stop when the process that started this one is gone
    ///
    /// The migration flag: the Go server runs this binary as a child and hands
    /// it the API. A child that outlives its owner keeps the port and the
    /// project's files, and the next start finds both taken.
    #[arg(long, hide = true)]
    exit_with_stdin: bool,

    /// leave the project's index to the process that started this one
    ///
    /// Two processes over one SQLite file do not take turns, they corrupt: the
    /// second writer is told the database is locked, and Turso has no
    /// `busy_timeout` to back off with. So exactly one of them reconciles, and
    /// this says which.
    ///
    /// A flag rather than a guess from `--exit-with-stdin`, because being
    /// somebody's child says nothing about who keeps the index: a parent that
    /// forwards every request, writes included, is a parent that has left the
    /// index to nobody.
    #[arg(long, hide = true)]
    omit_index: bool,

    /// offer to create a site when there is none here
    ///
    /// `kite run`'s own answer to an empty folder, and not `kite serve`'s: a
    /// server started to look at a site should not offer to make one somewhere
    /// the author did not ask. It is a field rather than a second command
    /// because everything else about the two is the same, and the difference
    /// is exactly this one behaviour.
    #[arg(skip)]
    create: bool,
}

impl Serve {
    /// Whether this process is the one that keeps the project's index current.
    ///
    /// The index has one writer, because SQLite allows one. Two of them is not
    /// a race that resolves: the second to arrive is told the database is
    /// locked, and the row it was writing is simply not there until something
    /// else rescues it. A process that reads and writes the same file as
    /// another one is a process that will corrupt it.
    ///
    /// Which one writes is said out loud by whoever started this process rather
    /// than guessed from how it was started. A server nobody started owns its
    /// own: a project served by this binary alone leaves no other writer to
    /// defer to.
    ///
    /// The Go server runs this binary as a child and hands it the API, so under
    /// `--impl=rust` **both** the saves and the reads are answered here. That is
    /// why this binary takes the index in that case: the side that answers a
    /// write is the side whose next read has to already know about it.
    fn owns_the_index(&self) -> bool {
        !self.omit_index
    }

    pub async fn run(self) -> anyhow::Result<()> {
        // A studio with no account on an address other machines can reach has to
        // be answered by something, and refusing was not that answer: a container
        // has no terminal to run `kite auth set-password` in, so refusing left
        // whoever deployed it with a restart loop and a log line to read. It comes
        // up in setup instead -- the form that claims it, and nothing else until
        // it has an owner (see [crate::setup]). The window that leaves open is
        // the cost of being able to install a server from a browser at all, and
        // it is closed before it is reachable by an account from the environment
        // or from a file. A read-only server cannot use the flow, which writes
        // both an account and the site's description, so it is still refused.
        let here = std::env::current_dir()?;
        let mut made_here = false;
        let root = match crate::project::search(&here)? {
            Some(root) => root,
            // No project at or above here. A folder that holds nothing but
            // dotfiles is one an author just made, and `kite serve --write`
            // there says so by offering to make one -- the browser form, which
            // is `kite init` for somebody not in a terminal.
            //
            // Anywhere else the refusal is the opening's own: a folder with
            // somebody's files in it is not a directory to turn into a site,
            // and guessing which of their files were meant to be content is
            // not a thing to guess.
            None => {
                if !self.create {
                    return Err(crate::project::find_root(&here).unwrap_err());
                }
                made_here = made_a_site(&here, &self).await?;
                crate::project::find_root(&here)?
            }
        };
        // The browser is already on the studio it created the site in, so it
        // is not sent a second one.
        let open = self.open && !made_here;
        let elsewhere = reachable_from_elsewhere(&self.addr);
        let claimed = crate::auth::open(&root)?.is_some();
        let waiting = elsewhere && !claimed;
        if waiting && !self.write {
            anyhow::bail!(
                "serve: {addr} can be reached from outside this machine and this project has no \
                 account, so the studio would be open to anyone;\n       set one with `kite \
                 auth set-password`, with KITE_ADMIN_USER and KITE_ADMIN_PASSWORD,\n       or add \
                 --write to be guided through setup in a browser",
                addr = told_address(&self.addr, self.port),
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
        let state = crate::contents::State::open(
            &root,
            self.write,
            !elsewhere,
            waiting.then(crate::setup::Setup::new),
            self.drafts,
        )
        .await?;
        // The read model the studio reads from. Indexing before the socket is
        // answered rather than after the first request: a list that is empty on
        // the first page load and full on the second is a lie about the project,
        // and the pass is cheap when the index is already current because it
        // stats the files and re-reads only what changed.
        //
        // Not when the Go server started this process to answer its API. Go
        // owns the write side then -- it answers the saves and runs the
        // watcher -- so Go owns the index, and a second writer over one SQLite
        // file leaves neither side able to read it.
        //
        // A failure here is not fatal. The index is a cache: a project whose
        // front matter has a problem still serves its pages, and the studio can
        // say what was wrong with it. Bailing out would turn one bad file into
        // a server that will not start.
        if self.owns_the_index() {
            match crate::site::reindex(&root).await {
                Ok(report) => report.say(),
                Err(err) => eprintln!("  the index could not be built: {err:#}"),
            }
        }
        // The site as a build writes it, kept current while an author types.
        // Started before the first request is answered, because a server that
        // answers its first request by reading the whole project has answered it
        // the slow way for no reason: the build that would have happened a
        // moment later can happen while the socket is being bound.
        crate::published::start(
            &root,
            &tokio::runtime::Handle::current(),
            self.owns_the_index(),
        );
        // One line, and early: whatever starts this from a test or a script has
        // to be able to find the port that was picked. The address in it is one
        // that can be dialled, not just the one that was asked to listen: an
        // unspecified host is a direction to listen in, not a place to go.
        println!("serving http://{}", told_where(&self.addr, local.port()));
        if !crate::web::built() {
            eprintln!("  this build has no admin: (cd web && pnpm build) and rebuild");
        }
        if open {
            // Asked for only when the listener is bound, so a browser is never
            // sent to a port that nothing is on. It is a convenience, so a
            // machine with no browser (a container, a headless box) still
            // serves: the warning says what did not happen and the server
            // carries on.
            open_browser(&told_where(&self.addr, local.port()));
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

/// Creates a site in a folder that holds none, through the browser.
///
/// Three things have to be true, and all three are about not making a site
/// nobody asked for:
///
/// - the folder is empty of anything but dotfiles, so nothing of the author's
///   is about to become content by accident;
/// - the server may write, because a server that may not write cannot create
///   one, and saying so is more useful than a form that fails at the end;
/// - the address is this machine's. A site anybody on the network could create
///   is a server anybody could claim, so making one is a thing to do here.
///
/// It answers whether a site was created, which is `false` for a form somebody
/// closed without finishing. That is not a failure: the caller then reports
/// the missing project the way it always would have.
///
/// The three refusals are the same sentences the Go side refuses with, word for
/// word, because they are the only explanation a person gets for why a folder
/// they just made will not open.
async fn made_a_site(here: &std::path::Path, serve: &Serve) -> anyhow::Result<bool> {
    if !crate::first_site::empty(here)? {
        anyhow::bail!(
            "project: no {} found in this directory or any parent\n\nrun kite run in an empty \
             folder to create a site there, or kite init here",
            kite_site::config::NAME
        );
    }
    if !serve.write {
        anyhow::bail!(
            "project: no {} found in this directory or any parent\n\nrun it with --admin and \
             --write to create a site here",
            kite_site::config::NAME
        );
    }
    if reachable_from_elsewhere(&serve.addr) {
        anyhow::bail!(
            "project: no {} found in this directory or any parent\n\nrun kite init here, or create \
             the site on localhost first",
            kite_site::config::NAME
        );
    }
    crate::first_site::run(here, &serve.addr, serve.port, serve.open).await
}

/// Opens the site in the browser a person is already looking at.
/// What it runs is the platform's own way of handing a URL to whatever is
/// registered for it, which is what the Go side runs: `rundll32` on Windows,
/// `open` on macOS, `xdg-open` elsewhere. Nothing waits for it: a browser
/// outlives the command that started it, and a server that waited for one to
/// close would stop serving when it did.
///
/// Shared with [crate::first_site], which opens it on the form before there is
/// any site to serve.
pub(crate) fn open_browser(url: &str) {
    let open = |program: &str, args: &[&str]| {
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    };
    let opened = if cfg!(target_os = "windows") {
        open("rundll32", &["url.dll,FileProtocolHandler", url])
    } else if cfg!(target_os = "macos") {
        open("open", &[url])
    } else {
        open("xdg-open", &[url])
    };
    if let Err(err) = opened {
        eprintln!("warning: could not open a browser at {url}: {err}");
    }
}

/// The address as an operator would say it: a host and a port, with a host that
/// holds colons bracketed so that the result can be read back.
fn told_address(addr: &str, port: u16) -> String {
    if addr.contains(':') {
        format!("[{addr}]:{port}")
    } else {
        format!("{addr}:{port}")
    }
}

/// Where a client of this server should go, given what it was asked to listen
/// on and the port the operating system handed out.
///
/// Shared with [crate::first_site], whose address is the one thing it can say
/// before there is a project to describe.
pub(crate) fn told_where(addr: &str, port: u16) -> String {
    match addr {
        "" | "0.0.0.0" | "::" => told_address("localhost", port),
        elsewhere => told_address(elsewhere, port),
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
    use super::{reachable_from_elsewhere, told_address, told_where};

    #[test]
    fn an_address_is_spelled_the_way_it_can_be_read_back() {
        assert_eq!(told_address("0.0.0.0", 1717), "0.0.0.0:1717");
        assert_eq!(told_address("::", 1717), "[::]:1717");
        assert_eq!(told_address("127.0.0.1", 0), "127.0.0.1:0");
    }

    #[test]
    fn a_listening_address_is_not_where_a_client_goes() {
        assert_eq!(told_where("0.0.0.0", 1717), "localhost:1717");
        assert_eq!(told_where("::", 1717), "localhost:1717");
        assert_eq!(told_where("127.0.0.1", 1717), "127.0.0.1:1717");
        assert_eq!(told_where("::1", 1717), "[::1]:1717");
    }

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
