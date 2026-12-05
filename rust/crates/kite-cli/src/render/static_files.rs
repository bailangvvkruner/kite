//! The files a build would copy rather than render.
//!
//! A site is not only its pages. A theme brings stylesheets and a script, a
//! project brings its own `static/` tree and whatever an author dropped beside
//! a page in a bundle, and a build copies all of it into `public/` as it is.
//! A server that only answered pages would be a server whose site looks broken
//! the moment a theme stops inlining its CSS -- and whose preview disagreed
//! with the site it is a preview of.
//!
//! The order below is the order a build copies in, so a file that exists twice
//! is answered from the same place it would have been published from:
//!
//! 1. a page bundle's own files, under the address the page went to;
//! 2. the project's `static/`;
//! 3. the theme's `static/`;
//! 4. the theme's `assets/`, under `assets/`;
//! 5. a plugin's assets, under the plugin's own directory.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::account::{RangeError, scan_etag, wanted};
use crate::render::site::Site;
use crate::theme;

/// The name a file is kept under, so that a cache can ask whether it still
/// holds this one.
const NO_STORE: &str = "no-store";

/// One file of the site that a build would copy.
pub struct Found {
    /// The name it answers under, which is what decides whether compressing it
    /// is worth anything.
    pub body_name: String,
    /// The bytes as they are on disk.
    ///
    /// Shared rather than copied, because the same bytes answer every request
    /// for the file: handing them to a response is a count going up, and the
    /// forty kilobytes a stylesheet costs are copied only once, when the socket
    /// takes them. A `Vec` here would mean one full copy per request to keep
    /// this one whole.
    pub body: axum::body::Bytes,
    /// What to say it is, taken from its name; empty leaves it unsaid, and the
    /// transport decides.
    pub content_type: String,
    /// When it was last written, in seconds since the epoch.
    pub modified: Option<i64>,
    /// When it was last written, to the nanosecond.
    ///
    /// A second is the unit a date header is written in, and a file written
    /// twice in one second is two files a header cannot tell apart. What names
    /// this version of the file is this, which is why a page can be sent with a
    /// name a reader may hand back.
    pub stamp: Option<u128>,
    /// The body as each compression sends it, by the encoding's name.
    ///
    /// Compressed once, because the same bytes compress to the same bytes: a
    /// stylesheet squeezed on every request is a stylesheet squeezed once per
    /// reader, and squeezing is the most expensive thing this file does.
    packed: Mutex<HashMap<&'static str, axum::body::Bytes>>,
    /// The two header values that describe this version of the file, made once.
    ///
    /// Both are the same string on every request for the same file, and both
    /// cost a format and an allocation to make: the name is a length and an
    /// instant written in hex, and the date is a calendar worked out from a
    /// count of seconds. A page is a thousand of these an instant, so the
    /// strings are made when the file is read and handed over as they are.
    headers: OnceLock<FoundHeaders>,
}

/// The headers a file is described by, worked out once.
///
/// Kept as header values so that handing one to a request is a count going up
/// rather than the name or the calendar being made again: neither changes while
/// the file does not. The type is not kept here at all -- it is borrowed from
/// the table by name, which is one copy and no count.
pub(crate) struct FoundHeaders {
    /// The name this version of the file answers under, when it has one.
    pub etag: Option<HeaderValue>,
    /// The instant it was written, as an HTTP date, when it has one.
    pub last_modified: Option<HeaderValue>,
}

impl FoundHeaders {
    /// The name as a bare string, for comparing against what a caller asked.
    pub fn etag_str(&self) -> Option<&str> {
        self.etag.as_ref().and_then(|value| value.to_str().ok())
    }
}

impl Found {
    /// The body as `encoding` sends it, compressed the first time it is asked
    /// for.
    fn packed(&self, encoding: crate::render::encode::Encoding) -> axum::body::Bytes {
        let mut packed = self
            .packed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(bytes) = packed.get(encoding.name()) {
            return bytes.clone();
        }
        let bytes = axum::body::Bytes::from(crate::render::encode::encode(&self.body, encoding));
        packed.insert(encoding.name(), bytes.clone());
        bytes
    }

    /// The headers this file answers with, made the first time it is asked for.
    pub(crate) fn headers(&self, named: bool) -> &FoundHeaders {
        self.headers.get_or_init(|| FoundHeaders {
            etag: match (named, self.stamp) {
                (true, Some(stamp)) => {
                    HeaderValue::from_str(&format!("W/\"{:x}-{stamp:x}\"", self.body.len())).ok()
                }
                _ => None,
            },
            last_modified: self.modified.and_then(|unix| http_date(unix).parse().ok()),
        })
    }
}

/// How much of the project's static files is kept between requests.
///
/// The budget is for the whole of them rather than for each: what makes a read
/// worth avoiding is that the same file answers many requests, and a
/// photograph's address is linked from every page that shows it. Sizing the
/// limit per file got the one case that matters most backwards -- a picture
/// larger than the limit was read again on every request, which is the read
/// this cache exists to avoid.
///
/// What is not kept is a file that would take the total past the budget, and
/// it is dropped rather than evicting something: a project whose pictures
/// exceed it is served from the disk, correctly and slowly, and guessing which
/// picture an author will ask for next is not a guess worth making.
const KEPT: u64 = 32 << 20;

impl Site {
    /// The file the site has at this path, when the path names one a build
    /// would copy.
    ///
    /// The path is read the way Go's `path.Clean` reads a request's, which is
    /// also what keeps a request from walking out of the project: `..` is
    /// resolved before anything is opened, and a path that leaves the root
    /// names nothing at all.
    pub(crate) fn static_file(&self, path: &str) -> Option<Arc<Found>> {
        let path = path.split(['?', '#']).next().unwrap_or(path);
        let within = path.strip_prefix(self.prefix())?;
        let rel = clean(within)?;

        // A bundle's own files come first: their address depends on where the
        // page went, so nothing else can know it.
        if let Some(source) = self.bundle_file(&rel)
            && let Some(found) = self.held(&self.root().join(source), &rel)
        {
            return Some(found);
        }
        for root in self.static_roots() {
            if let Some(found) = self.held(&root.join(&rel), &rel) {
                return Some(found);
            }
        }
        None
    }

    /// One file, read once until the project is read again.
    ///
    /// A file that has not changed is the same bytes on every request, and
    /// asking the file system for them again costs two orders of magnitude more
    /// than handing over what was already read: opening a file is the expensive
    /// part, not the bytes. The site is read again whenever one of its files
    /// changes, and this cache goes with it.
    ///
    /// A big file is not kept: a project's photographs are the one thing that
    /// can be larger than the whole of the rest of it, and a page of them would
    /// be held in memory to save a read that happens once per picture.
    fn held(&self, path: &Path, rel: &str) -> Option<Arc<Found>> {
        if rel.is_empty() {
            return None;
        }
        if let Ok(files) = self.files().read()
            && let Some(found) = files.get(path)
        {
            return Some(Arc::clone(found));
        }
        let found = Arc::new(read(path, rel)?);
        // Counted before it is stored, and only stored if the whole of the kept
        // files still fits: the read has already been paid for either way, and
        // what is being decided is whether the next one is.
        let weight = found.body.len() as u64;
        if let Ok(mut files) = self.files().write()
            && self.kept().load(std::sync::atomic::Ordering::Relaxed) + weight <= KEPT
        {
            self.kept()
                .fetch_add(weight, std::sync::atomic::Ordering::Relaxed);
            files.insert(path.to_path_buf(), Arc::clone(&found));
        }
        Some(found)
    }

    /// The files in the project's `static/`, which is the one root a project
    /// owns itself.
    ///
    /// Worked out once for the site rather than once per request: the answer is
    /// the same for every request the site answers, and building it means a
    /// `Vec`, a `PathBuf` for each root, and the joins that go with them --
    /// three allocations to say what has not changed since the last request
    /// said it.
    fn static_roots(&self) -> &[Root] {
        self.roots().get_or_init(|| {
            let mut roots = vec![Root::Plain(self.root().join("static"))];
            let theme = theme::DIR;
            let name = &self.config().theme.name;
            if name != theme::BUILTIN {
                let dir = self.root().join(theme).join(name);
                roots.push(Root::Plain(dir.join("static")));
                roots.push(Root::Under(dir.join("assets"), "assets".to_owned()));
            }
            for id in &self.config().plugins.enabled {
                let assets = self
                    .root()
                    .join(crate::plugin::DIR)
                    .join(id)
                    .join(crate::plugin::ASSETS);
                roots.push(Root::Under(assets, format!("{}/{id}", crate::plugin::DIR)));
            }
            roots
        })
    }

    /// Where a bundle's file lives in the project, when this path is one.
    fn bundle_file(&self, rel: &str) -> Option<String> {
        self.bundles().get(rel).cloned()
    }

    /// What each page bundle publishes beside its page, by output path.
    ///
    /// It is worked out once per site, because it is a walk of every bundle and
    /// a request for one picture would otherwise cost the walk of all of them.
    pub(crate) fn bundles(&self) -> &BTreeMap<String, String> {
        self.published().get_or_init(|| {
            let mut out = BTreeMap::new();
            for page in self.pages() {
                let dir = page.item.locator.as_str();
                let Ok(files) = kite_site::bundle::files(self.root(), dir) else {
                    continue;
                };
                // Where the page's own output directory is, which is where its
                // bundle's files are published.
                let parent = match page.output.rfind('/') {
                    Some(at) => &page.output[..at],
                    None => "",
                };
                for file in files {
                    let target = match parent.is_empty() {
                        true => file.name.clone(),
                        false => format!("{parent}/{}", file.name),
                    };
                    out.insert(target, file.path);
                }
            }
            out
        })
    }
}

/// One place files are copied from, and the prefix its paths are published
/// under.
pub(crate) enum Root {
    /// The root itself.
    Plain(PathBuf),
    /// A root whose contents are published under a prefix, as a theme's
    /// `assets/` or a plugin's `plugins/<id>/` is.
    Under(PathBuf, String),
}

impl Root {
    fn join(&self, rel: &str) -> PathBuf {
        match self {
            Root::Plain(dir) => join(dir, rel),
            Root::Under(dir, prefix) => match rel
                .strip_prefix(prefix.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
            {
                Some(rest) => join(dir, rest),
                // Named under another prefix, this root has nothing to say.
                None => PathBuf::new(),
            },
        }
    }
}

/// A path under a root, or nothing when the root is not the one being asked.
fn join(root: &Path, rel: &str) -> PathBuf {
    // An empty path is the "not mine" answer above, and is not opened.
    if rel.is_empty() {
        return PathBuf::new();
    }
    root.join(rel)
}

/// One file, read from disk, when it is one.
///
/// This is what a page the build wrote is answered with: the bytes on disk, the
/// name they are described by, and the instant they were written. Nothing is
/// kept here -- a published site is the build's cache, and copying its pages
/// into a second one would be a cache of a cache.
pub(crate) fn found(path: &Path, rel: &str) -> Option<Found> {
    read(path, rel)
}

/// Reads one file, when it is one: a directory is not a file a build copies,
/// and a file that cannot be read is answered as absent rather than as an
/// error, because the next root may have it.
///
/// It is opened once and asked about through the handle it was opened with:
/// a path is the expensive thing to name on Windows, and asking the same path
/// twice for the same file costs more than the read itself.
fn read(path: &Path, rel: &str) -> Option<Found> {
    if rel.is_empty() {
        return None;
    }
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if meta.is_dir() {
        return None;
    }
    // A file is read whole: a page's picture is small enough that seeking it
    // would cost more than holding it.
    let mut body = Vec::with_capacity(meta.len() as usize);
    file.read_to_end(&mut body).ok()?;
    Some(Found {
        body_name: rel.to_owned(),
        body: axum::body::Bytes::from(body),
        content_type: content_type(rel),
        modified: changed(&meta),
        stamp: stamped(&meta),
        packed: Mutex::new(HashMap::new()),
        headers: OnceLock::new(),
    })
}

/// When a file was last written, in whole seconds.
fn changed(meta: &std::fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs() as i64)
}

/// When a file was last written, to the nanosecond.
///
/// The same instant the seconds above say, said finely enough to tell two
/// writes in one second apart. A platform that keeps no such record makes the
/// two edits one file, which is the worst it can do: a reader that asked
/// whether it still holds the one it has is told it might.
fn stamped(meta: &std::fs::Metadata) -> Option<u128> {
    meta.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_nanos())
}

/// What a file is, from its name.
///
/// The table is the Go side's `mime.TypeByExtension` as it answers on the
/// machines this is built for: a browser decides whether to show a file or
/// download it by this, so it is part of what a visitor sees.
pub(crate) fn content_type(rel: &str) -> String {
    match kind_of(rel) {
        Some(kind) => kind.to_owned(),
        None => String::new(),
    }
}

/// What a name says a file is, borrowed from the table rather than copied out
/// of it.
///
/// Every page request asks this question about the name it was given, and a
/// table whose answers are already `'static` has no reason to hand back a new
/// string: the copy is one allocation per request to say what a lookup already
/// said.
pub(crate) fn kind_of(rel: &str) -> Option<&'static str> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let at = name.rfind('.')?;
    // The table is keyed in lowercase, and a name that is already lowercase --
    // which is every name a build writes -- is looked up without making one.
    let ext = &name[at..];
    match ext.bytes().any(|byte| byte.is_ascii_uppercase()) {
        true => types().get(ext.to_ascii_lowercase().as_str()).copied(),
        false => types().get(ext).copied(),
    }
}

/// The extension table.
///
/// Go reads `mime.TypeByExtension` from two places: a table it carries, and --
/// on Windows, which is where a Kite site is edited -- the `Content Type` of
/// every extension registered under `HKEY_CLASSES_ROOT`. The registry wins
/// where the two disagree, which is why `.csv` is a spreadsheet and `.zip` is
/// `application/x-zip-compressed` here, and why an extension the table does not
/// name (`.woff2`, `.ttf`, `.br`) has no type at all.
///
/// This is that table as it answers on the machine the parity tests were
/// written against. A file whose kind is not here is served without one, which
/// every browser sniffs rather than refuses.
static TYPES: OnceLock<BTreeMap<&'static str, &'static str>> = OnceLock::new();

fn types() -> &'static BTreeMap<&'static str, &'static str> {
    TYPES.get_or_init(|| {
        let mut table = BTreeMap::new();
        for (ext, kind) in [
            (".apng", "image/apng"),
            (".avif", "image/avif"),
            (".bmp", "image/bmp"),
            (".css", "text/css; charset=utf-8"),
            (".csv", "application/vnd.ms-excel"),
            (".flac", "audio/x-flac"),
            (".gif", "image/gif"),
            (".gz", "application/x-gzip"),
            (".htm", "text/html; charset=utf-8"),
            (".html", "text/html; charset=utf-8"),
            (".ico", "image/x-icon"),
            (".jpeg", "image/jpeg"),
            (".jpg", "image/jpeg"),
            (".js", "text/javascript; charset=utf-8"),
            (".json", "application/json"),
            (".m4a", "audio/mp4"),
            (".md", "text/markdown; charset=utf-8"),
            (".mjs", "text/javascript; charset=utf-8"),
            (".mov", "video/quicktime"),
            (".mp3", "audio/mpeg"),
            (".mp4", "video/mp4"),
            (".oga", "audio/ogg"),
            (".ogg", "audio/ogg"),
            (".ogv", "video/ogg"),
            (".opus", "audio/ogg"),
            (".pdf", "application/pdf"),
            (".png", "image/png"),
            (".svg", "image/svg+xml"),
            (".tar", "application/x-tar"),
            (".tif", "image/tiff"),
            (".tiff", "image/tiff"),
            (".txt", "text/plain; charset=utf-8"),
            (".vtt", "text/vtt; charset=utf-8"),
            (".wasm", "application/wasm"),
            (".wav", "audio/wav"),
            (".webm", "video/webm"),
            (".webp", "image/webp"),
            (".xml", "text/xml; charset=utf-8"),
            (".zip", "application/x-zip-compressed"),
        ] {
            table.insert(ext, kind);
        }
        table
    })
}

/// Reads a path the way Go's `path.Clean` reads one, and refuses one that
/// leaves the site.
///
/// The two are the same walk: empty and `.` segments are dropped and `..`
/// undoes the one before it. A path that climbs above the site is not a path
/// within it, and answering as though no such file existed is the only safe
/// thing to do with it.
fn clean(path: &str) -> Option<String> {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                // One step above the site's root is outside it.
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    Some(segments.join("/"))
}

/// What a reader is allowed to do with what it was given.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Freshness {
    /// A file the site publishes as it is.
    ///
    /// Go answers these `no-store`, and a byte-for-byte port answers them the
    /// same way: a copy a browser kept would be a stylesheet the author has
    /// since replaced, and the Go side decided that the price of asking again
    /// is worth paying on every load.
    NoStore,
    /// A page a build wrote, which is a file like any other.
    ///
    /// It has a name — how long it is and the instant it was written — and a
    /// date, so a reader may keep it and ask whether it still is that file.
    /// The answer is a `304` when it is, which is two dozen bytes instead of
    /// twenty kilobytes, and the site is none the staler for it: a page whose
    /// file changed has another name.
    ByName,
}

/// Answers for one file, the way Go's `serveStatic` answers for one.
///
/// The shape of the answer is Go's, in this order:
///
/// 1. `Vary: Accept-Encoding`, always -- the answer depends on the asking even
///    when this one took nothing;
/// 2. `Content-Encoding` and a compressed body, when the file is text-like,
///    big enough to be worth it, and the asking takes a compression -- and not
///    when a document is about to be edited by the server: see
///    [crate::render::Sent];
/// 3. `http.ServeContent` over those bytes, which decides the range, the
///    status, `Content-Type`, `Last-Modified` and `Content-Length`.
///
/// A range is answered as a part of the *compressed* bytes, which is what Go
/// does and what a browser expects: the encoding is a layer over the file, and
/// the range names the bytes of the layer the browser reads.
pub(crate) fn served(
    file: &Found,
    method: &Method,
    headers: &HeaderMap,
    freshness: Freshness,
    sent: crate::render::Sent,
) -> Response {
    // A `Content-Type` already set is kept and never sniffed; the table answers
    // by the name, which for a site's file is always its extension.
    //
    // A document the server is about to edit is not compressed: the bytes it
    // sends are the ones the edit goes into, and there is no decompression
    // anywhere here to put a page back together. Everything else -- a
    // stylesheet, a picture, a feed -- is finished here whatever a page is sent
    // as, so the only name that takes the second arm is an HTML one.
    let as_is = matches!(sent, crate::render::Sent::AsIs)
        && crate::render::encode::is_document(&file.body_name);
    let encoding = match (as_is, crate::render::encode::text_like(&file.body_name)) {
        (true, _) => crate::render::encode::Encoding::Identity,
        (false, true) => crate::render::encode::negotiate(text(headers, "accept-encoding")),
        (false, false) => crate::render::encode::Encoding::Identity,
    };
    // The bytes are shared with the cache rather than copied out of it: the
    // same bytes answer the next request, and counting one reference costs
    // nothing while copying forty kilobytes costs a few microseconds. The copy
    // that remains is the one the socket does, and it is the only one that has
    // to happen.
    let mut body = file.body.clone();
    let mut compressed = false;
    if encoding != crate::render::encode::Encoding::Identity
        && body.len() >= crate::render::encode::WORTH_COMPRESSING
    {
        body = file.packed(encoding);
        compressed = true;
    }

    // The frame a file is described in, before any question about whether to
    // send it is asked. Go's `serveStatic` sets what it knows first and only
    // then calls `ServeContent`, so a `304` or a `412` answers with the headers
    // the `200` would have had, less the ones it takes away -- and less the one
    // that says ranges are taken, which Go sets only once it is going to send
    // something.
    let kept = match freshness {
        Freshness::NoStore => NO_STORE,
        // Kept, but checked before it is used: the check is what turns a
        // twenty-kilobyte page into a two-dozen-byte answer.
        Freshness::ByName => "no-cache",
    };
    let named = match (freshness, file.stamp) {
        (Freshness::ByName, Some(_)) => true,
        // A file with no instant to be named by, and a file that was not given
        // a name to be asked by, are both answered by their date.
        _ => false,
    };
    // Made once per file rather than once per request: the name is a length and
    // an instant in hex, and the date is a calendar worked out from a count of
    // seconds. Neither changes while the file does not.
    let described = file.headers(named);
    let named = described.etag_str();
    // The kind is borrowed straight from the table, so saying it is one copy
    // into this answer rather than a reference to bytes every thread shares.
    let kind = match file.content_type.is_empty() {
        true => None,
        false => crate::render::static_files::kind_of(&file.body_name),
    };
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CACHE_CONTROL, kept)
        .header(header::VARY, "Accept-Encoding");
    if let Some(name) = &described.etag {
        builder = builder.header(header::ETAG, name.clone());
    }
    if let Some(kind) = kind {
        builder = builder.header(header::CONTENT_TYPE, kind);
    }
    if let Some(modified) = &described.last_modified {
        builder = builder.header(header::LAST_MODIFIED, modified.clone());
    }
    if compressed {
        builder = builder.header(header::CONTENT_ENCODING, encoding.name());
    }

    // The two conditions that turn on a name. A file that was not given one --
    // everything a site publishes as it is -- fails `If-Match` and passes
    // `If-None-Match`, because a name this file does not have is never this
    // file's name. That is what Go's `ServeContent` does when it has no ETag,
    // and it is why a static file answers no `304` for a name it never had.
    //
    // The instant a `If-Unmodified-Since` is compared against is the second the
    // file was written, which is already known: writing it out as a date and
    // reading the date back would answer the same second, having spent a
    // format and a parse to say so.
    let stamp = file.modified;
    if let Some(asked) = non_empty(text(headers, "if-match"))
        && !names_this(asked, named)
    {
        return builder
            .status(StatusCode::PRECONDITION_FAILED)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    if let Some(asked) = non_empty(text(headers, "if-unmodified-since"))
        && let (Some(here), Some(then)) = (stamp, parse_http_date(asked))
        && here > then
    {
        return builder
            .status(StatusCode::PRECONDITION_FAILED)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    // What a `304` says: nothing about the body, since it has none, and the
    // date and the name only when they are what a cache could tell it by. Go's
    // `writeNotModified` is the list.
    let untouched = || {
        let mut builder = Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::CACHE_CONTROL, kept)
            .header(header::VARY, "Accept-Encoding");
        if let Some(name) = &described.etag {
            builder = builder.header(header::ETAG, name.clone());
        }
        if let Some(modified) = &described.last_modified {
            builder = builder.header(header::LAST_MODIFIED, modified.clone());
        }
        builder
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
    };
    if let Some(asked) = non_empty(text(headers, "if-none-match")) {
        if names_this(asked, named) {
            return untouched();
        }
    } else if let Some(asked) = non_empty(text(headers, "if-modified-since"))
        && matches!(method, &Method::GET | &Method::HEAD)
        && let (Some(here), Some(then)) = (stamp, parse_http_date(asked))
        && here <= then
    {
        return untouched();
    }

    // A range is answered only while the caller's own range still names this
    // file: a part of a file that has since changed is not a part of the one
    // that replaced it. `If-Range` may also name a date, which is the time the
    // file last changed.
    let mut asked_range = text(headers, "range");
    if !asked_range.is_empty()
        && let Some(condition) = non_empty(text(headers, "if-range"))
        && scan_etag(condition).is_none()
        && parse_http_date(condition) != stamp
    {
        asked_range = "";
    }

    let size = body.len();
    let span = match non_empty(asked_range).map(|range| wanted(range, size)) {
        // A range this server cannot read is not one it can send anything of,
        // and Go's `serveError` drops what described the file when it says so.
        Some(Err(RangeError::Malformed)) => return unsatisfied("invalid range", None),
        // An empty file is answered whole rather than refused: some clients
        // range every request they make to cap the answer, and a request for
        // nothing of nothing is not a mistake.
        Some(Err(RangeError::NotOverlapping)) if size == 0 => None,
        Some(Err(RangeError::NotOverlapping)) => {
            return unsatisfied("invalid range: failed to overlap", Some(size));
        }
        Some(Ok(span)) => span,
        None => None,
    };

    let mut length = size;
    let part = span.is_some();
    builder = builder.header(header::ACCEPT_RANGES, "bytes");
    if let Some(span) = span {
        builder = builder.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!(
                "bytes {}-{}/{size}",
                span.start,
                span.start + span.length - 1
            ),
        );
        // A part names a slice of the same bytes rather than a copy of them:
        // the file is one allocation and a range is a window on it.
        body = body.slice(span.start..span.start + span.length);
        length = span.length;
    }
    // A file sent compressed is sent whole, and the length of a compression of
    // it is only known once it is done -- which Go leaves the header off for in
    // that case. A part of one is a known length either way.
    if part || !compressed {
        builder = builder.header(header::CONTENT_LENGTH, length.to_string());
    }
    if method == Method::HEAD {
        body = axum::body::Bytes::new();
    }
    builder
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Whether a list of names is `*`, which is every name there is.
fn asks_for_anything(list: &str) -> bool {
    list.trim_start().starts_with('*')
}

/// Whether a list of names includes this file's.
///
/// `*` is every name there is. A file without a name of its own — everything a
/// site publishes as it is — is named by nothing, which is what a condition that
/// asks for one is told.
///
/// The comparison holds on to the quotes: a name is a token as written, and a
/// list of them is compared as a list of them. A weak name (`W/"…"`) is the
/// same name as the strong one here, because what a compression does to the
/// bytes is not a different file.
fn names_this(list: &str, name: Option<&str>) -> bool {
    if asks_for_anything(list) {
        return true;
    }
    let Some(name) = name else {
        return false;
    };
    let bare = name.strip_prefix("W/").unwrap_or(name);
    list.split(',').any(|wanted| {
        let wanted = wanted.trim();
        wanted == name || wanted.strip_prefix("W/").unwrap_or(wanted) == bare
    })
}

/// A header's value, when it has one.
fn non_empty(value: &str) -> Option<&str> {
    match value.is_empty() {
        true => None,
        false => Some(value),
    }
}

/// A date as an HTTP header writes one, read back.
///
/// The three shapes a header may use are the three HTTP/1.1 allows: the one
/// this server writes, the one an older cache writes, and the one C's `asctime`
/// writes.
fn parse_http_date(text: &str) -> Option<i64> {
    let text = text.trim();
    for layout in [
        "%a, %d %b %Y %H:%M:%S GMT",
        "%A, %d-%b-%y %H:%M:%S GMT",
        "%a %b %e %H:%M:%S %Y",
    ] {
        if let Ok(stamp) = chrono::NaiveDateTime::parse_from_str(
            text.trim_end_matches(" GMT"),
            layout.trim_end_matches(" GMT"),
        ) {
            return Some(stamp.and_utc().timestamp());
        }
    }
    None
}

/// One header, as it reads.
fn text<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
}

/// A range that names no part of the file, in Go's words.
///
/// The name a cache might have kept the file under is dropped with it: an
/// answer saying what cannot be sent is not the file, and a cache told to keep
/// it would keep it for as long as it keeps the file (`serveError` in Go's
/// `net/http` deletes the same names).
fn unsatisfied(text: &str, size: Option<usize>) -> Response {
    let mut builder = Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        // `serveError` drops what described the file, and `Vary` is not one of
        // those: the answer still depends on what the asking said it would take.
        .header(header::VARY, "Accept-Encoding")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(size) = size {
        builder = builder.header(header::CONTENT_RANGE, format!("bytes */{size}"));
    }
    builder
        .body(Body::from(format!("{text}\n")))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// A time as an HTTP date, which is the only shape a date header has.
fn http_date(unix: i64) -> String {
    crate::render::time::instant(unix)
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name is matched as the token it was written as, and a name a file does
    /// not have never matches.
    #[test]
    fn a_condition_names_this_file_or_it_does_not() {
        let name = Some("W/\"5a0a-18eb7c48ccdab0ac\"");
        assert!(names_this("W/\"5a0a-18eb7c48ccdab0ac\"", name));
        assert!(names_this("\"5a0a-18eb7c48ccdab0ac\"", name));
        assert!(names_this("W/\"1-2\", W/\"5a0a-18eb7c48ccdab0ac\"", name));
        assert!(names_this("*", name));
        assert!(!names_this("W/\"5a0a-18eb7c48ccdab0ad\"", name));
        // A file with no name of its own is named by nothing but `*`, which is
        // what makes a static file fail `If-Match` and pass `If-None-Match`.
        assert!(!names_this("\"anything\"", None));
        assert!(names_this("*", None));
    }

    /// The instant `If-Unmodified-Since` is compared against is the second the
    /// file was written, which is what writing that second out as a date and
    /// reading the date back would answer too.
    ///
    /// The round trip is what this replaced, and the reason it is worth a test
    /// is that it is invisible: a date header has one-second resolution, so a
    /// format-and-parse answers the same second for every file that was written
    /// outside a leap second.
    #[test]
    fn the_instant_a_date_names_is_the_instant_the_file_was_written() {
        for unix in [0_i64, 1, 1_700_000_000, 1_702_500_123, 2_000_000_000] {
            let written = http_date(unix);
            let parsed = parse_http_date(&written);
            assert_eq!(parsed, Some(unix), "{unix} written as {written:?}");
        }
    }

    /// A path is read the way Go's `path.Clean` reads it, and one that climbs
    /// above the site names no file at all.
    #[test]
    fn a_path_is_cleaned_and_may_not_climb_out() {
        assert_eq!(clean("/img/x.svg").as_deref(), Some("img/x.svg"));
        assert_eq!(clean("//img//x.svg").as_deref(), Some("img/x.svg"));
        assert_eq!(clean("/img/./x.svg").as_deref(), Some("img/x.svg"));
        assert_eq!(clean("/img/../img/x.svg").as_deref(), Some("img/x.svg"));
        // One step above the root is outside the site: `/static/../../etc/hosts`
        // climbs out on its second `..`, and is no file the site has.
        assert_eq!(clean("/../kite.yaml"), None);
        assert_eq!(clean("/static/../../etc/hosts"), None);
        // `..` may also be spelled by an escaped slash, which the transport has
        // already decoded by the time a path is read.
        assert_eq!(clean("/..%2fkite.yaml").as_deref(), Some("..%2fkite.yaml"));
    }

    /// A file is what its extension says it is, in Go's answers on this machine.
    #[test]
    fn a_file_is_what_its_extension_says() {
        assert_eq!(content_type("img/x.svg"), "image/svg+xml");
        assert_eq!(content_type("style.css"), "text/css; charset=utf-8");
        assert_eq!(content_type("notes.md"), "text/markdown; charset=utf-8");
        assert_eq!(content_type("x.zip"), "application/x-zip-compressed");
        assert_eq!(content_type("x.CSS"), "text/css; charset=utf-8");
        // An extension the machine has no type for is served without one rather
        // than guessed at: a browser sniffs it, which is what Go's answer makes
        // it do too.
        assert_eq!(content_type("font.woff2"), "");
        assert_eq!(content_type("plain"), "");
    }

    /// A date header is read back from the three shapes HTTP allows.
    #[test]
    fn a_date_is_read_in_the_shapes_http_writes_it() {
        let stamp = parse_http_date("Wed, 25 Nov 2026 17:30:42 GMT");
        assert!(stamp.is_some());
        assert_eq!(parse_http_date("Wednesday, 25-Nov-26 17:30:42 GMT"), stamp);
        assert_eq!(parse_http_date("Wed Nov 25 17:30:42 2026"), stamp);
        assert_eq!(parse_http_date("not a date"), None);
    }
}
