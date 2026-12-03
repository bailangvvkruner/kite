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
            admin: true,
            watch: true,
            live_reload: true,
            quiet: false,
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

    /// reload the site when the project changes
    ///
    /// Off means a page is drawn for every request, which is slower and is
    /// never stale. A deployment that builds in CI has nothing to watch, and a
    /// watcher left running there is a thread reading a disk nobody writes.
    ///
    /// On by default and turned off by saying `--watch=false`, which is how the
    /// Go side spells a default-true flag: there is no `--no-watch`, and a
    /// habit learned against one binary has to work against the other.
    ///
    /// `default_missing_value` is what makes that work: a bool flag that takes
    /// a value requires one in clap, so `--watch` alone would be an error
    /// where Go reads it as `--watch=true`. `num_args(0..=1)` with a missing
    /// value of `true` is the same flag spelled the same way.
    #[arg(
        long,
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set
    )]
    watch: bool,

    /// refresh open pages after a change
    ///
    /// The script that listens is injected into served pages, so a page
    /// carrying it is not the bytes a build wrote: it is the build's page plus
    /// the one thing a browser needs to reload itself. Off is what makes a
    /// served page identical to the file on disk, which is what the parity
    /// tests compare.
    #[arg(
        long,
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set
    )]
    live_reload: bool,

    /// store what the studio sends, instead of only showing the site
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

    /// serve the read model API and the studio
    ///
    /// A deployment that only serves pages does not need either, and the API is
    /// the half that can write: on an address anybody can reach, a missing
    /// flag is a missing door.
    #[arg(long)]
    admin: bool,

    /// open the site in a browser
    #[arg(long)]
    open: bool,

    /// only log warnings and errors
    #[arg(short = 'q', long)]
    quiet: bool,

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
    /// Where to listen, as a host and a port.
    ///
    /// `--addr` arrives spelled two ways and this takes both. The Go side's
    /// spelling is `host:port`, one flag holding both, and `--port` is then not
    /// read at all -- that is the form `docs/reference.md` documents
    /// (`--addr 0.0.0.0:1717`) and the form the container entrypoint uses. The
    /// Rust spelling is a bare host with `--port` beside it. A server that took
    /// only one of them would be a server whose own documented command line
    /// does not start it.
    ///
    /// A bare `--addr` is *not* an error, which is the one place this is more
    /// forgiving than Go: Go refuses `--addr 127.0.0.1` because `SplitHostPort`
    /// fails, but the Rust flag has meant a bare host for long enough that
    /// scripts exist that pass one. Taking both is a superset; refusing the
    /// second spelling would break those, and taking it costs one branch.
    ///
    /// A port in `--addr` wins over `--port` because that is what Go does: it
    /// returns the whole `--addr` unchanged and never looks at `--port`. Two
    /// numbers in one command line cannot both be the answer, and the one
    /// carrying the interface to bind is the one nearest the address.
    ///
    /// What is refused is a string that has a colon in it and no port after the
    /// colon: `--addr 127.0.0.1:http`, `--addr 127.0.0.1:99999`. Those look like
    /// an address and a port, and reading them as a bare host instead is how a
    /// server ends up asking the resolver for a host called `127.0.0.1:http`
    /// and hanging there -- which is what this binary used to do, and what the
    /// parity test that shares this file's name caught. Go refuses them too, so
    /// refusing is both correct and the same answer.
    fn listen(&self) -> anyhow::Result<(String, u16)> {
        match spelled_addr(&self.addr) {
            Spelled::Both { host, port } => Ok((host, port)),
            Spelled::Host => Ok((self.addr.clone(), self.port)),
            Spelled::Broken => anyhow::bail!(
                "serve: invalid --addr {:?}: a colon with no port after it; write `--addr \
                 host:port`, or `--addr host --port {}",
                self.addr,
                self.port
            ),
        }
    }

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
        let (host, port) = self.listen()?;
        let elsewhere = reachable_from_elsewhere(&host);
        let claimed = crate::auth::open(&root)?.is_some();
        let waiting = elsewhere && !claimed;
        if waiting && !self.write {
            anyhow::bail!(
                "serve: {addr} can be reached from outside this machine and this project has no \
                 account, so the studio would be open to anyone;\n       set one with `kite \
                 auth set-password`, with KITE_ADMIN_USER and KITE_ADMIN_PASSWORD,\n       or add \
                 --write to be guided through setup in a browser",
                addr = told_address(&host, port),
            );
        }
        if self.exit_with_stdin {
            watch_owner();
        }
        let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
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
            self.owns_the_index(),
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
        // The reload hub, when a page may be told the site changed under it.
        // Built before the rebuild loop starts, because the loop is what wakes
        // it: a hub made after the first build would greet the first page with
        // a generation that had already happened.
        let hub = self.live_reload.then(crate::reload::Hub::new);
        // The site as a build writes it, kept current while an author types.
        // Started before the first request is answered, because a server that
        // answers its first request by reading the whole project has answered it
        // the slow way for no reason: the build that would have happened a
        // moment later can happen while the socket is being bound.
        //
        // A server that may not watch still builds: `--watch` is about
        // following the disk after that, and a site that was built once is
        // what a deployment serves.
        if self.watch {
            crate::published::start_telling(
                &root,
                &tokio::runtime::Handle::current(),
                self.owns_the_index(),
                hub.clone(),
            );
        } else {
            // Built once, in the background, so that starting a server is not
            // a wait: the pages are up as soon as the socket is, and the ones
            // the build has not written yet are drawn until it does.
            let built = root.clone();
            tokio::runtime::Handle::current().spawn_blocking(move || {
                if let Err(err) = crate::published::build(&built) {
                    eprintln!("kite: build: {err:#}");
                }
            });
        }
        // One line, and early: whatever starts this from a test or a script has
        // to be able to find the port that was picked. The address in it is one
        // that can be dialled, not just the one that was asked to listen: an
        // unspecified host is a direction to listen in, not a place to go.
        println!("serving http://{}", told_where(&host, local.port()));
        if !crate::web::built() {
            eprintln!("  this build has no admin: (cd web && pnpm build) and rebuild");
        }
        if open {
            // Asked for only when the listener is bound, so a browser is never
            // sent to a port that nothing is on. It is a convenience, so a
            // machine with no browser (a container, a headless box) still
            // serves: the warning says what did not happen and the server
            // carries on.
            open_browser(&told_where(&host, local.port()));
        }
        // The reload hub's other half: what a request is answered by. The same
        // hub the rebuild loop broadcasts on, so a page that loads now is
        // greeted with the number of changes this server has announced so far
        // and knows whether it is behind.
        let pages = Pages {
            drafts: self.drafts,
            admin: self.admin,
            hub,
        };
        // The admin's files first; everything else is the API or a page. The
        // request comes along because two routes answer about it rather than
        // about the project: `GET /auth/session` reads the cookie, and a save
        // reads the body it stores.
        let api = move |request: axum::extract::Request| {
            let state = std::sync::Arc::clone(&state);
            let pages = pages.clone();
            async move { pages.answer(state, request).await }
        };
        // Without an admin there is no studio to mount, and the Go side does
        // not mount one either: `/admin/` then falls through to the site, which
        // has no page there and answers its own 404. A deployment that serves
        // pages only is a static host with a renderer behind it.
        let router = match self.admin {
            true => crate::web::router().fallback(api),
            false => axum::Router::new().fallback(api),
        };
        axum::serve(listener, router).await?;
        Ok(())
    }
}

/// What a request outside the API is answered by, and what it carries.
///
/// A value rather than a set of arguments because the fallback closure is
/// called once per request and has to own all of it: the drafts flag, whether
/// there is an admin to answer, and the hub a page reloads from.
#[derive(Clone)]
struct Pages {
    drafts: bool,
    admin: bool,
    hub: Option<std::sync::Arc<crate::reload::Hub>>,
}

impl Pages {
    /// How a page is finished, which is a decision the reload hub makes and
    /// the renderer carries out.
    ///
    /// With no hub nothing is appended to anything, so every answer is
    /// finished the way its asking takes it. With a hub a document is edited
    /// after it is drawn -- see [crate::render::Sent] -- and a compression
    /// would put the script out of reach of the page it belongs in.
    ///
    /// A stylesheet asked through this same path is compressed either way:
    /// the renderer withholds compression from the documents alone, and the
    /// script goes into a page and into nothing else.
    fn sent(&self) -> crate::render::Sent {
        match self.hub {
            Some(_) => crate::render::Sent::AsIs,
            None => crate::render::Sent::Negotiated,
        }
    }

    async fn answer(
        self,
        state: std::sync::Arc<crate::contents::State>,
        request: axum::extract::Request,
    ) -> axum::response::Response {
        // The stream a page reloads from, which exists only when live reload
        // does: a path nobody mounted is a path that falls through to the
        // site, and the site has no page there.
        if let Some(hub) = self.hub.clone()
            && request.uri().path() == crate::reload::PATH
            && request.method() == axum::http::Method::GET
        {
            return crate::reload::stream(hub).await;
        }
        // With no admin there is no API and no studio: a deployment that only
        // serves pages answers a path nobody wrote with the site's own 404
        // page, which is what a static host would do.
        if !self.admin {
            return self.page(state, request).await;
        }
        let drawn = {
            let (parts, body) = request.into_parts();
            if parts.uri.path().starts_with(crate::api::PREFIX) {
                return crate::api::handle(state, axum::extract::Request::from_parts(parts, body))
                    .await;
            }
            crate::render::page(
                state.live.root(),
                parts.uri.path(),
                &parts.method,
                &parts.headers,
                self.drafts,
                self.sent(),
            )
        };
        self.injected(drawn).await
    }

    async fn page(
        self,
        state: std::sync::Arc<crate::contents::State>,
        request: axum::extract::Request,
    ) -> axum::response::Response {
        let (parts, _) = request.into_parts();
        let drawn = crate::render::page(
            state.live.root(),
            parts.uri.path(),
            &parts.method,
            &parts.headers,
            self.drafts,
            self.sent(),
        );
        self.injected(drawn).await
    }

    /// The reload script, when there is a hub to reload from.
    ///
    /// Done to the finished answer rather than inside the renderer, because a
    /// page may come from three different places -- the files a build wrote,
    /// the project drawn per request, and the site's own 404 -- and all three
    /// are documents a browser is looking at.
    ///
    /// A page carrying the script is sent as it is, which is what the Go side
    /// does too and for a reason: what a reload must refresh is not a thing to
    /// compress once and hand out many times, and a page carrying the script is
    /// different for every generation of the site anyway.
    async fn injected(self, response: axum::response::Response) -> axum::response::Response {
        if self.hub.is_none() {
            return response;
        }
        // Only a page: a feed and an image are bytes, and appending a script to
        // either is a file the author did not write.
        let is_page = response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/html"));
        if !is_page {
            return response;
        }
        let status = response.status();
        let mut headers = response.headers().clone();
        let Ok(body) = axum::body::to_bytes(response.into_body(), usize::MAX).await else {
            return crate::web::not_found();
        };
        // Nothing under the banner yet: the indexer's problem list is what the
        // Go server shows here, and this binary does not keep one where a
        // running server can read it.
        let page = crate::reload::inject(body.to_vec(), &[]);
        // The length said above is the length before the script, so it is
        // replaced rather than trusted: a browser that kept the old one would
        // cut the script off the end of the document.
        //
        // What is *not* done here is taking the name of a compression off bytes
        // that are still compressed. That leaves the reader a stream it was
        // never told about, and the script lands after the stream rather than in
        // the page. The page arrives uncompressed because [crate::render::Sent]
        // said so before it was drawn; what is checked here is that nothing
        // above compressed it anyway.
        debug_assert!(
            headers.get(axum::http::header::CONTENT_ENCODING).is_none(),
            "a page carrying the reload script is not compressed",
        );
        headers.remove(axum::http::header::TRANSFER_ENCODING);
        headers.insert(
            axum::http::header::CONTENT_LENGTH,
            page.len().to_string().parse().expect("a length"),
        );
        let mut answer = axum::response::Response::builder()
            .status(status)
            .body(axum::body::Body::from(page))
            .unwrap_or_else(|_| crate::web::not_found());
        *answer.headers_mut() = headers;
        answer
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
    if reachable_from_elsewhere(&serve.listen()?.0) {
        anyhow::bail!(
            "project: no {} found in this directory or any parent\n\nrun kite init here, or create \
             the site on localhost first",
            kite_site::config::NAME
        );
    }
    let (host, port) = serve.listen()?;
    crate::first_site::run(here, &host, port, serve.open).await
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

/// How a `--addr` string is spelled.
///
/// The two spellings are the two facts this has to tell apart; `Broken` is the
/// one that is neither, and exists so that it is refused rather than mistaken
/// for the other spelling.
#[derive(Debug, PartialEq, Eq)]
enum Spelled {
    /// `host:port` in one string, Go's spelling and the documented one.
    Both { host: String, port: u16 },
    /// A bare host: the port comes from `--port`.
    Host,
    /// A colon with something after it that is not a port.
    Broken,
}

/// Which of the two spellings a `--addr` string is, or neither.
///
/// Everything about the *ports* matches Go's `net.SplitHostPort`: a colon inside
/// an IPv6 host has to be bracketed (`[::1]:1717`), an unbracketed address and
/// port cannot be told apart from an IPv6 literal, and a port has to be a
/// number. The one deliberate difference is what a string with *no* port is: Go
/// calls that an error (`missing port in address`), while a bare host is the
/// other spelling of the same flag here and has to keep working.
///
/// The discriminator is `IpAddr::parse`, which is what makes `::1` a host rather
/// than a badly spelled `:` and `:1`. Reading it any other way means asking the
/// resolver for a hostname that is not one, and waiting for an answer.
fn spelled_addr(addr: &str) -> Spelled {
    // An address literal is a host on its own, brackets or not.
    if addr.parse::<std::net::IpAddr>().is_ok() {
        return Spelled::Host;
    }

    // A bracketed host is the only way a colon inside a host can be told from
    // the one before the port, so it is taken apart before any counting.
    if let Some(rest) = addr.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            // No closing bracket: not an address in any spelling.
            return Spelled::Broken;
        };
        let Some(port) = tail.strip_prefix(':') else {
            // `[::1]` alone. Neither spelling: a bare host does not carry
            // brackets, and the brackets say a port was meant to follow.
            return Spelled::Broken;
        };
        return match port.parse::<u16>() {
            Ok(port) => Spelled::Both {
                host: host.to_owned(),
                port,
            },
            Err(_) => Spelled::Broken,
        };
    }

    match addr.split_once(':') {
        Some((host, port)) => match port.parse::<u16>() {
            Ok(port) if !host.is_empty() => Spelled::Both {
                host: host.to_owned(),
                port,
            },
            // A port with no host in front of it is `:1717`, which is a
            // listening address Go's flag also refuses.
            _ => Spelled::Broken,
        },
        None => Spelled::Host,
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
    use super::{Spelled, reachable_from_elsewhere, spelled_addr, told_address, told_where};

    fn both(host: &str, port: u16) -> Spelled {
        Spelled::Both {
            host: host.to_owned(),
            port,
        }
    }

    // Go's spelling of the flag, and the one `docs/reference.md` documents:
    // one string holding both halves. Every one of these is a command line
    // that worked against the Go binary and has to keep working.
    #[test]
    fn an_address_may_carry_its_port() {
        assert_eq!(spelled_addr("0.0.0.0:1717"), both("0.0.0.0", 1717));
        assert_eq!(spelled_addr("127.0.0.1:1717"), both("127.0.0.1", 1717));
        assert_eq!(spelled_addr("127.0.0.1:0"), both("127.0.0.1", 0));
        assert_eq!(spelled_addr("[::1]:1717"), both("::1", 1717));
        assert_eq!(spelled_addr("[::]:1717"), both("::", 1717));
        assert_eq!(spelled_addr("example.com:1717"), both("example.com", 1717));
    }

    // The other spelling: a bare host, with the port in `--port`. An address
    // literal is a host on its own, which is the case that tells `::1` from a
    // `:` followed by `1`.
    #[test]
    fn a_bare_host_is_a_host() {
        assert_eq!(spelled_addr("127.0.0.1"), Spelled::Host);
        assert_eq!(spelled_addr("localhost"), Spelled::Host);
        assert_eq!(spelled_addr("0.0.0.0"), Spelled::Host);
        assert_eq!(spelled_addr("::1"), Spelled::Host);
        assert_eq!(spelled_addr("::"), Spelled::Host);
        assert_eq!(spelled_addr("example.com"), Spelled::Host);
    }

    // A colon with nothing port-like after it is neither spelling, and is
    // refused rather than read as a hostname. The hostname reading is the bug:
    // `127.0.0.1:http` goes to the resolver, which waits for an answer that
    // never comes, and the server hangs instead of saying what is wrong.
    #[test]
    fn a_colon_with_no_port_is_neither() {
        assert_eq!(spelled_addr("127.0.0.1:http"), Spelled::Broken);
        assert_eq!(spelled_addr("127.0.0.1:99999"), Spelled::Broken);
        assert_eq!(spelled_addr("127.0.0.1:"), Spelled::Broken);
        assert_eq!(spelled_addr(":1717"), Spelled::Broken);
        assert_eq!(spelled_addr("[::1]"), Spelled::Broken);
        assert_eq!(spelled_addr("[::1"), Spelled::Broken);
    }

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
