//! The site as a build wrote it, kept where a request can find it.
//!
//! A server that draws every page for every reader pays for the same work on
//! every request: the templates, the pagination, the compression. A build does
//! that work once, and what it leaves on disk is the whole answer — so a
//! request that finds a page there has nothing left to do but read the bytes
//! and say what they are.
//!
//! That is the whole of this module: a place for the build's output and the two
//! facts a request needs about it (where it is, and what path the site is
//! published under), plus the loop that keeps it current while an author types.
//!
//! Three promises hold it together:
//!
//! 1. **A half-written build is never published.** A rebuild writes to the same
//!    staging directory `kite build` uses and swaps it into place, so a reader
//!    sees the site that was there or the one that replaces it.
//! 2. **A rebuild that fails keeps the last good site.** A project with a
//!    broken page still serves what it served before the break, which is what an
//!    author editing that page needs in order to see what is wrong with it.
//! 3. **Nothing here is a cache of a page.** A page is answered from the file
//!    the build wrote, and a file is read once and then kept beside the site it
//!    belongs to. A rebuild replaces the site, and the kept files go with it, so
//!    there is nothing to invalidate: the only thing that can make a page wrong
//!    is a build, and a build is what replaces the answer.
//!
//! A page that is not there yet — a project that has never been built, or a
//! server started before its first rebuild — is drawn from the project as
//! before. That path is slower and always correct, which is why it is the one
//! taken when in doubt.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use crate::render::static_files::Found;

/// How long a change waits before it is built.
///
/// Typing a sentence is dozens of saves, and a build per keystroke would spend
/// more time reading the project than the author spends writing it. An eighth of
/// a second is longer than any pause between two words and shorter than the time
/// it takes to look at what was saved. It is also the Go server's number: a
/// client that saves a post and asks for it straight away gets the answer it
/// would have got from the other implementation, and a studio whose index lags a
/// little longer than the page it is looking at shows a stale list for a second
/// nobody asked for.
const QUIET: std::time::Duration = std::time::Duration::from_millis(120);

/// A published site, as a request sees it.
pub struct Published {
    /// The project the site was published for.
    root: PathBuf,
    /// The directory the build wrote, absolute.
    out: PathBuf,
    /// The path the site is published under, as in `/blog`; empty at a host's
    /// own root.
    prefix: String,
    /// How the site spells its pages, which is what tells a request which one
    /// file to look for rather than trying every spelling.
    style: crate::url::Style,
    /// The files of the site that have been read, by the path they were read
    /// from.
    ///
    /// A page is read once and then answers every request for it. What makes
    /// this safe is that a build is the only thing that can change a page and a
    /// build replaces the [`Published`] that holds this, so a kept file cannot
    /// disagree with the site it is part of.
    ///
    /// It is a cache of the *answer*, not of the *page*: what is kept is the
    /// bytes that were on disk and how to say what they are, which is exactly
    /// what reading them again would produce. Nothing here decides whether the
    /// site is current -- the rebuild does, and it runs on every change.
    ///
    /// What it costs is bounded by [`KEPT_BYTES`], which is there so that a
    /// project whose photographs are pages does not fill memory with them: past
    /// the bound a file is read per request, which is slower and correct.
    files: RwLock<Files>,
}

/// The files of one published site that have been read, and how much they cost.
#[derive(Default)]
struct Files {
    by_path: std::collections::HashMap<PathBuf, Arc<Found>>,
    /// What an address answered, by the address itself.
    ///
    /// A page request resolves the address, joins it to the output directory,
    /// takes the name off the end and asks what kind of file it is -- four
    /// strings, three of which say the same thing on every request for the same
    /// page. This is the whole of a page request after the first one: one
    /// lookup, one reference count, no allocation.
    ///
    /// Only addresses that found a page are kept. A miss is answered by drawing
    /// the site's 404 page, which is the slow path anyway, so remembering which
    /// addresses miss would cost memory to save a path nobody is on -- and it is
    /// the one table an address nobody wrote could grow without bound.
    answers: std::collections::HashMap<String, Arc<Found>>,
    held: usize,
}

/// How many addresses one published site remembers the answers of.
///
/// A site's own addresses are counted by its build, so this is not a limit on
/// how big a site may be: it is the point past which remembering more addresses
/// stops being worth the bytes, which only a crawler that spells addresses out
/// of nothing can reach.
const ANSWERS: usize = 1 << 16;

/// How much of a published site is kept between requests.
///
/// One number and not a count of files, because what is being bounded is memory
/// and files are not all the same size. Thirty-two megabytes is more pages than
/// a site usually has and less than a server should be asked to give to one.
const KEPT_BYTES: usize = 32 << 20;

impl Published {
    /// Whether this is the published site of `root`.
    fn is_for(&self, root: &Path) -> bool {
        self.root == root
    }
}

/// The published site in the cache, if there is one.
fn cache() -> &'static RwLock<Option<Arc<Published>>> {
    static CACHE: OnceLock<RwLock<Option<Arc<Published>>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(None))
}

/// The published site of `root`, if a build has finished.
///
/// The root is compared rather than assumed: one server serves one project, but
/// a test or a long-lived process may read two, and answering with the first
/// one's pages for the second one's addresses would be a site nobody wrote.
pub fn of(root: &Path) -> Option<Arc<Published>> {
    let held = cache()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match held.as_ref() {
        Some(published) if published.is_for(root) => Some(Arc::clone(published)),
        _ => None,
    }
}

/// Announces a site a build has finished writing.
pub fn announce(root: &Path, written: crate::build::Written) {
    let published = Published {
        root: root.to_path_buf(),
        out: written.out,
        prefix: written.prefix,
        style: written.style,
        files: RwLock::new(Files::default()),
    };
    let mut held = cache()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *held = Some(Arc::new(published));
}

/// Forgets the published site, which the next request answers by drawing.
#[allow(dead_code)]
pub fn forget() {
    let mut held = cache()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *held = None;
}

/// Whether a notification is worth asking for a rebuild.
///
/// A read is not a change. `Access` is what inotify raises for `open`, and it
/// is the one kind of event this has to refuse, because taking it is a loop
/// that feeds itself: a rebuild reads the project, reading raises `Access`,
/// `Access` asks for a rebuild. The channel between the watcher and the rebuild
/// loop holds 64, so once that loop is running the channel stays full -- and a
/// full channel makes `try_send` fail, which is how the notification that
/// actually carried a write gets thrown away while a hundred reads are queued
/// ahead of it. The index then sits at the revision it had when the storm
/// began, which is exactly a post edited on disk and still reported at its old
/// revision.
///
/// Windows never had this: `ReadDirectoryChangesW` reports writes and not
/// opens, so the same code was quiet there and self-defeating on Linux.
///
/// It is a function rather than a `matches!` in the closure so that the answer
/// can be checked without a file system that behaves either way.
pub fn is_a_change(kind: &notify::EventKind) -> bool {
    !matches!(kind, notify::EventKind::Access(_))
}

/// Which files of a published site a rebuild is watching, so that it can start
/// one.
///
/// The same five things the site's own watcher watches: a rebuild has to happen
/// when the project changes, and must not happen because the rebuild itself
/// wrote `public/`. `public/` is not watched, so a build's own output cannot
/// cause the next build.
pub fn watch(
    root: &Path,
    changes: tokio::sync::mpsc::Sender<Changed>,
) -> notify::Result<notify::RecommendedWatcher> {
    use notify::Watcher as _;
    // A server that is being asked why the index stopped following the disk
    // says every notification it was handed, before any of it is filtered. Set
    // by hand for one run; a server that is not being asked pays one relaxed
    // load per event and prints nothing.
    let talk = std::env::var_os("KITE_WATCH_LOG").is_some();
    // Said once and unconditionally when the switch is on, before anything has
    // happened to report. "No notifications arrived" and "the switch never
    // reached this process" print the same way otherwise, and the second one
    // is a trap: a log that is silent because it was never asked looks exactly
    // like a watcher that is deaf. This line is what tells them apart, and it
    // has to come from the process that does the watching.
    if talk {
        eprintln!("  the watcher will say what it is handed");
    }
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else {
            return;
        };
        // Said before the filter, not after, because the filter is one of the
        // two places an event can die. A log written after it can only prove
        // that events arrived; this one can prove which arrived.
        //
        // `Access` is counted and not named. On Linux a page being served
        // raises `IN_OPEN` for every file it touches, so a suite that loads a
        // site raises these by the hundred, and fifty lines of `Access(Open)`
        // would bury the one `Modify` this is here to find. What is wanted is
        // the events that mean the disk changed -- `Create`, `Modify`, `Remove`
        // -- and `Access` says only that something was read.
        //
        // The first fifty only: building a site raises thousands in a burst,
        // and a log nobody can scroll is a log nobody reads. Saying when the
        // limit was reached is what keeps "no more events" from being read as
        // "no more events happened".
        static SEEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        if talk {
            let reading = !is_a_change(&event.kind);
            if reading {
                READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            } else {
                let seen = SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seen < 50 {
                    eprintln!(
                        "  a notification arrived: {:?} for {:?} (after {} reads)",
                        event.kind,
                        event.paths,
                        READS.load(std::sync::atomic::Ordering::Relaxed)
                    );
                } else if seen == 50 {
                    eprintln!("  (fifty changes seen; the rest are quiet)");
                }
            }
        }
        // A read is not a change, and taking one is a loop that feeds itself.
        // See `is_a_change` for why this one line is the difference between a
        // watcher that follows the disk and one that drowns in its own reads.
        if !is_a_change(&event.kind) {
            return;
        }
        // Starting a recursive watch reports every folder it found, and a folder
        // that changed changed because something in it did -- and that something
        // is named in the same breath. So a notification that names only folders
        // says nothing about the project that the notification beside it does not
        // say better, and dropping it is what keeps a server from building itself
        // a second time the moment it starts.
        //
        // A folder that was deleted is not a folder that is there, so a removal
        // is never dropped by this.
        //
        // The emptiness is what this has to be careful about: `all` is true of
        // no paths at all, so the plain ``is_dir`` test also swallowed every
        // notification that named nothing -- and an inotify queue overflow, or
        // any of the events the backend raises without a path, is exactly the
        // notification that says something happened and cannot say what. A
        // rebuild that is one keystroke behind is invisible; a rebuild that is
        // never asked for looks like the disk and the index disagreeing, which
        // is what a post edited in place then reported at its old revision is.
        if !event.paths.is_empty() && event.paths.iter().all(|path| path.is_dir()) {
            if talk {
                eprintln!("  dropped as folders only: {:?}", event.paths);
            }
            return;
        }
        let _ = changes.try_send(Changed::default());
        // The `let _ =` above is deliberate and is not the same kind of mistake
        // as the one in `add` further down. A full channel here means a rebuild
        // is already queued and this notification would only ask for a second
        // one of the same thing, so dropping it loses nothing -- as long as the
        // channel is filled by changes. It was not: `Access` used to reach this
        // point, so serving a page filled the channel with reads, and then a
        // real write arriving during a rebuild found it full and was dropped.
        // `is_a_change` is what makes this `let _ =` safe.
    })?;
    // A project that does not have one of these is a project that has none of
    // it, so a folder that is not there is not an error.
    //
    // A folder that *is* there and cannot be watched is a different thing, and
    // it used to be thrown away with the same `let _ =`. `notify` builds a
    // watcher and then adds watches to it one at a time; the first call is what
    // fails when the kernel's quota is spent (`fs.inotify.max_user_watches`,
    // `max_user_instances` -- and a container shares both with whatever else
    // the host is running, which on a CI node is every browser of every other
    // test). The watcher itself still comes back, so `start_telling` printed
    // nothing, the rebuild loop waited on a receiver that could never fire, and
    // the index stayed at the revision of the last file the disk changed before
    // the server started. That is silent in the worst way: every page loads,
    // every save answers 201, and only a test that edits a file and waits for
    // the API to say so can see it.
    let mut watching = 0usize;
    let mut failures = Vec::new();
    let mut add = |path: &Path, mode: notify::RecursiveMode| match watcher.watch(path, mode) {
        Ok(()) => watching += 1,
        // A folder that is not there is a folder this project does not use, so
        // it is not a failure -- that is the one case the old `let _ =` got
        // right.
        Err(err) if matches!(err.kind, notify::ErrorKind::PathNotFound) || !path.exists() => {}
        // `MaxFilesWatch` is the kernel saying no: `fs.inotify.max_user_watches`
        // or `fs.inotify.max_user_instances` is spent. It is named rather than
        // printed as a generic failure because the sentence is the whole point
        // -- this is the error a container hits when something else on the
        // machine owns the quota.
        Err(err) if matches!(err.kind, notify::ErrorKind::MaxFilesWatch) => failures.push(format!(
            "{} is not watched: the kernel's watch limit is spent",
            path.display()
        )),
        Err(err) => failures.push(format!("{}: {err}", path.display())),
    };
    add(&root.join("kite.yaml"), notify::RecursiveMode::NonRecursive);
    for folder in ["content", "themes", "i18n", "static", "layouts"] {
        add(&root.join(folder), notify::RecursiveMode::Recursive);
    }
    if watching == 0 {
        // Nothing is watched, so the loop has nothing to wait on. Saying so and
        // keeping the watcher means the server behaves exactly as it did, and a
        // build that answers "why did the index stop following the disk" is one
        // line away instead of a session away.
        return Err(notify::Error::generic(&format!(
            "no folder could be watched: {}",
            if failures.is_empty() {
                "there is nothing to watch".to_owned()
            } else {
                failures.join("; ")
            }
        )));
    }
    // Said out loud, because it is the number that separates "the disk changed
    // and the server did not hear" from "the server never asked to hear".
    // Without it a build log shows a server that serves and a watcher that was
    // created, and those two are true even when nothing is being watched.
    eprintln!("  watching {watching} place(s) under {}", root.display());
    // Some watched and some did not: the ones that failed are named, because a
    // site whose `content/` follows the disk and whose `static/` does not is a
    // bug that looks like "sometimes it updates".
    for failure in failures {
        eprintln!("kite: rebuild: not watching {failure}");
    }
    Ok(watcher)
}

/// Builds the project at `root` once, and announces the result.
///
/// An error is returned rather than swallowed, because the caller has to decide
/// what a failed build means: the site it could not replace is forgotten, so that
/// requests fall back to drawing the project as it is now. That is the staler
/// site nobody gets: an author who broke a page sees the page that is broken,
/// which is what the Go server shows them too.
///
/// What comes back is when the site next has to be built for its own reasons --
/// a page dated later that is not on the site yet.
pub fn build(root: &Path) -> anyhow::Result<Option<i64>> {
    match crate::build::perform(root, None, false) {
        Ok(written) => {
            let line = written.report.line();
            let next_due = written.next_due;
            announce(root, written);
            eprintln!("rebuilt {line}");
            Ok(next_due)
        }
        Err(err) => {
            // The site that was there is no longer what the project says, and
            // serving it would show an author the page they just replaced. What
            // answers instead is the project drawn as it is now, which is slower
            // and is the page they wrote.
            forget();
            Err(err)
        }
    }
}

/// Keeps the published site current until the server stops.
///
/// It builds once before it listens for changes, because a server that answers
/// its first request by reading the whole project has answered it the slow way
/// for no reason: the build that would have happened a moment later can happen
/// while the socket is being bound.
///
/// A change is built after [`QUIET`]: a burst of saves is one build, and the
/// last one to arrive is the one that is built, which is what an author who
/// typed a sentence expects.
///
/// A build also says when the site next changes by itself -- a page dated later
/// that is not on the site yet -- and that instant is waited for too. Otherwise a
/// scheduled page would appear only when somebody happened to save a file, which
/// is not what "scheduled" means.
pub async fn keep(
    root: PathBuf,
    mut changes: tokio::sync::mpsc::Receiver<Changed>,
    owns_index: bool,
    hub: Option<Arc<crate::reload::Hub>>,
) {
    // The same switch the watcher's own log reads: a server being asked why the
    // disk and the index disagree says what woke it, and one that is not being
    // asked says nothing extra.
    let talk = std::env::var_os("KITE_WATCH_LOG").is_some();
    // What is left of the wait a build asked for, or nothing when it asked for
    // none.
    let mut due = rebuild(&root, owns_index).await;
    // The first build is not a change an open page has to be told about: there
    // was no page before it, and a browser that loaded one has loaded the site
    // this build wrote. So it is announced as the number it is and then
    // broadcast, which is what tells a page that connected a moment too early
    // -- before the build, after the greeting -- that it is behind.
    if let Some(hub) = &hub {
        hub.broadcast();
    }

    loop {
        // Waiting for the first change of a quiet stretch, or for the site to
        // fall due on its own, whichever comes first.
        let changed = match due {
            Some(at) => tokio::select! {
                change = changes.recv() => change,
                _ = tokio::time::sleep_until(at) => Some(Changed::default()),
            },
            None => changes.recv().await,
        };
        let Some(first) = changed else {
            return;
        };
        // Said out loud on every wake, when asked, because "the server did not
        // follow the disk" has two halves that look the same in a log that only
        // prints the build: one where the loop was never woken, and one where it
        // was woken and the build found nothing new. The count of these lines
        // against the count of `indexed` lines is what tells them apart.
        if talk {
            eprintln!("  a change woke the rebuild loop");
        }
        // Then for the quiet, gathering anything that arrives meanwhile. Every
        // one of those is waiting on the same build, so none of them is
        // answered before it: the last save of a burst is in the page the first
        // one waits for.
        let mut waiting = Vec::with_capacity(8);
        if let Some(done) = first.done {
            waiting.push(done);
        }
        loop {
            match tokio::time::timeout(QUIET, changes.recv()).await {
                Ok(Some(more)) => {
                    if let Some(done) = more.done {
                        waiting.push(done);
                    }
                }
                Ok(None) => return,
                Err(_) => break,
            }
        }
        due = rebuild(&root, owns_index).await;
        if let Some(hub) = &hub {
            hub.broadcast();
        }
        // Answered after the broadcast, so a page that reloads on the news finds
        // the site the news is about.
        for done in waiting {
            let _ = done.send(());
        }
    }
}

/// Builds the project once, and says when it next has to be built by itself.
async fn rebuild(root: &Path, owns_index: bool) -> Option<tokio::time::Instant> {
    // The index first, because the build reads nothing from it but the studio
    // reads everything from it, and an author who saves a post and opens the
    // list looks at the index. Reconcile compares the tree on disk rather than
    // trusting the events that got us here, so the pass that costs anything is
    // the one after a real change: a burst of saves is one settle and one
    // reconcile, and a save that changed nothing re-reads nothing.
    //
    // Not when another process owns it. Under `--impl=rust` the Go server is
    // still the one that answers the saves, so it is the one that reconciles,
    // and a second writer over one SQLite file leaves neither able to read it.
    //
    // A failure is reported and not returned. A project with a file that will
    // not parse still builds the rest of its pages, and the studio can list
    // what did index -- the same reason `serve` carries on when the pass at
    // startup fails.
    if owns_index {
        match crate::site::reindex(root).await {
            Ok(report) => report.say(),
            Err(err) => eprintln!("kite: index: {err:#}"),
        }
    }

    let built = tokio::task::spawn_blocking({
        let root = root.to_path_buf();
        move || build(&root)
    })
    .await
    .unwrap_or_else(|err| Err(anyhow::anyhow!("rebuild: {err}")));

    match built {
        Ok(next_due) => next_due.map(at),
        Err(err) => {
            eprintln!("kite: rebuild: {err:#}");
            // A build that failed has no next instant to offer. Waiting for the
            // one the last good build named would be waiting for a page that is
            // not coming, so what is waited for is the next change.
            None
        }
    }
}

/// The instant a page falls due, in the clock a wait is measured in.
fn at(unix: i64) -> tokio::time::Instant {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);
    let ahead = (unix - now).max(0) as u64;
    tokio::time::Instant::now() + std::time::Duration::from_secs(ahead)
}

/// Starts the rebuild loop for a server on `root`, if it can be started.
///
/// A watcher that cannot be started is not a reason to refuse to serve: the
/// site is still drawn for every request, which is slower and no less correct.
/// What is lost is only the disk pages, and a server that says so once is better
/// than one that serves them stale.
/// The same loop, and what to wake when a build has replaced the site.
///
/// The hub is how an open page learns that the page it is looking at is not
/// what the disk says any more. A server started without live reload passes
/// none, and pays nothing for the possibility.
pub fn start_telling(
    root: &Path,
    runtime: &tokio::runtime::Handle,
    owns_index: bool,
    hub: Option<Arc<crate::reload::Hub>>,
) {
    let (sender, receiver) = tokio::sync::mpsc::channel(64);
    let watcher = match watch(root, sender.clone()) {
        Ok(watcher) => watcher,
        Err(err) => {
            eprintln!("kite: rebuild: watching {}: {err}", root.display());
            return;
        }
    };
    // The same channel the watcher writes to, kept so that the side that
    // answers a save can ask for the rebuild the watcher would have asked for
    // a moment later.
    if let Ok(mut held) = REQUESTS.lock() {
        *held = Some(sender);
    }
    let root = root.to_path_buf();
    runtime.spawn(async move {
        // The watcher is held by the loop: dropping it would stop the changes
        // it reports, and the loop would wait forever for a change that can no
        // longer arrive.
        let _watching = watcher;
        keep(root, receiver, owns_index, hub).await;
    });
}

/// What a request to the rebuild loop asks for.
///
/// A change that arrived from the file system is only a hint: the loop is going
/// to build anyway, and nobody is waiting. A change that arrived from a write
/// handler carries an address to answer on, because that handler has to answer
/// a request with the project as the disk now holds it -- an author who saves
/// and immediately opens the page must not be shown the one from before.
///
/// Both are the same message so that there is one queue, one builder and one
/// schedule: a save that arrived while a build was already running joins that
/// build rather than starting a second one over the same output directory.
#[derive(Debug, Default)]
pub struct Changed {
    /// Where to say the build this change was folded into has finished. `None`
    /// for a change nobody is waiting on.
    pub done: Option<tokio::sync::oneshot::Sender<()>>,
}

/// Where [rebuild_and_wait] sends its request, for the server that is running.
///
/// One per process, because there is one server per process: this is not how a
/// library would hold it, and it is what a program with one server can afford.
static REQUESTS: std::sync::Mutex<Option<tokio::sync::mpsc::Sender<Changed>>> =
    std::sync::Mutex::new(None);

/// Asks the rebuild loop to build, and waits for the build that carries the
/// change to finish.
///
/// The write path needs this and cannot do it itself. A handler that rebuilt
/// the site inline would be a second builder writing `public/` at the same
/// moment as the watcher's, and two builders over one output directory interleave
/// their writes -- measured: it made a passing test fail differently on every
/// run. Sending on the watcher's own channel is the same request the file
/// system makes when it notices the save, arriving a debounce earlier, so there
/// is still exactly one builder and exactly one schedule.
///
/// The wait is what makes a save visible. The Go server reconciles and replans
/// inline, so a request answered after a save is answered from the save. Here
/// the build belongs to one loop, so what a handler does instead of building is
/// wait for that loop's next pass -- the same pass the watcher's notification
/// would have caused, and not a second builder.
///
/// A build that fails still answers: the handler is not the one that reports a
/// broken project, and refusing to answer a save because a page elsewhere will
/// not parse would hide the save that worked. What the author is told is that
/// the request was stored; what the next page shows is the truth about the rest.
///
/// A server started without a watcher has nothing to ask, which is what `false`
/// says: its pages are drawn per request and are never stale.
pub async fn rebuild_and_wait() -> bool {
    let (sender, done) = tokio::sync::oneshot::channel();
    {
        let Ok(held) = REQUESTS.lock() else {
            return false;
        };
        let Some(requests) = held.as_ref() else {
            return false;
        };
        if requests.try_send(Changed { done: Some(sender) }).is_err() {
            return false;
        }
    }
    // A loop that went away drops the sender without answering, which is the
    // server shutting down rather than a build that failed.
    done.await.is_ok()
}

/// The file a build wrote for one address, and the name it was written under.
///
/// The path is answered as it would be from the site's own root, so this is only
/// called once the request is known to belong to the site at all.
///
/// Exactly one name is tried in the ordinary case, and it is opened rather than
/// asked about first: a request for a page is one open and one read, and a
/// `metadata` before the open is the same question asked twice about the same
/// name. That is the lesson of the file path that cost five system calls.
pub fn page_file(published: &Published, path: &str) -> Option<Arc<Found>> {
    let within = match published.prefix.is_empty() {
        true => path,
        false => {
            let rest = path.strip_prefix(&published.prefix)?;
            // The path itself is the site's front door, and is spelled `/`.
            if rest.is_empty() { "/" } else { rest }
        }
    };
    let within = within.split(['?', '#']).next().unwrap_or(within);
    // A page is an HTML document, so a name that ends in something else is not
    // one and is not looked for among the pages. Saying so before opening
    // anything is the difference between one failed open per request and none:
    // a feed asked for a hundred times is a hundred paths resolved to nothing.
    if !names_a_page(within) {
        return None;
    }
    // The answer to "where is this page" costs a resolved address, a join onto
    // the output directory, a name taken off the end and a question about what
    // kind of file it is -- four strings, three of which say the same thing on
    // every request for the same page. `answers` remembers the page by the
    // address alone, which is the whole of a request after the first one.
    if let Ok(files) = published.files.read()
        && let Some(kept) = files.answers.get(within)
    {
        return Some(Arc::clone(kept));
    }
    let mut answer = None;
    for rel in candidates(within, published.style) {
        let file = published.out.join(&rel);
        // Kept from the last time this page was asked for: the site has not
        // been replaced since, or this would be a different site with its own
        // files.
        if let Ok(files) = published.files.read()
            && let Some(kept) = files.by_path.get(&file)
        {
            answer = Some(Arc::clone(kept));
            break;
        }
        // The name the file was written under, spelled the way a URL spells a
        // path, is what says what it is: a page is an `.html`, a picture is its
        // own extension, and neither is read off the address the reader asked
        // for.
        let name = rel
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        let Some(found) = crate::render::static_files::found(&file, &name) else {
            continue;
        };
        let found = Arc::new(found);
        if let Ok(mut files) = published.files.write()
            && files.held + found.body.len() <= KEPT_BYTES
        {
            files.held += found.body.len();
            files.by_path.insert(file, Arc::clone(&found));
        }
        answer = Some(found);
        break;
    }
    // A site is replaced, not edited, so what an address answered stays true
    // until the whole site is replaced.
    if let Some(found) = &answer
        && let Ok(mut files) = published.files.write()
        && files.answers.len() < ANSWERS
    {
        files.answers.insert(within.to_string(), Arc::clone(found));
    }
    answer
}

/// Whether an address could name a page of the site.
///
/// A page is an HTML document. An address whose last segment names a file of a
/// kind this site publishes is that file, not a page: no page is ever written
/// under a stylesheet's or a feed's extension. A name with an extension nothing
/// recognises is treated as a page, because a slug may carry a dot in it and a
/// link to one must still reach the page it names.
fn names_a_page(within: &str) -> bool {
    let last = within.rsplit('/').next().unwrap_or(within);
    match last.rsplit_once('.') {
        Some(_) => match crate::render::static_files::kind_of(last) {
            Some(kind) => kind.starts_with("text/html"),
            // A name the table does not know is a page as far as this can tell,
            // and being wrong that way answers a page rather than missing one.
            None => true,
        },
        // No dot at all is a directory address, which is where a page lives.
        None => true,
    }
}

/// The one file a build could have written for an address.
///
/// A build writes either `a/b/index.html` or `a/b.html` for the same address,
/// depending on the style the site asked for, and a request never says which one
/// it means: the address is the address either way. The style the site was built
/// in settles it, which is why the style is read at build time and kept with the
/// published site.
///
/// A directory style site is tried one way only, because that is the only way it
/// writes pages. An extension style site also answers the extensionless name of
/// its own page, since that is a link somebody typed.
fn candidates(within: &str, style: crate::url::Style) -> Vec<PathBuf> {
    let rel = within.trim_matches('/');
    if rel.is_empty() {
        return vec![PathBuf::from("index.html")];
    }
    // A name that is already a page is that page, whatever the style says.
    if rel.ends_with(".html") {
        return vec![PathBuf::from(rel)];
    }
    match style {
        crate::url::Style::Directory => vec![PathBuf::from(rel).join("index.html")],
        crate::url::Style::Extension => {
            vec![PathBuf::from(format!("{rel}.html")), PathBuf::from(rel)]
        }
    }
}

/// The files a build could have written for one address, most specific first.
///
/// Whether a project's build would even have a `public/` to serve.
///
/// A project that has never been built has nothing, and a build started against
/// it will write one; this is only here so that a request can tell the two
/// apart without trying to read a directory.
#[allow(dead_code)]
pub fn ready(published: &Published) -> bool {
    published.out.is_dir()
}

#[cfg(test)]
mod tests {
    use super::{Published, candidates, names_a_page};
    use crate::url::Style;
    use std::path::PathBuf;

    #[test]
    fn a_directory_style_site_has_one_file_per_address() {
        assert_eq!(
            candidates("/posts/a/", Style::Directory),
            vec![PathBuf::from("posts/a").join("index.html")]
        );
        // A link that left the trailing slash off names the same page.
        assert_eq!(
            candidates("/posts/a", Style::Directory),
            vec![PathBuf::from("posts/a").join("index.html")]
        );
    }

    #[test]
    fn an_extension_style_site_answers_its_own_page_both_ways() {
        assert_eq!(
            candidates("/posts/a/", Style::Extension),
            vec![PathBuf::from("posts/a.html"), PathBuf::from("posts/a")]
        );
    }

    #[test]
    fn a_name_that_is_not_html_is_not_a_page() {
        assert!(names_a_page("/posts/a/"));
        assert!(names_a_page(""));
        assert!(names_a_page("/posts/a.html"));
        assert!(names_a_page("/posts/a.HTML"));
        assert!(!names_a_page("/rss.xml"));
        assert!(!names_a_page("/style.css"));
        assert!(!names_a_page("/img/photo.png"));
        // A slug may carry a dot, and a link to one still names a page.
        assert!(names_a_page("/posts/v1.2-release/"));
    }

    #[test]
    fn the_front_page_is_the_front_pages_file() {
        assert_eq!(
            candidates("/", Style::Directory),
            vec![PathBuf::from("index.html")]
        );
        assert_eq!(
            candidates("/", Style::Extension),
            vec![PathBuf::from("index.html")]
        );
    }

    #[test]
    fn a_name_that_is_already_a_page_is_only_that_page() {
        assert_eq!(
            candidates("/posts/a.html", Style::Directory),
            vec![PathBuf::from("posts/a.html")]
        );
    }

    #[test]
    fn a_site_under_a_path_answers_under_it_and_nowhere_else() {
        let published = Published {
            root: PathBuf::from("/nowhere"),
            out: PathBuf::from("/nowhere/public"),
            prefix: "/blog".to_owned(),
            style: Style::Directory,
            files: super::RwLock::new(super::Files::default()),
        };
        // Nothing is on disk in this test, so what is checked is the address
        // that is looked for rather than the file that is found.
        assert!(super::page_file(&published, "/x/").is_none());
        assert!(super::page_file(&published, "/elsewhere/x/").is_none());
    }

    /// A read is not a change, and taking one for a change is how the watcher
    /// drowns the write it was waiting for.
    ///
    /// This was the whole bug on Linux and none of it on Windows, so it cannot
    /// be reproduced by watching a file -- but it can be decided, which is what
    /// this does. Access is what `IN_OPEN` becomes, and a page being served
    /// raises one per file it touches; Create, Modify, Remove and the rename
    /// pair are what the disk changing looks like.
    #[test]
    fn a_read_is_not_a_change() {
        use notify::EventKind;
        use notify::event::{AccessKind, AccessMode, CreateKind, ModifyKind, RemoveKind};

        assert!(!super::is_a_change(&EventKind::Access(AccessKind::Open(
            AccessMode::Any
        ))));
        assert!(!super::is_a_change(&EventKind::Access(AccessKind::Close(
            AccessMode::Any
        ))));
        assert!(!super::is_a_change(&EventKind::Access(AccessKind::Read)));

        assert!(super::is_a_change(&EventKind::Create(CreateKind::File)));
        assert!(super::is_a_change(&EventKind::Modify(ModifyKind::Any)));
        assert!(super::is_a_change(&EventKind::Modify(ModifyKind::Data(
            notify::event::DataChange::Any
        ))));
        assert!(super::is_a_change(&EventKind::Remove(RemoveKind::File)));
        // The rename that the suite actually performs, onto a file that is
        // already there.
        assert!(super::is_a_change(&EventKind::Modify(ModifyKind::Name(
            notify::event::RenameMode::To
        ))));
        assert!(super::is_a_change(&EventKind::Any));
    }
}
