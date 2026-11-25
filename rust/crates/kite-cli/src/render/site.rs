//! The site, as the pages of it are drawn.
//!
//! One reading of the project answers every page: `kite.yaml` for what the site
//! says about itself, the scanner for the items, and the theme for the markup
//! around them. A request then picks one page out of that, which is why serving
//! a page and building it are the same work done twice for different outputs.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Serialize;

use crate::render::i18n::Words;
use crate::render::markdown::{self, Heading};
use crate::render::theme::Theme;
use crate::render::time::{self, Date};
use kite_site::config::{Any, Config};
use kite_site::scan;
use kite_site::types::{self, Kind};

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
    /// The path the site lives under, as in `https://example.com/blog`: empty
    /// for a site at the root of its host.
    prefix: String,
    build_year: i32,
    taxonomies: Vec<String>,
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

impl Site {
    /// Reads a project. A project that cannot be read is an error, because
    /// serving pages from half of one would be a lie about which half.
    pub fn open(root: &Path) -> anyhow::Result<Self> {
        let config = Self::configured(root)?;
        Self::of(root, config)
    }

    /// Reads a project as a variant would draw it, which is how a preview
    /// answers: the pages are the site's own, at the address the preview was
    /// given.
    pub fn open_as(root: &Path, variant: &Variant) -> anyhow::Result<Self> {
        let mut config = Self::configured(root)?;
        variant.apply(&mut config);
        Self::of(root, config)
    }

    /// The project's configuration, read from `kite.yaml`.
    fn configured(root: &Path) -> anyhow::Result<Config> {
        kite_site::config::load(root)
            .map_err(|err| anyhow::anyhow!("{}", err.0))
            .map_err(|err| err.context("kite.yaml"))
    }

    fn of(root: &Path, config: Config) -> anyhow::Result<Self> {
        let kinds = types::kinds(&config);
        let theme = Theme::new(root, &config.site.language)?;
        let prefix = path_prefix(&config.site.base_url);
        let build_year = time::year(&time::instant(now()));
        let (entries, _problems) = scan::scan(root, &kinds);
        let mut pages: Vec<Page> = entries
            .into_iter()
            // A draft is not on the site; the studio's own preview is where an
            // unpublished page is read.
            .filter(|entry| entry.item.status == "published")
            .map(|entry| {
                page(
                    &config,
                    &kinds,
                    &prefix,
                    theme.words(),
                    build_year,
                    entry.item,
                )
            })
            .collect();
        pages.sort_by(|a, b| {
            b.item
                .published_at
                .cmp(&a.item.published_at)
                .then_with(|| a.item.path.cmp(&b.item.path))
        });

        let taxonomies = types::taxonomy_names(&kinds);
        let routes = routes(&pages, &kinds, &taxonomies, &config);

        Ok(Site {
            root: root.to_path_buf(),
            config,
            kinds,
            theme,
            pages,
            routes,
            published: OnceLock::new(),
            prefix,
            build_year,
            taxonomies,
        })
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

    /// The pages a build would write, in the order it writes them.
    ///
    /// The feed and the sitemap are read off this plan rather than off the
    /// project, so that a server answers with the file a build wrote: the plan
    /// is what decides which pages exist, what they are called, and which of
    /// them say nothing worth listing.
    pub(crate) fn planned(&self) -> Vec<Planned> {
        let mut planned = Vec::with_capacity(self.routes.len());
        for (key, route) in &self.routes {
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
            let url = match key.is_empty() {
                true => format!("{}/", self.prefix),
                false => format!("/{key}/"),
            };
            let output = output_of(&self.prefix, &url);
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
        format!("{}/", self.prefix)
    }

    /// The site's own pages, by the path a browser asks for.
    ///
    /// A path the site does not have is its 404 page rather than nothing: the
    /// answer is a page either way, and a host's default one would not say the
    /// site's name.
    pub fn answer(&self, path: &str) -> Answer {
        let key = self.key(path);
        let Some(route) = self.routes.get(&key) else {
            return Answer {
                found: false,
                html: generated(self.not_found(path)),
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
                html: generated(html),
            },
            Err(_err) => Answer {
                found: false,
                html: generated(self.not_found(path)),
            },
        }
    }

    /// The path as the routes spell it: no leading or trailing slash, and the
    /// site's own path kept when it has one.
    fn key(&self, path: &str) -> String {
        let path = path.split(['?', '#']).next().unwrap_or(path);
        path.trim_matches('/').to_owned()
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
        let base = self.join(&term_slug(name));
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
                    url: self.join(&format!("{}/{}", term_slug(name), term_slug(&term))),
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
        let base = self.join(&format!("{}/{term}", term_slug(taxonomy)));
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
        let page = page(
            &self.config,
            &self.kinds,
            &self.prefix,
            self.theme.words(),
            self.build_year,
            item,
        );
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
        self.join(&format!("{}/{}", term_slug(&term.taxonomy), term.slug))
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
                url: self.join(&term_slug(name)),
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
    /// the order the whole list is already in.
    fn kind_pages(&self, kind: &str) -> Vec<&Page> {
        self.pages
            .iter()
            .filter(|page| page.kind.kind == kind)
            .collect()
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
        if page <= 1 {
            return base.to_owned();
        }
        format!("{}page/{page}/", base)
    }

    /// A page's neighbors: the one before it and the one after it among the
    /// items of its own kind, where the one before is the older one.
    /// The nearest items of the same kind and locale, which is the run a page
    /// lists its neighbours from: a translation next to a post in another
    /// language is no neighbour of it, as on the Go side, where a run is keyed
    /// by both.
    fn neighbors(&self, at: usize) -> (Option<LinkCtx>, Option<LinkCtx>) {
        let page = &self.pages[at];
        let of_kind: Vec<usize> = self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, other)| {
                other.kind.kind == page.kind.kind && other.item.locale == page.item.locale
            })
            .map(|(at, _)| at)
            .collect();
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
            of_kind.get(position + 1).copied().map(link),
            position
                .checked_sub(1)
                .and_then(|before| of_kind.get(before).copied())
                .map(link),
        )
    }

    /// A path within the site, with the site's own prefix in front of it.
    fn join(&self, path: &str) -> String {
        let path = path.trim_matches('/');
        if path.is_empty() {
            format!("{}/", self.prefix)
        } else {
            format!("{}/{}/", self.prefix, path)
        }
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

/// Reads one item into the page it is.
fn page(
    config: &Config,
    kinds: &[Kind],
    prefix: &str,
    words: &Words,
    build_year: i32,
    item: Item,
) -> Page {
    let kind = kinds
        .iter()
        .find(|kind| kind.kind == item.kind)
        .cloned()
        .unwrap_or_default();
    let rendered = markdown::render(&item.body, &config.markdown);
    let skim = kite_site::skim::skim(&item.body);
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
    let url = format!(
        "{}/{}/",
        prefix,
        expand(&kind.route, &kind.kind, &item.slug).trim_matches('/')
    );
    let terms = item
        .taxonomies
        .iter()
        .flat_map(|(taxonomy, terms)| {
            terms.iter().map(move |name| Term {
                taxonomy: taxonomy.clone(),
                name: name.clone(),
                slug: term_slug(name),
            })
        })
        .collect();

    Page {
        excerpt: described(&item).unwrap_or_else(|| skim.excerpt.clone()),
        skim_excerpt: skim.excerpt,
        content: rendered.html,
        toc: rendered.toc,
        date,
        words: words_in_body,
        minutes,
        terms,
        output: output_of(prefix, &url),
        url,
        item,
        kind,
    }
}

/// The file a build writes a page's address as, which is also the directory a
/// bundle's own files are published under.
fn output_of(prefix: &str, url: &str) -> String {
    let rest = url.strip_prefix(prefix).unwrap_or(url).trim_matches('/');
    match rest.is_empty() {
        true => "index.html".to_owned(),
        false => format!("{rest}/index.html"),
    }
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

/// A page's own description: what its front matter says, and nothing else.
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
    let mut routes = HashMap::new();
    let key = |path: &str| path.trim_matches('/').to_owned();
    let size = config.build.page_size.max(1);

    // A site published under a path is addressed under it too: the plan's URLs
    // carry the path, which is what lets a preview be the same site under a
    // longer one.
    routes.insert(key(&format!("{prefix}/")), Route::Home { page: 1 });
    let home =
        (pages.iter().filter(|page| page.kind.kind == "post").count() as i64 + size - 1) / size;
    for page in 2..=home.max(1) {
        routes.insert(key(&format!("{prefix}/page/{page}")), Route::Home { page });
    }

    for kind in kinds {
        let total = pages
            .iter()
            .filter(|page| page.kind.kind == kind.kind)
            .count() as i64;
        let last = ceil_div(total, size).max(1);
        routes.insert(
            key(&format!("{prefix}/{}", kind_slug(kind))),
            Route::List {
                kind: kind.kind.clone(),
                page: 1,
            },
        );
        for page in 2..=last {
            routes.insert(
                key(&format!("{prefix}/{}/page/{page}", kind_slug(kind))),
                Route::List {
                    kind: kind.kind.clone(),
                    page,
                },
            );
        }
    }

    for taxonomy in taxonomies {
        routes.insert(
            key(&format!("{prefix}/{}", term_slug(taxonomy))),
            Route::Taxonomy {
                name: taxonomy.clone(),
            },
        );
    }
    // A term's paths come from the terms the pages actually use.
    for page in pages {
        for term in &page.terms {
            let base = format!("{prefix}/{}/{}/", term_slug(&term.taxonomy), term.slug);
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
                    let path = if number == 1 {
                        base.clone()
                    } else {
                        format!("{base}page/{number}/")
                    };
                    routes.insert(
                        key(&path),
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

/// A term as it appears in a URL: lower case, spaces and slashes as dashes.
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

pub(crate) fn term_slug(term: &str) -> String {
    let mut out = String::new();
    let mut dash = true;
    for ch in term.trim().chars() {
        match ch {
            '/' | ' ' | '\t' => {
                if !dash {
                    out.push('-');
                    dash = true;
                }
            }
            ch => {
                out.push(ch.to_ascii_lowercase());
                dash = false;
            }
        }
    }
    out.trim_matches('-').to_owned()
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
