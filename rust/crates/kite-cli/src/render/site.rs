//! The site, as the pages of it are drawn.
//!
//! One reading of the project answers every page: `kite.yaml` for what the site
//! says about itself, the scanner for the items, and the theme for the markup
//! around them. A request then picks one page out of that, which is why serving
//! a page and building it are the same work done twice for different outputs.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::render::i18n::Words;
use crate::render::markdown::{self, Heading};
use crate::render::theme::Theme;
use crate::render::time::{self, Date};
use crate::url::Style;
use kite_site::config::{Any, Config};
use kite_site::scan;
use kite_site::term;
use kite_site::types::{self, Kind, Order};

/// What answering one path came to.
pub struct Answer {
    /// Whether the site has a page there.
    pub found: bool,
    pub html: String,
}

/// A project, read once.
pub struct Site {
    /// The directory the project was read from, which is also where the files
    /// beside the pages are.
    root: PathBuf,
    config: Config,
    kinds: Vec<Kind>,
    theme: Theme,
    pages: Vec<Page>,
    routes: HashMap<String, Route>,
    /// What each page bundle publishes beside its page, by output path; worked
    /// out when a file is first asked for, because it is a walk of every
    /// bundle and most requests want no file at all.
    published: OnceLock<BTreeMap<String, String>>,
    /// The feed and the sitemap, built once. They are drawn from the same
    /// pages every time, so a request that rebuilt them would be spending a
    /// millisecond to arrive at the bytes it already had.
    extras: OnceLock<BTreeMap<String, axum::body::Bytes>>,
    /// Static files already read, by the path they were read from. Emptying the
    /// cache when the site is read again is the whole of the invalidation.
    files: RwLock<HashMap<PathBuf, Arc<crate::render::static_files::Found>>>,
    /// The weight of everything in `files`, so that the budget is for the whole
    /// of the site's static files rather than for each of them.
    kept: std::sync::atomic::AtomicU64,
    /// Where a static file may be found, worked out once.
    roots: OnceLock<Vec<crate::render::static_files::Root>>,
    /// The path the site lives under, as in `https://example.com/blog`: empty
    /// for a site at the root of its host.
    prefix: String,
    /// How the site spells its links, which is also how a build spells the
    /// files it writes them to.
    style: Style,
    build_year: i32,
    taxonomies: Vec<String>,
    /// The files the scanner could not read, and the items the index would
    /// refuse, as the lines a build prints before it stops.
    problems: Vec<String>,
    /// When the next item dated later falls due, if one is waiting: the plan
    /// describes the site until then, and a deploy that needs to know when to
    /// run again is told this rather than looking for itself.
    next_due: Option<i64>,
    /// The enabled plugins' injections, in the order `plugins.enabled` names
    /// them: the order they are written into a page.
    injectors: Vec<crate::render::inject::Injector>,
    /// Enabled WASM plugin hook runners (`transform_markdown`, `transform_html`,
    /// `build_complete`), in `plugins.enabled` order.
    wasm_plugins: Vec<crate::wasm::PluginRunner>,
}

/// A page a path names.
enum Route {
    Home {
        page: i64,
    },
    List {
        kind: String,
        page: i64,
    },
    Taxonomy {
        name: String,
    },
    Term {
        taxonomy: String,
        term: String,
        page: i64,
    },
    Single(usize),
}

/// One item, with everything a page of it needs already worked out.
pub(crate) struct Page {
    pub item: Item,
    kind: Kind,
    url: String,
    /// The file a build writes the page as, which is where its bundle's own
    /// files are published beside.
    pub output: String,
    date: Option<Date>,
    excerpt: String,
    /// The opening of the item's own text, which is what a feed describes it by
    /// when the item does not describe itself.
    skim_excerpt: String,
    content: String,
    toc: Vec<Heading>,
    words: i64,
    minutes: i64,
    terms: Vec<Term>,
}

/// One of a page's terms, as a link to where it is filed.
struct Term {
    taxonomy: String,
    name: String,
    slug: String,
}

/// One page a build would write, and what a completion hook is told about it.
pub(crate) struct Planned {
    /// The address the page answers at, with the site's prefix.
    pub url: String,
    /// The file a build writes it as, which is also the plan's order.
    pub output: String,
    /// Whether it lists nothing, which is what keeps it out of a sitemap.
    pub empty: bool,
    pub title: String,
    /// The opening of the page's own text, which is what a feed shows of it
    /// when the item does not describe itself.
    pub excerpt: String,
    /// The item it draws, for the pages that draw one.
    pub item: Option<PlannedItem>,
}

/// The item behind one page, as a feed reads it.
pub(crate) struct PlannedItem {
    pub id: String,
    pub kind: String,
    pub published_at: Option<i64>,
    pub updated_at: i64,
    /// The item's own description, trimmed, or empty when it wrote none.
    pub description: String,
    /// The item's cover as it wrote it, or empty when it named none.
    pub cover: String,
    pub taxonomies: Vec<(String, Vec<String>)>,
}

impl PlannedItem {
    fn of(page: &Page) -> Self {
        Self {
            id: page.item.id.clone(),
            kind: page.item.kind.clone(),
            published_at: page.item.published_at,
            updated_at: page.item.updated_at,
            description: written(&page.item, "description"),
            cover: written(&page.item, "cover"),
            taxonomies: page.item.taxonomies.clone(),
        }
    }
}

/// The site in the cache, if it is the one `root` holds at `stamp`.
fn cached(cache: &Option<Held>, root: &Path, stamp: u64, drafts: bool) -> Option<Arc<Site>> {
    let (cached_root, cached_stamp, cached_drafts, site, _) = cache.as_ref()?;
    if cached_root == root && *cached_stamp == stamp && *cached_drafts == drafts {
        return Some(Arc::clone(site));
    }
    None
}

/// A site, the shape its files had when it was read, whether it was read with
/// the drafts in, and when that reading was last checked against the file
/// system.
///
/// The drafts are part of the key and not an afterthought: one server may show
/// a project with an unpublished page in it while another shows the same
/// project without one, and a cache that answered either from the other's
/// reading would put a draft on a public site -- or hide it from its author.
type Held = (PathBuf, u64, bool, Arc<Site>, Instant);

/// The site the last request read, and the shape its files had then.
///
/// A read lock, not a mutex: every request asks, and none of them changes
/// anything until a file does. A mutex would put every answer behind one
/// thread's turn at it, which is how a server that only reads ends up slower
/// than one that reads and writes.
static CACHE: OnceLock<RwLock<Option<Held>>> = OnceLock::new();

/// How long an answer is trusted without the file system being asked again.
///
/// It is a ceiling on how stale the site can be if the watcher misses a change,
/// not the usual wait: a save is seen by the watcher and never waits for it.
/// Ten milliseconds is shorter than the gap between a save and a reload, and
/// long enough that the project is checked once per rush of askings instead of
/// once per asking.
const RECHECK: Duration = Duration::from_millis(10);

/// When the project was last checked against the file system, in milliseconds
/// since `SHARED_FROM`.
///
/// Outside the lock on purpose: a reader that only wants to know whether the
/// check is due must not be queued behind the one doing it, and an atomic read
/// of a number is the whole of the question.
static LAST_LOOK: AtomicU64 = AtomicU64::new(0);
static SHARED_FROM: OnceLock<Instant> = OnceLock::new();

/// Milliseconds since the cache was first used, which is a clock that starts at
/// a known number and never goes back -- what `Instant` is for, in a shape an
/// atomic can hold.
fn millis() -> u64 {
    let from = SHARED_FROM.get_or_init(Instant::now);
    from.elapsed().as_millis() as u64
}

/// The watcher that keeps the cache honest, held so that it keeps running.
static WATCHING: OnceLock<notify::RecommendedWatcher> = OnceLock::new();

/// Starts watching `root`, once, if it is not already watched.
///
/// A watcher that cannot be started is not an error: the stamp still notices a
/// change, a little later. Said the other way, serving a stale page for ten
/// milliseconds is worse than the cost of asking, and much better than refusing
/// to serve at all because a directory could not be watched.
fn watch(root: &Path) {
    if WATCHING.get().is_some() {
        return;
    }
    let started = notify::recommended_watcher(|event: notify::Result<notify::Event>| {
        // Anything at all under the project is a reason to look again. What
        // changed is not interesting: the whole site is cheap to read, and
        // deciding which page a rename touched is a description of the
        // watcher's moods rather than of the site.
        if event.is_err() {
            return;
        }
        if let Some(cache) = CACHE.get() {
            *cache
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        }
        // The next request must not be answered from the cache on the strength
        // of a check that was made before this change.
        LAST_LOOK.store(0, Ordering::Relaxed);
    });
    let Ok(mut watcher) = started else {
        return;
    };
    {
        use notify::Watcher as _;
        // The project itself is not watched, only the five things a site is
        // drawn from. Watching the whole tree would make this server the
        // reason it re-reads: a build writes `public/`, a publish writes
        // `.git/`, and the index is kept in `.kite/` -- all of them inside the
        // project, none of them an input. A project without a folder of its
        // own is a project that has none of it, so a missing one is not an
        // error worth reporting.
        let _ = watcher.watch(&root.join("kite.yaml"), notify::RecursiveMode::NonRecursive);
        for folder in ["content", "themes", "i18n", "static", "layouts"] {
            let _ = watcher.watch(&root.join(folder), notify::RecursiveMode::Recursive);
        }
    }
    let _ = WATCHING.set(watcher);
}

/// What a project's files looked like a moment ago.
///
/// It is a stamp rather than a comparison: the question is not what changed,
/// only whether anything did. A page is written by replacing it, so its name,
/// its size, or the instant on it is different afterwards, and folding those
/// three together says "read it again" without reading a byte of it.
///
/// What is folded is what the site is drawn from -- the configuration, the
/// content, the themes, and the strings -- and not the whole directory: a build
/// writing `public/` must not make the server re-read the project it just read.
fn stamp(root: &Path) -> u64 {
    // FNV-1a: the point is to notice a difference, not to hide a secret.
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let fold = |hash: u64, bytes: &[u8]| {
        bytes.iter().fold(hash, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
        })
    };

    let mut paths = vec![(root.join("kite.yaml"), None)];
    // The same five things the watcher watches, so that a change it could not
    // report is still noticed here: a site is drawn from its configuration, its
    // content, its themes, its strings, its `static/` and its own layouts.
    let mut folders = vec![
        root.join("content"),
        root.join("themes"),
        root.join("i18n"),
        root.join("static"),
        root.join("layouts"),
    ];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            // What kind of thing this is, and how big, and when it changed, all
            // came back with the listing: asking the file system again for each
            // of them is what made a stamp cost a millisecond.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                paths.push((entry.path(), entry.metadata().ok()));
            }
        }
    }
    // Sorted, because a directory is read in whatever order the file system
    // keeps it in, and two ways of listing the same files must fold the same.
    paths.sort_by(|left, right| left.0.cmp(&right.0));

    let mut hash = OFFSET;
    for (path, listed) in paths {
        hash = fold(hash, path.to_string_lossy().as_bytes());
        // A file that went away is a difference too, and its name was already
        // folded: nothing more is said about it.
        let Ok(meta) = listed.map_or_else(|| std::fs::metadata(&path), Ok) else {
            continue;
        };
        hash = fold(hash, &meta.len().to_le_bytes());
        if let Ok(when) = meta.modified()
            && let Ok(since) = when.duration_since(std::time::UNIX_EPOCH)
        {
            hash = fold(hash, &since.as_nanos().to_le_bytes());
        }
    }
    hash
}

use kite_site::item::Item;

/// What a site is drawn with when it is being tried rather than published.
///
/// A preview is the whole site, planned and drawn the way a build would draw
/// it, only with another theme, another settings form or another address: the
/// project on disk is read, never written.
#[derive(Debug, Default)]
pub struct Variant {
    /// The theme to draw with; empty keeps the one the project names.
    pub theme: String,
    /// The settings to draw with; `None` keeps the stored ones.
    pub settings: Option<BTreeMap<String, Any>>,
    /// The address the site is published at; empty keeps the configured one.
    pub base_url: String,
}

impl Variant {
    /// The project's configuration as the variant would have it.
    fn apply(&self, config: &mut Config) {
        if !self.theme.is_empty() {
            config.theme.name = self.theme.clone();
        }
        if let Some(settings) = &self.settings {
            config.theme.settings = settings.clone();
        }
        if !self.base_url.is_empty() {
            config.site.base_url = self.base_url.clone();
        }
    }
}

/// Orders two pages the way a weighted kind is read: items that give a weight
/// first, smallest first; those that give none, or give zero, after them; and
/// ties by title and then by id, so that two sites that differ in nothing build
/// the same bytes. It is the Go side's `byWeight`, which is Hugo's rule.
fn by_weight(a: &Page, b: &Page) -> std::cmp::Ordering {
    match (weight_of(a), weight_of(b)) {
        (Some(x), Some(y)) if x != y => {
            return x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
        }
        (Some(_), None) => return std::cmp::Ordering::Less,
        (None, Some(_)) => return std::cmp::Ordering::Greater,
        _ => {}
    }
    a.item
        .title
        .cmp(&b.item.title)
        .then_with(|| a.item.id.cmp(&b.item.id))
}

/// The weight a page's front matter gives, or nothing where it gives none, or
/// gives zero -- which is how Hugo reads an unweighted item too.
fn weight_of(page: &Page) -> Option<f64> {
    page.item
        .meta
        .iter()
        .find(|(key, _)| key == "weight")
        .and_then(|(_, value)| value.as_f64())
        .filter(|n| *n != 0.0)
}

impl Site {
    /// Reads a project. A project that cannot be read is an error, because
    /// serving pages from half of one would be a lie about which half.
    pub fn open(root: &Path) -> anyhow::Result<Self> {
        let config = Self::configured(root)?;
        Self::of(root, config, false)
    }

    /// Reads a project as a build with `--drafts` reads it: everything the
    /// project holds, including what an author has not finished.
    pub fn open_for_build(root: &Path, drafts: bool) -> anyhow::Result<Self> {
        let config = Self::configured(root)?;
        Self::of(root, config, drafts)
    }

    /// The project at `root`, read again only when its files have changed.
    ///
    /// A site is read from a few dozen files and the theme's templates are
    /// compiled from six more; doing that on every request costs milliseconds a
    /// time, and a server that answers a stylesheet only after re-reading every
    /// page is slower than the disk it is reading.
    ///
    /// What decides is the file system, not this function: a watcher is started
    /// over the project the first time it is read, and any change it reports
    /// drops the cached site. That is how the Go side keeps the same promise,
    /// and it is the only way that works: finding a change by looking costs
    /// about as much as finding out there is none.
    ///
    /// The stamp is still taken, but rarely: it is the fallback for a change the
    /// watcher could not report, and a sighted read of the project every so
    /// often is cheap enough to keep the cache honest.
    /// The project at `root`, read with the drafts in or out as asked.
    ///
    /// A server started for an author's own eye is started with the drafts in:
    /// a page they are still writing has to be at its address before it is
    /// published, or there is nothing to look at. A deployment is started
    /// without them, and the two must not share a reading.
    pub fn shared_with(root: &Path, drafts: bool) -> anyhow::Result<Arc<Site>> {
        watch(root);
        let cache = CACHE.get_or_init(|| RwLock::new(None));
        let now = millis();
        // A check that has just been made answers for everything that comes
        // until the next one is due, so a rush of requests costs one look and
        // not one each.
        let due =
            now.saturating_sub(LAST_LOOK.load(Ordering::Relaxed)) >= RECHECK.as_millis() as u64;
        if !due {
            let held = cache
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((cached_root, _, cached_drafts, site, _)) = held.as_ref()
                && cached_root == root
                && *cached_drafts == drafts
            {
                return Ok(Arc::clone(site));
            }
        }
        let stamp = stamp(root);
        {
            let held = cache
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(site) = cached(&held, root, stamp, drafts) {
                LAST_LOOK.store(now, Ordering::Relaxed);
                return Ok(site);
            }
        }
        // Only a project that changed is read under the write lock, and the
        // readers that were already on their way are told to look again rather
        // than shown half of a project being replaced.
        let mut held = cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(site) = cached(&held, root, stamp, drafts) {
            LAST_LOOK.store(now, Ordering::Relaxed);
            return Ok(site);
        }
        let site = Arc::new(Site::open_for_build(root, drafts)?);
        LAST_LOOK.store(millis(), Ordering::Relaxed);
        *held = Some((
            root.to_path_buf(),
            stamp,
            drafts,
            Arc::clone(&site),
            Instant::now(),
        ));
        Ok(site)
    }

    /// Reads a project as a variant would draw it, which is how a preview
    /// answers: the pages are the site's own, at the address the preview was
    /// given.
    pub fn open_as(root: &Path, variant: &Variant) -> anyhow::Result<Self> {
        let mut config = Self::configured(root)?;
        variant.apply(&mut config);
        Self::of(root, config, false)
    }

    /// The project's configuration, read from `kite.yaml`.
    fn configured(root: &Path) -> anyhow::Result<Config> {
        kite_site::config::load(root)
            .map_err(|err| anyhow::anyhow!("{}", err.0))
            .map_err(|err| err.context("kite.yaml"))
    }

    fn of(root: &Path, config: Config, drafts: bool) -> anyhow::Result<Self> {
        let kinds =
            types::kinds(&config).map_err(|err| anyhow::anyhow!("config: content.types: {err}"))?;
        let theme =
            Theme::new(root, &config.theme.name, &config.site.language).map_err(
                |err| match err {
                    // A name with no theme behind it is already a sentence about the
                    // site rather than about a theme, so it stands on its own.
                    crate::render::theme::Failure::Nowhere(err) => err,
                    crate::render::theme::Failure::Unusable(err) => anyhow::anyhow!(
                        "{}: {err:#}",
                        crate::render::theme::origin(&config.theme.name)
                    ),
                },
            )?;
        let prefix = path_prefix(&config.site.base_url);
        let style = Style::of(&config);
        let instant = now();
        let build_year = time::year(&time::instant(instant));
        let (entries, trouble) = scan::scan(root, &kinds);
        // A build refuses a project it cannot fully see, so what the scanner
        // could not read, and what the index would refuse, is kept as the
        // lines a build prints before it stops.
        let mut problems: Vec<String> = trouble
            .into_iter()
            .map(|problem| format!("{}: {}", problem.path, problem.reason))
            .collect();
        let mut next_due: Option<i64> = None;
        let mut visible: Vec<Item> = Vec::with_capacity(entries.len());
        // The ids of the files read so far, so that two files claiming one id
        // is refused here too. The build is the other reader of these files, and
        // publishing a site the index would refuse is publishing half of it.
        let mut claims: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        for entry in entries {
            let item = entry.item;
            if let Some(refused) = kite_site::claim::check(&item.id, &item.path, &mut claims) {
                problems.push(format!("{}: {refused}", item.path));
            }
            // What falls due later is not on the site yet, but it is when the
            // site has to be built again, so it is remembered on the way past.
            // A build that includes drafts has the item already, so there is
            // nothing left to wait for.
            if !drafts
                && let Some(at) = item.published_at
                && at > instant
                && matches!(item.status.as_str(), "published" | "scheduled")
            {
                next_due = Some(next_due.map_or(at, |held| held.min(at)));
            }
            // A draft is not on the site; the studio's own preview is where an
            // unpublished page is read.
            if !shown(&item, drafts, instant) {
                continue;
            }
            visible.push(item);
        }

        // Load enabled plugins BEFORE rendering pages so `transform_markdown`
        // WASM hooks can transform item sources before Markdown -> HTML.
        let mut injectors = Vec::new();
        let mut wasm_plugins = Vec::new();
        let links = crate::url::Resolver::new(&config, &kinds);
        let info = crate::render::inject::SiteInfo {
            title: &config.site.title,
            description: &config.site.description,
            base_url: &config.site.base_url,
            language: &config.site.language,
        };
        let hook_site = crate::wasm::HookSite {
            title: config.site.title.clone(),
            description: config.site.description.clone(),
            base_url: config.site.base_url.clone(),
            language: config.site.language.clone(),
        };
        for id in &config.plugins.enabled {
            let settings: BTreeMap<String, serde_json::Value> = config
                .plugins
                .settings
                .get(id)
                .map(|one| {
                    one.iter()
                        .map(|(key, value)| (key.clone(), crate::render::inject::json_of(value)))
                        .collect()
                })
                .unwrap_or_default();
            match crate::render::inject::Injector::new(root, id, &settings, &info, &links) {
                Ok(Some(one)) => injectors.push(one),
                Ok(None) => {}
                Err(why) => {
                    problems.push(why);
                    continue;
                }
            }
            match crate::wasm::PluginRunner::open(root, id, &settings, hook_site.clone()) {
                Ok(Some(runner)) => wasm_plugins.push(runner),
                Ok(None) => {}
                Err(why) => problems.push(why),
            }
        }

        let words = theme.words();
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let mut pages: Vec<Page> = if visible.len() < 16 || workers <= 1 {
            let mut out = Vec::with_capacity(visible.len());
            for item in visible {
                let (p, hook_errs) = page(
                    &config,
                    &kinds,
                    &prefix,
                    style,
                    words,
                    build_year,
                    &wasm_plugins,
                    item,
                );
                problems.extend(hook_errs);
                out.push(p);
            }
            out
        } else {
            let chunk_size = visible.len().div_ceil(workers);
            let mut chunks: Vec<Vec<Item>> = Vec::with_capacity(workers);
            let mut iter = visible.into_iter();
            loop {
                let chunk: Vec<Item> = iter.by_ref().take(chunk_size).collect();
                if chunk.is_empty() {
                    break;
                }
                chunks.push(chunk);
            }
            let mut out = Vec::new();
            std::thread::scope(|s| {
                let handles: Vec<_> = chunks
                    .into_iter()
                    .map(|chunk| {
                        let config = &config;
                        let kinds = &kinds;
                        let prefix = &prefix;
                        let wasm_plugins = &wasm_plugins;
                        s.spawn(move || {
                            chunk
                                .into_iter()
                                .map(|item| {
                                    page(
                                        config,
                                        kinds,
                                        prefix,
                                        style,
                                        words,
                                        build_year,
                                        wasm_plugins,
                                        item,
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                for handle in handles {
                    for (p, hook_errs) in handle.join().expect("page worker panicked") {
                        problems.extend(hook_errs);
                        out.push(p);
                    }
                }
            });
            out
        };
        pages.sort_by(|a, b| {
            b.item
                .published_at
                .cmp(&a.item.published_at)
                .then_with(|| a.item.path.cmp(&b.item.path))
        });

        let taxonomies = types::taxonomy_names(&kinds);
        let routes = routes(&pages, &kinds, &taxonomies, &config);
        problems.sort();

        Ok(Site {
            root: root.to_path_buf(),
            config,
            kinds,
            theme,
            pages,
            routes,
            published: OnceLock::new(),
            extras: OnceLock::new(),
            files: RwLock::new(HashMap::new()),
            kept: std::sync::atomic::AtomicU64::new(0),
            roots: OnceLock::new(),
            prefix,
            style,
            build_year,
            taxonomies,
            next_due,
            problems,
            injectors,
            wasm_plugins,
        })
    }

    /// What a build would refuse the project over, one line each.
    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    /// When the next item dated later falls due, in seconds since the epoch.
    pub(crate) fn next_due(&self) -> Option<i64> {
        self.next_due
    }

    /// Whether the theme has a page for what the site does not have.
    ///
    /// A theme is free not to: a site without a `404.html` is answered by its
    /// host's own page, which is not a failure of the build.
    pub(crate) fn draws_404(&self) -> bool {
        self.theme.template("404", "", "").is_ok()
    }

    /// The site's own page for a path it does not have, as a build writes it.
    ///
    /// The path is the file's own name because that is the address the page is
    /// published at: what a host serves for whatever the site does not answer.
    pub(crate) fn drawn_404(&self) -> String {
        self.not_found_injected("/404.html", "/404.html")
    }

    /// The directory the project was read from.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// The published pages, in the order a build writes them.
    pub(crate) fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// What each page bundle publishes beside its page, by output path.
    pub(crate) fn published(&self) -> &OnceLock<BTreeMap<String, String>> {
        &self.published
    }

    /// The feed and the sitemap, if they have been built yet.
    pub(crate) fn written(&self) -> &OnceLock<BTreeMap<String, axum::body::Bytes>> {
        &self.extras
    }

    /// The static files already read, by the path each was read from.
    pub(crate) fn files(
        &self,
    ) -> &RwLock<HashMap<PathBuf, Arc<crate::render::static_files::Found>>> {
        &self.files
    }

    /// How much of the site's static files is being held.
    pub(crate) fn kept(&self) -> &std::sync::atomic::AtomicU64 {
        &self.kept
    }

    /// Where a static file may be found.
    pub(crate) fn roots(&self) -> &OnceLock<Vec<crate::render::static_files::Root>> {
        &self.roots
    }

    /// The project as it is configured, for the files beside the pages: the
    /// feed and the sitemap are written from the same config the pages are.
    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    /// The kinds as they are configured, in the order a site reads them.
    pub(crate) fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    /// The path the site lives under, as in `https://example.com/blog`.
    pub(crate) fn prefix(&self) -> &str {
        &self.prefix
    }

    /// How the site spells its pages, which is what a request needs in order to
    /// know which one file to look for.
    pub(crate) fn style(&self) -> Style {
        self.style
    }

    /// The pages a build would write, in the order it writes them.
    ///
    /// The feed and the sitemap are read off this plan rather than off the
    /// project, so that a server answers with the file a build wrote: the plan
    /// is what decides which pages exist, what they are called, and which of
    /// them say nothing worth listing.
    pub(crate) fn planned(&self) -> Vec<Planned> {
        let mut planned = Vec::with_capacity(self.routes.len());
        for route in self.routes.values() {
            let (empty, title, page) = match route {
                // The home page is the site's front, whatever it lists, so it is
                // never left out of what describes the site.
                Route::Home { .. } => (false, self.listing_title("post"), None),
                Route::List { kind, page } => (
                    *page == 1 && self.kind_pages(kind).is_empty(),
                    self.listing_title(kind),
                    None,
                ),
                Route::Taxonomy { name } => (
                    !self.pages.iter().any(|page| page.uses(name)),
                    self.taxonomy_title(name),
                    None,
                ),
                Route::Term {
                    taxonomy,
                    term,
                    page,
                } => (
                    *page == 1 && !self.listed_under(taxonomy, term),
                    self.term_name(taxonomy, term),
                    None,
                ),
                Route::Single(at) => (
                    false,
                    self.pages[*at].item.title.clone(),
                    Some(&self.pages[*at]),
                ),
            };
            // The key says which page this is, not what it is called: the
            // address is worked out from the route, so that it carries the
            // style and the base path a reader would type.
            let url = match route {
                Route::Home { page } => paginate(self.style, &self.home_url(), *page),
                Route::List { kind, page } => {
                    let list = address(&self.prefix, self.style, &kind_slug_of(kind, &self.kinds));
                    paginate(self.style, &list, *page)
                }
                Route::Taxonomy { name } => address(&self.prefix, self.style, &term::slug(name)),
                Route::Term {
                    taxonomy,
                    term,
                    page,
                } => {
                    let base = address(
                        &self.prefix,
                        self.style,
                        &format!("{}/{}", term::slug(taxonomy), term),
                    );
                    paginate(self.style, &base, *page)
                }
                Route::Single(at) => self.pages[*at].url.clone(),
            };
            let output = output_of(&self.prefix, self.style, &url);
            planned.push(Planned {
                url,
                output,
                empty,
                title,
                excerpt: page
                    .map(|page| page.skim_excerpt.clone())
                    .unwrap_or_default(),
                item: page.map(PlannedItem::of),
            });
        }
        // A build writes its outputs in the order they are named, whatever
        // order the routes were found in; a file's address is its order.
        planned.sort_by(|a, b| a.output.cmp(&b.output));
        planned
    }

    /// Whether any item is filed under a term, which is what decides whether a
    /// term's page lists anything.
    fn listed_under(&self, taxonomy: &str, term: &str) -> bool {
        self.pages.iter().any(|page| {
            page.terms
                .iter()
                .any(|filed| filed.taxonomy == taxonomy && filed.slug == term)
        })
    }

    /// Whether the project has a kind by this name, which is what a preview
    /// asks before it can know which template a draft is drawn with.
    pub fn knows(&self, kind: &str) -> bool {
        self.kinds.iter().any(|known| known.kind == kind)
    }

    /// The path within the site, or nothing when the request names something
    /// outside it.
    ///
    /// A site published under a path -- `https://example.com/blog` -- is served
    /// under that path, so `/blog/about/` is the page and `/about/` belongs to
    /// whoever owns the host. `/blog` itself is the front door and answers `/`.
    pub fn within<'a>(&self, path: &'a str) -> Option<&'a str> {
        let path = path.split(['?', '#']).next().unwrap_or(path);
        if self.prefix.is_empty() {
            return Some(path);
        }
        if path == self.prefix {
            return Some("/");
        }
        // `prefix` + something that does not begin with `/` is a different path
        // that happens to start the same way: `/blogroll` is not `/blog`.
        path.strip_prefix(&self.prefix)?
            .strip_prefix('/')
            .map(|rest| {
                let at = path.len() - rest.len();
                &path[at - 1..]
            })
    }

    /// The address of the front page, which is where a request for the bare
    /// path of a site is sent.
    pub fn home_url(&self) -> String {
        address(&self.prefix, self.style, "")
    }

    /// The site's own pages, by the path a browser asks for.
    ///
    /// A path the site does not have is its 404 page rather than nothing: the
    /// answer is a page either way, and a host's default one would not say the
    /// site's name.
    pub fn answer(&self, path: &str) -> Answer {
        let Some(route) = self.routes.get(self.key(path)) else {
            return Answer {
                found: false,
                html: self.not_found_injected(path, path),
            };
        };
        let html = match route {
            Route::Home { page } => self.home(*page),
            Route::List { kind, page } => self.list(kind, *page),
            Route::Taxonomy { name } => self.taxonomy(name),
            Route::Term {
                taxonomy,
                term,
                page,
            } => self.term(taxonomy, term, *page),
            Route::Single(at) => self.single(*at),
        };
        match html {
            Ok(html) => Answer {
                found: true,
                // The credit goes in before the plugins do: Go registers it on
                // the hook bus at `DefaultPriority` and a plugin's injection
                // right after, so a page carrying both has the meta tag first.
                // The order is the file's bytes, which is a contract.
                html: match self.injected(generated(html), route, path) {
                    Ok(html) => html,
                    // A plugin whose template will not draw is a reason not to
                    // publish the page at all: a page with half its code in it
                    // is neither the page the theme drew nor the one the
                    // plugin meant.
                    Err(_err) => self.not_found_injected(path, path),
                },
            },
            Err(_err) => Answer {
                found: false,
                html: self.not_found_injected(path, path),
            },
        }
    }

    /// The site's own page for a path it does not have, with the plugins that
    /// cover a page it does not have in it.
    ///
    /// A plugin is not told which page was missing -- there is no page -- but
    /// it is told that it is drawing one, which is what `pages: [notFound]`
    /// asks about.
    fn not_found_injected(&self, path: &str, url: &str) -> String {
        // Credited first, injected second: the same order a found page is.
        let html = generated(self.not_found(path));
        if self.injectors.is_empty() && self.wasm_plugins.iter().all(|p| !p.has_html) {
            return html;
        }
        let permalink = self.absolute(url);
        let info = crate::render::inject::PageInfo {
            url,
            permalink: permalink.clone(),
            kind: "notFound",
            title: "",
            id: "",
            type_: "",
            params: BTreeMap::new(),
            published_at: None,
        };
        let mut html = html;
        for injector in &self.injectors {
            match injector.apply(html.clone(), &info) {
                Ok(one) => html = one,
                Err(_err) => return html,
            }
        }
        let hook_page = crate::wasm::HookPage {
            url: url.to_owned(),
            permalink,
            kind: "notFound".to_owned(),
            title: String::new(),
            id: String::new(),
            type_: String::new(),
            params: BTreeMap::new(),
            taxonomies: BTreeMap::new(),
            published_at: None,
        };
        for plugin in &self.wasm_plugins {
            if plugin.has_html {
                match plugin.transform_html(&hook_page, &html) {
                    Ok(one) => html = one,
                    Err(_err) => return html,
                }
            }
        }
        html
    }

    /// A page with every enabled plugin's code and `transform_html` hooks in it.
    fn injected(&self, html: String, route: &Route, path: &str) -> Result<String, String> {
        let has_wasm_html = self.wasm_plugins.iter().any(|p| p.has_html);
        if self.injectors.is_empty() && !has_wasm_html {
            return Ok(html);
        }
        let (kind, item) = match route {
            Route::Home { .. } => ("home", None),
            Route::List { .. } => ("list", None),
            Route::Taxonomy { .. } => ("taxonomy", None),
            Route::Term { .. } => ("term", None),
            Route::Single(at) => ("single", Some(*at)),
        };
        let (url, title, id, type_, params, taxonomies, published_at) = match item {
            Some(at) => {
                let page = &self.pages[at];
                let tax: BTreeMap<String, Vec<String>> = page
                    .item
                    .taxonomies
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                (
                    page.url.as_str(),
                    page.item.title.as_str(),
                    page.item.id.as_str(),
                    page.item.kind.as_str(),
                    crate::render::inject::params_of(&page.item),
                    tax,
                    page.item.published_at,
                )
            }
            None => (path, "", "", "", BTreeMap::new(), BTreeMap::new(), None),
        };
        let permalink = self.absolute(url);
        let info = crate::render::inject::PageInfo {
            url,
            permalink: permalink.clone(),
            kind,
            title,
            id,
            type_,
            params: params.clone(),
            published_at,
        };
        let mut html = html;
        for injector in &self.injectors {
            html = injector.apply(html, &info)?;
        }
        if has_wasm_html {
            let hook_page = crate::wasm::HookPage {
                url: url.to_owned(),
                permalink,
                kind: kind.to_owned(),
                title: title.to_owned(),
                id: id.to_owned(),
                type_: type_.to_owned(),
                params,
                taxonomies,
                published_at: published_at.map(|unix| {
                    crate::render::time::instant(unix)
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
                }),
            };
            for plugin in &self.wasm_plugins {
                if plugin.has_html {
                    html = plugin.transform_html(&hook_page, &html)?;
                }
            }
        }
        Ok(html)
    }

    /// Runs `build_complete` on every enabled WASM plugin declaring it and
    /// returns the files emitted under `plugins/<id>/`.
    pub(crate) fn run_build_complete(&self) -> Result<Vec<(String, Vec<u8>)>, String> {
        if self.wasm_plugins.iter().all(|p| !p.has_complete) {
            return Ok(Vec::new());
        }
        let mut built_pages = Vec::with_capacity(self.routes.len());
        let mut ordered: Vec<(String, crate::wasm::BuiltPage)> = Vec::new();
        for route in self.routes.values() {
            let (kind, url, title, page_ref) = match route {
                Route::Home { page } => (
                    "home",
                    paginate(self.style, &self.home_url(), *page),
                    self.listing_title("post"),
                    None,
                ),
                Route::List { kind, page } => {
                    let list = address(&self.prefix, self.style, &kind_slug_of(kind, &self.kinds));
                    (
                        "list",
                        paginate(self.style, &list, *page),
                        self.listing_title(kind),
                        None,
                    )
                }
                Route::Taxonomy { name } => (
                    "taxonomy",
                    address(&self.prefix, self.style, &term::slug(name)),
                    self.taxonomy_title(name),
                    None,
                ),
                Route::Term {
                    taxonomy,
                    term,
                    page,
                } => {
                    let base = address(
                        &self.prefix,
                        self.style,
                        &format!("{}/{}", term::slug(taxonomy), term),
                    );
                    (
                        "term",
                        paginate(self.style, &base, *page),
                        self.term_name(taxonomy, term),
                        None,
                    )
                }
                Route::Single(at) => {
                    let p = &self.pages[*at];
                    ("single", p.url.clone(), p.item.title.clone(), Some(p))
                }
            };
            let output = output_of(&self.prefix, self.style, &url);
            let permalink = self.absolute(&url);
            let (id, type_, params, taxonomies, published_at, excerpt, text) = match page_ref {
                Some(p) => (
                    p.item.id.clone(),
                    p.item.kind.clone(),
                    crate::render::inject::params_of(&p.item),
                    p.item
                        .taxonomies
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                    p.item.published_at.map(|unix| {
                        crate::render::time::instant(unix)
                            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
                    }),
                    p.excerpt.clone(),
                    html_to_plain_text(&p.content),
                ),
                None => (
                    String::new(),
                    String::new(),
                    BTreeMap::new(),
                    BTreeMap::new(),
                    None,
                    String::new(),
                    String::new(),
                ),
            };
            ordered.push((
                output,
                crate::wasm::BuiltPage {
                    page: crate::wasm::HookPage {
                        url,
                        permalink,
                        kind: kind.to_owned(),
                        title,
                        id,
                        type_,
                        params,
                        taxonomies,
                        published_at,
                    },
                    excerpt,
                    text,
                },
            ));
        }
        ordered.sort_by(|a, b| a.0.cmp(&b.0));
        built_pages.extend(ordered.into_iter().map(|(_, p)| p));

        let mut emitted = Vec::new();
        for plugin in &self.wasm_plugins {
            if plugin.has_complete {
                emitted.extend(plugin.build_complete(&built_pages)?);
            }
        }
        Ok(emitted)
    }

    /// A path on the site as an address a browser can be given from anywhere.
    fn absolute(&self, url: &str) -> String {
        let base = self.config.site.base_url.trim_end_matches('/');
        match base.is_empty() {
            true => url.to_owned(),
            false => format!("{base}{url}"),
        }
    }

    /// The path as the routes spell it: no leading or trailing slash, and the
    /// site's own path kept when it has one.
    ///
    /// It stays borrowed, because a route is looked up on every request and a
    /// name that only needs its ends trimmed does not need to be copied.
    fn key<'a>(&self, path: &'a str) -> &'a str {
        let path = path.split(['?', '#']).next().unwrap_or(path);
        path.trim_matches('/')
    }

    /// Whether the site draws a page at this path.
    ///
    /// Asked before the page is drawn, because the answer is often no -- a
    /// stylesheet, a picture, the feed -- and drawing the site's 404 page for
    /// each of those, only for the caller to send a file instead, is a page
    /// drawn to be dropped.
    pub fn names_a_page(&self, path: &str) -> bool {
        self.routes.contains_key(self.key(path))
    }

    fn home(&self, page: i64) -> anyhow::Result<String> {
        let listing = self.kind_pages("post");
        let size = self.page_size();
        let base = format!("{}/", self.prefix);
        let at = self.slice(&listing, page, size);
        let ctx = Ctx {
            site: self.site(),
            page: Some(PageCtx::listing("home", "", &base)),
            pages: at.iter().map(|page| self.card(page)).collect(),
            paginator: Some(self.paginator(&base, page, listing.len() as i64, size)),
            years: Vec::new(),
            terms: Vec::new(),
            taxonomy_links: Vec::new(),
            nav_links: self.nav_links(&base),
            description: None,
        };
        self.theme.draw("home", "post", "", &ctx)
    }

    fn list(&self, kind_name: &str, page: i64) -> anyhow::Result<String> {
        let kind = self.kind(kind_name);
        let listing = self.kind_pages(kind_name);
        let size = self.page_size();
        let base = self.join(&kind_slug(&kind));
        let at = self.slice(&listing, page, size);
        let title = self.listing_title(kind_name);
        let ctx = Ctx {
            site: self.site(),
            page: Some(PageCtx::listing("list", &title, &base)),
            // A listing draws its own list, grouped by year; `pages` is what a
            // theme that would rather not group reads instead.
            pages: Vec::new(),
            paginator: Some(self.paginator(&base, page, listing.len() as i64, size)),
            years: self.years(&at),
            terms: Vec::new(),
            taxonomy_links: self.taxonomy_links(&at),
            nav_links: self.nav_links(&base),
            description: None,
        };
        self.theme.draw("list", kind_name, "", &ctx)
    }

    fn taxonomy(&self, name: &str) -> anyhow::Result<String> {
        let base = self.join(&term::slug(name));
        // Terms are counted by the address they share, not the way they were
        // written: an item tagged Go and one tagged go are one term. The
        // spelling used most names it, and the listing is most used first.
        let mut found: BTreeMap<String, (BTreeMap<String, i64>, i64)> = BTreeMap::new();
        for page in &self.pages {
            let mut seen: Vec<&str> = Vec::new();
            for term in page.terms.iter().filter(|term| term.taxonomy == name) {
                if term.slug.is_empty() || seen.contains(&term.slug.as_str()) {
                    continue;
                }
                seen.push(&term.slug);
                let (spellings, count) = found.entry(term.slug.clone()).or_default();
                *spellings.entry(term.name.clone()).or_default() += 1;
                *count += 1;
            }
        }
        let mut terms: Vec<(String, i64)> = found
            .into_values()
            .map(|(spellings, count)| {
                let mut spelled: Vec<(String, i64)> = spellings.into_iter().collect();
                spelled.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                (spelled[0].0.clone(), count)
            })
            .collect();
        terms.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let ctx = Ctx {
            site: self.site(),
            page: Some(PageCtx::listing(
                "taxonomy",
                &self.taxonomy_title(name),
                &base,
            )),
            pages: Vec::new(),
            paginator: None,
            years: Vec::new(),
            terms: terms
                .into_iter()
                .map(|(term, count)| TermCountCtx {
                    url: self.join(&format!("{}/{}", term::slug(name), term::slug(&term))),
                    name: term,
                    count,
                })
                .collect(),
            taxonomy_links: Vec::new(),
            nav_links: self.nav_links(&base),
            description: None,
        };
        self.theme.draw("taxonomy", name, "", &ctx)
    }

    fn term(&self, taxonomy: &str, term: &str, page: i64) -> anyhow::Result<String> {
        let listing: Vec<&Page> = self
            .pages
            .iter()
            .filter(|page| {
                page.terms
                    .iter()
                    .any(|filed| filed.taxonomy == taxonomy && filed.slug == term)
            })
            .collect();
        let size = self.page_size();
        let base = self.join(&format!("{}/{term}", term::slug(taxonomy)));
        let at = self.slice(&listing, page, size);
        let name = self.term_name(taxonomy, term);
        let ctx = Ctx {
            site: self.site(),
            page: Some(PageCtx::listing("term", &name, &base)),
            pages: at.iter().map(|page| self.card(page)).collect(),
            paginator: Some(self.paginator(&base, page, listing.len() as i64, size)),
            years: Vec::new(),
            terms: Vec::new(),
            taxonomy_links: Vec::new(),
            nav_links: self.nav_links(&base),
            description: None,
        };
        self.theme.draw("term", taxonomy, "", &ctx)
    }

    fn single(&self, at: usize) -> anyhow::Result<String> {
        self.drawn(&self.pages[at], self.neighbors(at))
    }

    /// Draws one item as its own page, on disk or not.
    ///
    /// This is what the studio shows an author while they type: the same
    /// template, words and neighbours the build would give the item, applied to
    /// an item that is not in the project yet. A draft is dated as it will be
    /// published, because a page drawn without a date would be a page nobody
    /// ever gets.
    pub fn preview(&self, mut item: Item) -> anyhow::Result<String> {
        if item.status == "draft" && item.published_at.is_none() {
            item.published_at = Some(now());
        }
        let (page, hook_errs) = page(
            &self.config,
            &self.kinds,
            &self.prefix,
            self.style,
            self.theme.words(),
            self.build_year,
            &self.wasm_plugins,
            item,
        );
        if !hook_errs.is_empty() {
            anyhow::bail!("{}", hook_errs.join("; "));
        }
        // A saved item keeps the neighbours its place among the others gave it;
        // they come from where it sits, which editing its text does not move.
        let neighbors = match self
            .pages
            .iter()
            .position(|known| known.item.id == page.item.id)
        {
            Some(at) if !page.item.id.is_empty() => self.neighbors(at),
            _ => (None, None),
        };
        self.drawn(&page, neighbors)
    }

    /// One item's page, in the shape its layout and kind decide.
    fn drawn(
        &self,
        page: &Page,
        neighbors: (Option<LinkCtx>, Option<LinkCtx>),
    ) -> anyhow::Result<String> {
        let ctx = Ctx {
            site: self.site(),
            page: Some(PageCtx {
                title: page.item.title.clone(),
                kind: "single".to_owned(),
                permalink: page.url.clone(),
                date: page.date.as_ref().map(DateCtx::of),
                description: described(&page.item).or_else(|| {
                    // A page that says nothing about itself is described by its
                    // opening, which is what a link to it shows.
                    let excerpt = page.excerpt.trim();
                    match excerpt.is_empty() {
                        true => None,
                        false => Some(excerpt.to_owned()),
                    }
                }),
                content: page.content.clone(),
                toc: page
                    .toc
                    .iter()
                    .filter(|heading| heading.level <= 2)
                    .map(|heading| HeadingCtx {
                        id: heading.id.clone(),
                        text: heading.text.clone(),
                    })
                    .collect(),
                words: page.words,
                minutes: page.minutes,
                terms: page
                    .terms
                    .iter()
                    .map(|term| LinkCtx {
                        name: term.name.clone(),
                        url: self.term_url(term),
                    })
                    .collect(),
                prev: neighbors.0,
                next: neighbors.1,
            }),
            pages: Vec::new(),
            paginator: None,
            years: Vec::new(),
            terms: Vec::new(),
            taxonomy_links: Vec::new(),
            nav_links: self.nav_links(&page.url),
            description: described(&page.item).or_else(|| {
                let excerpt = page.excerpt.trim();
                match excerpt.is_empty() {
                    true => None,
                    false => Some(excerpt.to_owned()),
                }
            }),
        };
        self.theme
            .draw("single", &page.item.kind, &layout_of(&page.item), &ctx)
    }

    fn not_found(&self, path: &str) -> String {
        let ctx = Ctx {
            site: self.site(),
            page: Some(PageCtx::listing(
                "404",
                &self.theme.words().text("notfound"),
                "/",
            )),
            pages: Vec::new(),
            paginator: None,
            years: Vec::new(),
            terms: Vec::new(),
            taxonomy_links: Vec::new(),
            nav_links: self.nav_links(path),
            description: None,
        };
        self.theme.draw("404", "", "", &ctx).unwrap_or_default()
    }

    fn site(&self) -> SiteCtx {
        let settings = &self.config.theme.settings;
        SiteCtx {
            title: self.config.site.title.clone(),
            description: self.config.site.description.clone(),
            language: self.config.site.language.clone(),
            author: self.config.site.author.clone(),
            keywords: self.config.site.keywords.0.clone(),
            no_index: self.config.site.no_index,
            head_html: self.config.site.head_html.clone(),
            footer_html: self.config.site.footer_html.clone(),
            year: self.build_year,
            links: LinksCtx {
                home: format!("{}/", self.prefix),
                archive: self.join(&kind_slug(&self.kind("post"))),
                rss: format!("{}/rss.xml", self.prefix),
            },
            theme: ThemeCtx {
                accent: text(settings.get("accent")).unwrap_or_else(|| "#7d5c3c".to_owned()),
                favicon: text(settings.get("favicon")).map(|path| self.rel(&path)),
                font_stylesheet: text(settings.get("font_stylesheet")),
                show_summary: flag(settings.get("show_summary"), true),
                show_toc: flag(settings.get("show_toc"), true),
                show_word_count: flag(settings.get("show_word_count"), true),
                footer_text: text(settings.get("footer_text")),
                copyright: text(settings.get("copyright")),
            },
        }
    }

    /// The header's links, one level deep: an entry that only heads others
    /// stands aside for them, which is what the theme's own header does.
    fn nav_links(&self, here: &str) -> Vec<NavLink> {
        let mut links = Vec::new();
        if let Some(entries) = self.config.menus.get("main").filter(|m| !m.is_empty()) {
            for entry in entries {
                if !entry.url.is_empty() {
                    links.push(NavLink::new(&entry.name, &entry.url, here));
                } else {
                    for child in &entry.children {
                        if !child.url.is_empty() {
                            links.push(NavLink::new(&child.name, &child.url, here));
                        }
                    }
                }
            }
            return links;
        }

        let words = self.theme.words();
        links.push(NavLink::new(
            &words.text("home"),
            &format!("{}/", self.prefix),
            here,
        ));
        links.push(NavLink::new(
            &words.text("archive"),
            &self.join(&kind_slug(&self.kind("post"))),
            here,
        ));
        if let Some(Any::Seq(nav)) = self.config.theme.settings.get("nav") {
            for entry in nav {
                let Any::Map(fields) = entry else { continue };
                let (Some(label), Some(url)) = (text(fields.get("label")), text(fields.get("url")))
                else {
                    continue;
                };
                if label.is_empty() || url.is_empty() {
                    continue;
                }
                links.push(NavLink::new(&label, &self.rel(&url), here));
            }
        }
        links
    }

    fn card(&self, page: &Page) -> Card {
        Card {
            title: page.item.title.clone(),
            permalink: page.url.clone(),
            date: page.date.as_ref().map(DateCtx::of),
            excerpt: page.excerpt.clone(),
            terms: page
                .terms
                .iter()
                .map(|term| LinkCtx {
                    name: term.name.clone(),
                    url: self.term_url(term),
                })
                .collect(),
        }
    }

    fn term_url(&self, term: &Term) -> String {
        self.join(&format!("{}/{}", term::slug(&term.taxonomy), term.slug))
    }

    fn years(&self, pages: &[&Page]) -> Vec<YearGroup> {
        let words = self.theme.words();
        let mut groups: Vec<YearGroup> = Vec::new();
        for page in pages {
            // A page with no date is listed under a heading of its own, not
            // under the year 1.
            let heading = match page.date.as_ref().map(|date| date.year) {
                Some(year) => words.year("year", i64::from(year)),
                None => words.text("undated"),
            };
            match groups.last_mut() {
                Some(group) if group.heading == heading => group.pages.push(self.card(page)),
                _ => groups.push(YearGroup {
                    heading,
                    pages: vec![self.card(page)],
                }),
            }
        }
        groups
    }

    fn taxonomy_links(&self, pages: &[&Page]) -> Vec<LinkCtx> {
        self.taxonomies
            .iter()
            .filter(|name| pages.iter().any(|page| page.uses(name)))
            .map(|name| LinkCtx {
                url: self.join(&term::slug(name)),
                name: self.taxonomy_title(name),
            })
            .collect()
    }

    fn listing_title(&self, kind_name: &str) -> String {
        let key = format!("title.list.{kind_name}");
        let words = self.theme.words();
        if words.has(&key) {
            words.text(&key)
        } else {
            // A listing is named after the folder it lists, as the Go side
            // names it: the first letter up, the rest as written.
            let dir = &self.kind(kind_name).dir;
            let mut letters = dir.chars();
            match letters.next() {
                Some(first) => first.to_uppercase().collect::<String>() + letters.as_str(),
                None => String::new(),
            }
        }
    }

    fn taxonomy_title(&self, name: &str) -> String {
        let key = format!("taxonomy.{name}");
        let words = self.theme.words();
        if words.has(&key) {
            words.text(&key)
        } else {
            titled(name)
        }
    }

    /// What a term is called: the way the items that use it write it, and the
    /// slug only when nothing left does.
    fn term_name(&self, taxonomy: &str, slug: &str) -> String {
        for page in &self.pages {
            for term in &page.terms {
                if term.taxonomy == taxonomy && term.slug == slug {
                    return term.name.clone();
                }
            }
        }
        slug.to_owned()
    }

    fn kind(&self, name: &str) -> Kind {
        self.kinds
            .iter()
            .find(|kind| kind.kind == name)
            .cloned()
            .unwrap_or_else(|| Kind {
                kind: name.to_owned(),
                label: titled(name),
                dir: name.to_owned(),
                route: format!("/{name}/:slug"),
                ..Kind::default()
            })
    }

    /// The pages of one kind, in the order it is read: newest first, which is
    /// the order the whole list is already in, or by weight where the kind says
    /// so -- which is Hugo's, and the Go side's: items that give a weight come
    /// first, smallest first, then those that give none, ties by title and then
    /// by id so that two identical sites build the same bytes.
    fn kind_pages(&self, kind: &str) -> Vec<&Page> {
        let mut pages: Vec<&Page> = self
            .pages
            .iter()
            .filter(|page| page.kind.kind == kind)
            .collect();
        if self.reads_by_weight(kind) {
            pages.sort_by(|a, b| by_weight(a, b));
        }
        pages
    }

    /// Whether a kind is listed and read by the weight its items give, rather
    /// than by date.
    fn reads_by_weight(&self, kind: &str) -> bool {
        self.kinds
            .iter()
            .any(|known| known.kind == kind && known.order == Order::Weight)
    }

    /// One page of a listing, and its place in the count.
    fn slice<'a>(&self, pages: &[&'a Page], page: i64, size: i64) -> Vec<&'a Page> {
        let page = page.max(1);
        let size = size.max(1);
        let start = ((page - 1) * size).max(0) as usize;
        pages
            .iter()
            .skip(start)
            .take(size as usize)
            .copied()
            .collect()
    }

    fn page_size(&self) -> i64 {
        self.config.build.page_size.max(1)
    }

    fn paginator(&self, base: &str, page: i64, total: i64, size: i64) -> PaginatorCtx {
        let total_pages = ceil_div(total, size.max(1)).max(1);
        let total_pages = total_pages.max(1);
        let page = page.clamp(1, total_pages);
        PaginatorCtx {
            page,
            total_pages,
            total_items: total,
            has_prev: page > 1,
            has_next: page < total_pages,
            prev_url: self.for_page(base, page - 1),
            next_url: self.for_page(base, page + 1),
        }
    }

    /// Page 1 of a listing is the listing itself, so that the first page has
    /// exactly one address.
    fn for_page(&self, base: &str, page: i64) -> String {
        paginate(self.style, base, page)
    }

    /// A page's neighbors: the one before it and the one after it among the
    /// items of its own kind, where the one before is the older one.
    /// The nearest items of the same kind and locale, which is the run a page
    /// lists its neighbours from: a translation next to a post in another
    /// language is no neighbour of it, as on the Go side, where a run is keyed
    /// by both.
    fn neighbors(&self, at: usize) -> (Option<LinkCtx>, Option<LinkCtx>) {
        let page = &self.pages[at];
        let mut of_kind: Vec<usize> = self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, other)| {
                other.kind.kind == page.kind.kind && other.item.locale == page.item.locale
            })
            .map(|(at, _)| at)
            .collect();
        // The pages are newest first; a kind read by weight is read smallest
        // first, so its neighbours are found after the same sort its listing
        // uses. Everything else is reversed, since "previous" for a reader is
        // the older one.
        if self.reads_by_weight(&page.kind.kind) {
            of_kind.sort_by(|a, b| by_weight(&self.pages[*a], &self.pages[*b]));
        } else {
            of_kind.reverse();
        }
        let Some(position) = of_kind.iter().position(|index| *index == at) else {
            return (None, None);
        };
        let link = |at: usize| {
            let page = &self.pages[at];
            LinkCtx {
                name: page.item.title.clone(),
                url: page.url.clone(),
            }
        };
        (
            position
                .checked_sub(1)
                .and_then(|before| of_kind.get(before).copied())
                .map(link),
            of_kind.get(position + 1).copied().map(link),
        )
    }
    /// A path within the site, with the site's own prefix in front of it.
    fn join(&self, path: &str) -> String {
        address(&self.prefix, self.style, path)
    }

    /// A file or page of the site named as it was written: the base path goes
    /// in front of it, and nothing else changes. An address that leaves the
    /// site is already a link, so it is left as it is.
    fn rel(&self, path: &str) -> String {
        if external(path) {
            return path.to_owned();
        }
        format!("{}/{}", self.prefix, path.trim_start_matches('/'))
    }
}

impl Page {
    fn uses(&self, taxonomy: &str) -> bool {
        self.terms.iter().any(|term| term.taxonomy == taxonomy)
    }
}

/// Reads one item into the page it is, running any enabled WASM
/// `transform_markdown` hooks before Markdown -> HTML rendering.
#[allow(clippy::too_many_arguments)]
fn page(
    config: &Config,
    kinds: &[Kind],
    prefix: &str,
    style: Style,
    words: &Words,
    build_year: i32,
    wasm_plugins: &[crate::wasm::PluginRunner],
    item: Item,
) -> (Page, Vec<String>) {
    let kind = kinds
        .iter()
        .find(|kind| kind.kind == item.kind)
        .cloned()
        .unwrap_or_default();
    let url = address(prefix, style, &expand(&kind.route, &kind.kind, &item.slug));

    let mut source = item.body.clone();
    let mut hook_errs = Vec::new();
    if wasm_plugins.iter().any(|p| p.has_markdown) {
        let base = config.site.base_url.trim_end_matches('/');
        let permalink = if base.is_empty() {
            url.clone()
        } else {
            format!("{base}{url}")
        };
        let hook_page = crate::wasm::HookPage {
            url: url.clone(),
            permalink,
            kind: "single".to_owned(),
            title: item.title.clone(),
            id: item.id.clone(),
            type_: item.kind.clone(),
            params: crate::render::inject::params_of(&item),
            taxonomies: item
                .taxonomies
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            published_at: item.published_at.map(|unix| {
                crate::render::time::instant(unix)
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            }),
        };
        for plugin in wasm_plugins {
            if plugin.has_markdown {
                match plugin.transform_markdown(&hook_page, &source) {
                    Ok(rewritten) => source = rewritten,
                    Err(err) => hook_errs.push(err),
                }
            }
        }
    }

    let rendered = markdown::render(&source, &config.markdown);
    let skim = kite_site::skim::skim(&source);
    let words_in_body = skim.words;
    let minutes = reading_time(skim.words, skim.cjk);
    let date = item.published_at.map(|unix| {
        markdown::date(
            unix,
            &layout(words, "date.short", "Jan 2"),
            &layout(words, "date.long", "January 2, 2006"),
            build_year,
        )
    });
    let terms = item
        .taxonomies
        .iter()
        .flat_map(|(taxonomy, terms)| {
            terms.iter().map(move |name| Term {
                taxonomy: taxonomy.clone(),
                name: name.clone(),
                slug: term::slug(name),
            })
        })
        .collect();

    (
        Page {
            excerpt: summary_of(&item).unwrap_or_else(|| skim.excerpt.clone()),
            skim_excerpt: skim.excerpt,
            content: rendered.html,
            toc: rendered.toc,
            date,
            words: words_in_body,
            minutes,
            terms,
            output: output_of(prefix, style, &url),
            url,
            item,
            kind,
        },
        hook_errs,
    )
}

/// Strips HTML tags from rendered body markup to produce plain text (a block to
/// a line) for `build_complete` plugins such as site search indexers.
fn html_to_plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut chars = html.chars().peekable();
    let mut in_tag = false;
    let mut tag_buf = String::new();
    let mut skip_depth = 0usize;

    while let Some(c) = chars.next() {
        if in_tag {
            if c == '>' {
                in_tag = false;
                let tag = tag_buf.trim().to_ascii_lowercase();
                let name = tag.split_whitespace().next().unwrap_or("");
                if matches!(name, "script" | "style") {
                    skip_depth += 1;
                } else if matches!(name, "/script" | "/style") {
                    skip_depth = skip_depth.saturating_sub(1);
                } else if skip_depth == 0
                    && matches!(
                        name,
                        "/p" | "/h1"
                            | "/h2"
                            | "/h3"
                            | "/h4"
                            | "/h5"
                            | "/h6"
                            | "/li"
                            | "/blockquote"
                            | "/pre"
                            | "/tr"
                            | "br"
                            | "br/"
                    )
                    && !out.ends_with('\n')
                {
                    out.push('\n');
                }
                tag_buf.clear();
            } else {
                tag_buf.push(c);
            }
            continue;
        }
        if c == '<' {
            in_tag = true;
            tag_buf.clear();
            continue;
        }
        if skip_depth > 0 {
            continue;
        }
        if c == '&' {
            let mut entity = String::new();
            while let Some(&nc) = chars.peek() {
                if nc == ';' || entity.len() >= 10 {
                    if nc == ';' {
                        chars.next();
                    }
                    break;
                }
                if !nc.is_ascii_alphanumeric() && nc != '#' {
                    break;
                }
                entity.push(nc);
                chars.next();
            }
            match entity.as_str() {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" | "#34" => out.push('"'),
                "apos" | "#39" => out.push('\''),
                "nbsp" => out.push(' '),
                "#43" => out.push('+'),
                other => {
                    out.push('&');
                    out.push_str(other);
                }
            }
        } else {
            out.push(c);
        }
    }
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether an item is on the site at that instant.
///
/// The rule is the Go side's `IsPublic`, which is what a scheduled post being
/// held back means: published items are on the site unless they are dated
/// later, a scheduled one is on it once its time has come, and everything else
/// waits until an author publishes it. A build with `--drafts` skips the rule
/// altogether, and asks only that the item has not been thrown away.
fn shown(item: &Item, drafts: bool, instant: i64) -> bool {
    if item.deleted_at.is_some() {
        return false;
    }
    if drafts {
        return true;
    }
    match item.status.as_str() {
        "published" => item.published_at.is_none_or(|at| at <= instant),
        "scheduled" => item.published_at.is_some_and(|at| at <= instant),
        _ => false,
    }
}

/// The file a build writes a page's address as, which is also the directory a
/// bundle's own files are published under.
fn output_of(prefix: &str, style: Style, url: &str) -> String {
    let within = match prefix.is_empty() {
        true => url.to_owned(),
        false if url == prefix => "/".to_owned(),
        false => match url
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            Some(rest) => format!("/{rest}"),
            // A link that leaves the site is written where it says, which is
            // the Go side's answer too: the base path is only stripped when it
            // is actually there.
            None => url.to_owned(),
        },
    };
    let trimmed = within.trim_matches('/');
    if trimmed.is_empty() {
        return "index.html".to_owned();
    }
    match style {
        Style::Extension if trimmed.ends_with(".html") => trimmed.to_owned(),
        Style::Extension => format!("{trimmed}.html"),
        Style::Directory => format!("{trimmed}/index.html"),
    }
}

/// A path within the site as a browser addresses it: the base path in front,
/// then the style's own spelling of the page.
fn address(prefix: &str, style: Style, path: &str) -> String {
    format!("{prefix}{}", style.decorate(path))
}

/// Page `n` of a listing whose first page is at `base`.
///
/// The base is a link, so it carries the style already: it is unspelled, given
/// the pagination segment, and spelled again, which is what makes page two of
/// `/posts/` and of `/posts.html` both land beside their first page.
fn paginate(style: Style, base: &str, n: i64) -> String {
    if n <= 1 {
        return base.to_owned();
    }
    let unspelled = base.trim_end_matches('/');
    let unspelled = match style {
        Style::Extension => unspelled.strip_suffix(".html").unwrap_or(unspelled),
        Style::Directory => unspelled,
    };
    style.decorate(&format!("{unspelled}/page/{n}"))
}

/// The date layout a page uses: the site's translation of the key when it has
/// one, and the theme's English otherwise.
fn layout(words: &Words, key: &str, fallback: &str) -> String {
    let text = words.text(key);
    if text.is_empty() {
        fallback.to_owned()
    } else {
        text
    }
}

/// What an item wrote under one name, trimmed, or nothing when it did not.
fn written(item: &Item, name: &str) -> String {
    item.meta
        .iter()
        .find_map(|(key, value)| match (key.as_str(), value) {
            (key, serde_yaml::Value::String(text)) if key == name => Some(text.trim().to_owned()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The template an item names for itself, when it names one the theme may have.
///
/// The name is a template's file name and never a path, which is what keeps
/// front matter from pointing a page at a file outside the layouts it was meant
/// to choose from.
fn layout_of(item: &Item) -> String {
    let named = item
        .meta
        .iter()
        .find_map(|(key, value)| match (key.as_str(), value) {
            ("layout", serde_yaml::Value::String(name)) => Some(name.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let valid = named
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && named
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-');
    match valid {
        true => named,
        false => String::new(),
    }
}

/// A page's own description as the author wrote it, and nothing else.
///
/// This is what fills the `description` of the page's meta tag, where a person
/// reading a search result first meets the page. It is not read as markdown:
/// what a theme writes there is text, and to strip `*` from it would be to
/// edit the author's words. The excerpt is the markdown-free one.
fn described(item: &Item) -> Option<String> {
    ["description", "summary"].iter().find_map(|key| {
        item.meta.iter().find_map(|(name, value)| {
            if name != key {
                return None;
            }
            match value {
                serde_yaml::Value::String(text) if !text.trim().is_empty() => {
                    Some(text.trim().to_owned())
                }
                _ => None,
            }
        })
    })
}

/// A page's own description read as markdown, which is what a listing shows.
///
/// A description is written by the same hand as the body and with the same
/// habits -- emphasis, a link, an ampersand typed as an entity -- so it is read
/// the way a body is read. What comes out is plain text: a summary is read away
/// from its page, in a list and in a feed, where markup would be shown rather
/// than obeyed.
fn summary_of(item: &Item) -> Option<String> {
    described(item).and_then(|text| {
        let read = kite_site::skim::excerpt(&text);
        match read.trim().is_empty() {
            true => None,
            false => Some(read),
        }
    })
}

/// The name of the program that drew the page, on every page of the site.
///
/// A page that names a generator itself keeps its own: the tag is the site's
/// statement about itself, and a theme that makes one has made it.
pub(crate) fn generated(page: String) -> String {
    if page.contains("name=\"generator\"") {
        return page;
    }
    match page.find("</head>") {
        Some(at) => format!(
            "{}<meta name=\"generator\" content=\"{}\">\n{}",
            &page[..at],
            generator(),
            &page[at..]
        ),
        None => page,
    }
}

/// How a site credits the program that built it: Kite and the version, or
/// Kite alone for a build that has none.
/// What writes a site, as every page and every file beside them says it.
pub(crate) fn generator() -> String {
    let version = kite_core::VERSION;
    match version.is_empty() || version == "dev" {
        true => "Kite".to_owned(),
        false => format!("Kite {}", version.trim_start_matches('v')),
    }
}

/// About how long a page takes to read: 220 words a minute for text written
/// with spaces, 400 characters a minute for text written without.
fn reading_time(words: i64, cjk: i64) -> i64 {
    const SPACED: i64 = 220;
    const DENSE: i64 = 400;
    let spaced = words - cjk;
    let whole = SPACED * DENSE;
    ((spaced * DENSE + cjk * SPACED + whole - 1) / whole).max(1)
}

/// The route an item's kind gives it, with `:slug` and `:kind` filled in.
fn expand(route: &str, kind: &str, slug: &str) -> String {
    route
        .replace(":kind", kind)
        .replace(":slug", slug)
        .trim_end_matches('/')
        .to_owned()
}

/// Every path the site answers, and what it answers with.
fn routes(
    pages: &[Page],
    kinds: &[Kind],
    taxonomies: &[String],
    config: &Config,
) -> HashMap<String, Route> {
    let prefix = path_prefix(&config.site.base_url);
    let style = Style::of(config);
    let mut routes = HashMap::new();
    let key = |path: &str| path.trim_matches('/').to_owned();
    let size = config.build.page_size.max(1);

    // A site published under a path is addressed under it too: the plan's URLs
    // carry the path, which is what lets a preview be the same site under a
    // longer one.
    let home = address(&prefix, style, "");
    routes.insert(key(&home), Route::Home { page: 1 });
    let listed =
        (pages.iter().filter(|page| page.kind.kind == "post").count() as i64 + size - 1) / size;
    for page in 2..=listed.max(1) {
        routes.insert(key(&paginate(style, &home, page)), Route::Home { page });
    }

    for kind in kinds {
        let total = pages
            .iter()
            .filter(|page| page.kind.kind == kind.kind)
            .count() as i64;
        let last = ceil_div(total, size).max(1);
        let list = address(&prefix, style, &kind_slug(kind));
        routes.insert(
            key(&list),
            Route::List {
                kind: kind.kind.clone(),
                page: 1,
            },
        );
        for page in 2..=last {
            routes.insert(
                key(&paginate(style, &list, page)),
                Route::List {
                    kind: kind.kind.clone(),
                    page,
                },
            );
        }
    }

    for taxonomy in taxonomies {
        routes.insert(
            key(&address(&prefix, style, &term::slug(taxonomy))),
            Route::Taxonomy {
                name: taxonomy.clone(),
            },
        );
    }
    // A term's paths come from the terms the pages actually use.
    for page in pages {
        for term in &page.terms {
            let base = address(
                &prefix,
                style,
                &format!("{}/{}", term::slug(&term.taxonomy), term.slug),
            );
            let total = pages
                .iter()
                .filter(|other| {
                    other
                        .terms
                        .iter()
                        .any(|filed| filed.taxonomy == term.taxonomy && filed.slug == term.slug)
                })
                .count() as i64;
            let last = ceil_div(total, size).max(1);
            if !routes.contains_key(&key(&base)) {
                for number in 1..=last {
                    routes.insert(
                        key(&paginate(style, &base, number)),
                        Route::Term {
                            taxonomy: term.taxonomy.clone(),
                            term: term.slug.clone(),
                            page: number,
                        },
                    );
                }
            }
        }
    }

    for (at, page) in pages.iter().enumerate() {
        routes.insert(key(&page.url), Route::Single(at));
    }
    routes
}

/// The path a base URL puts the site under: `/blog` for
/// `https://example.com/blog`, and nothing for a site at the root.
fn path_prefix(base_url: &str) -> String {
    let Some(rest) = base_url.split_once("://").map(|(_, rest)| rest) else {
        return String::new();
    };
    let path = rest.find('/').map(|at| &rest[at..]).unwrap_or("");
    let path = path.split(['?', '#']).next().unwrap_or(path);
    path.trim_end_matches('/').to_owned()
}

/// Whether a link leaves the site: it names a scheme, a host, or only the
/// part of the page it points at.
fn external(path: &str) -> bool {
    if path.starts_with('#') || path.starts_with('?') || path.starts_with("//") {
        return true;
    }
    match path.split_once(':') {
        Some((scheme, _)) if !scheme.is_empty() => scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')),
        _ => false,
    }
}

/// How many pages `total` items make at `size` a page, never fewer than one.
fn ceil_div(total: i64, size: i64) -> i64 {
    let size = size.max(1);
    (total + size - 1) / size
}

/// Where a kind's listing lives.
fn kind_slug(kind: &Kind) -> String {
    kind.dir.trim_matches('/').to_owned()
}

/// Where the listing of the kind by this name lives, which is the directory it
/// is configured under.
fn kind_slug_of(kind: &str, kinds: &[Kind]) -> String {
    match kinds.iter().find(|known| known.kind == kind) {
        Some(known) => kind_slug(known),
        None => kind.to_owned(),
    }
}

/// A name the way a heading spells one: `tags` is `Tags`.
fn titled(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A theme setting that is text.
fn text(value: Option<&Any>) -> Option<String> {
    match value {
        Some(Any::Str(text)) if !text.trim().is_empty() => Some(text.clone()),
        Some(Any::Int(number)) => Some(number.to_string()),
        _ => None,
    }
}

/// A theme setting that is on or off; an unwritten one is what the theme
/// documents as its default.
fn flag(value: Option<&Any>, default: bool) -> bool {
    match value {
        Some(Any::Bool(on)) => *on,
        _ => default,
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0)
}

/// What every page is given.
#[derive(Serialize)]
struct Ctx {
    site: SiteCtx,
    page: Option<PageCtx>,
    pages: Vec<Card>,
    paginator: Option<PaginatorCtx>,
    years: Vec<YearGroup>,
    terms: Vec<TermCountCtx>,
    taxonomy_links: Vec<LinkCtx>,
    nav_links: Vec<NavLink>,
    /// What a `<meta name="description">` says, when the page says one.
    description: Option<String>,
}

#[derive(Serialize, Clone)]
struct SiteCtx {
    title: String,
    description: String,
    language: String,
    author: String,
    keywords: Vec<String>,
    no_index: bool,
    head_html: String,
    footer_html: String,
    year: i32,
    theme: ThemeCtx,
    links: LinksCtx,
}

#[derive(Serialize, Clone)]
struct ThemeCtx {
    accent: String,
    favicon: Option<String>,
    font_stylesheet: Option<String>,
    show_summary: bool,
    show_toc: bool,
    show_word_count: bool,
    footer_text: Option<String>,
    copyright: Option<String>,
}

#[derive(Serialize, Clone)]
struct LinksCtx {
    home: String,
    archive: String,
    rss: String,
}

#[derive(Serialize)]
struct PageCtx {
    title: String,
    /// `home`, `list`, `single`, `taxonomy`, `term` or `404`.
    kind: String,
    permalink: String,
    date: Option<DateCtx>,
    description: Option<String>,
    /// The body as HTML. A theme puts it in the page as it stands: it is the
    /// product of the renderer, not the author's text.
    content: String,
    toc: Vec<HeadingCtx>,
    words: i64,
    minutes: i64,
    terms: Vec<LinkCtx>,
    prev: Option<LinkCtx>,
    next: Option<LinkCtx>,
}

impl PageCtx {
    fn listing(kind: &str, title: &str, permalink: &str) -> Self {
        PageCtx {
            title: title.to_owned(),
            kind: kind.to_owned(),
            permalink: permalink.to_owned(),
            date: None,
            description: None,
            content: String::new(),
            toc: Vec::new(),
            words: 0,
            minutes: 0,
            terms: Vec::new(),
            prev: None,
            next: None,
        }
    }
}

#[derive(Serialize)]
struct Card {
    title: String,
    permalink: String,
    date: Option<DateCtx>,
    excerpt: String,
    terms: Vec<LinkCtx>,
}

#[derive(Serialize)]
struct DateCtx {
    iso: String,
    short: String,
    long: String,
    year: i32,
    show_year: bool,
}

impl DateCtx {
    fn of(date: &Date) -> Self {
        DateCtx {
            iso: date.iso.clone(),
            short: date.short.clone(),
            long: date.long.clone(),
            year: date.year,
            show_year: date.show_year,
        }
    }
}

#[derive(Serialize)]
struct HeadingCtx {
    id: String,
    text: String,
}

#[derive(Serialize)]
struct LinkCtx {
    name: String,
    url: String,
}

#[derive(Serialize)]
struct TermCountCtx {
    name: String,
    url: String,
    count: i64,
}

#[derive(Serialize)]
struct YearGroup {
    heading: String,
    pages: Vec<Card>,
}

#[derive(Serialize)]
struct PaginatorCtx {
    page: i64,
    total_pages: i64,
    total_items: i64,
    has_prev: bool,
    has_next: bool,
    prev_url: String,
    next_url: String,
}

#[derive(Serialize)]
struct NavLink {
    name: String,
    url: String,
    current: bool,
}

impl NavLink {
    fn new(name: &str, url: &str, here: &str) -> Self {
        NavLink {
            name: name.to_owned(),
            url: url.to_owned(),
            current: url == here,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Reads a description the way a page does, starting from a body whose
    /// front matter says only what the test wants it to say.
    fn read(description: &str) -> (Option<String>, Option<String>) {
        let item = item_with(description);
        (described(&item), summary_of(&item))
    }

    /// An item whose front matter carries one description.
    fn item_with(description: &str) -> kite_site::item::Item {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        // Quoted, so that a description made only of markup is still a string
        // to YAML rather than a value YAML refuses.
        let quoted = format!("'{}'", description.replace('\'', "''"));
        let root = std::env::temp_dir().join(format!(
            "kite-described-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).expect("create the project");
        std::fs::write(root.join("kite.yaml"), "site:\n  title: A site\n")
            .expect("write the project");
        let config = kite_site::config::load(&root).expect("load the project");
        let kinds = types::kinds(&config).expect("declares");
        let post = kinds
            .iter()
            .find(|kind| kind.kind == "post")
            .expect("a post kind");
        let source = format!(
            "---\nid: 01M8BTG9AAABDF6KTT6EKYWD99\ntitle: A note\nslug: a-note\nstatus: published\ndescription: {quoted}\n---\n\nThe body speaks here.\n"
        );
        let item =
            kite_site::item::decode(post, "content/posts/a-note", "index.md", source.as_bytes())
                .expect("an item");
        std::fs::remove_dir_all(&root).ok();
        item
    }

    #[test]
    fn a_description_is_quoted_as_written_and_summarized_as_read() {
        let (quoted, summarized) = read("Written to stand *alone*.");
        // What fills the page's meta tag is the author's own words: a search
        // result shows them, and stripping `*` would edit the author.
        assert_eq!(quoted.as_deref(), Some("Written to stand *alone*."));
        // What a list shows is those words as a reader would have read them.
        assert_eq!(summarized.as_deref(), Some("Written to stand alone."));
    }

    #[test]
    fn a_description_that_is_only_markup_leaves_the_body_to_speak() {
        let (quoted, summarized) = read("**");
        assert_eq!(quoted.as_deref(), Some("**"));
        assert_eq!(summarized, None, "nothing to quote, so the body is used");
    }

    #[test]
    fn an_excerpt_that_no_page_describes_is_the_opening_of_the_body() {
        // The same rule skim applies to a body it reads on its own.
        assert_eq!(
            kite_site::skim::excerpt("The *opening* of it."),
            "The opening of it."
        );
    }

    #[test]
    fn the_credit_is_written_before_the_first_plugin_has_its_say() {
        // Go registers the generator on the hook bus at `DefaultPriority` and
        // a plugin's injection at `DefaultPriority+1`, so a page carrying both
        // has the meta tag above the plugin's. A build diff caught this: the
        // two lines were the right lines in the wrong order, which is a
        // different file.
        let theme = "<html><head><title>a</title></head><body></body></html>";
        let page = "<meta name=\"probe\" content=\"from-a-plugin\">\n";
        let after = generated(theme.to_owned());
        let at = after.find("</head>").expect("a head to close");
        let both = format!("{}{page}{}", &after[..at], &after[at..]);
        let credit = both.find("name=\"generator\"").expect("a credit");
        let plugin = both.find("name=\"probe\"").expect("the plugin's line");
        assert!(credit < plugin, "the credit comes first: {both}");
    }
}
