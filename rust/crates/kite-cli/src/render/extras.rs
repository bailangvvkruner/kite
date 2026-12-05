//! The files a build writes beside the pages: the site's feed and its sitemap.
//!
//! They are read off the plan, not off the project, so that what a server
//! answers and what a build wrote are the same bytes: the plan already decided
//! which pages exist, what they are called, which of them are empty, and in what
//! order a build writes them.
//!
//! Both are XML written the way the Go side's `encoding/xml` writes it -- two
//! spaces a level, an element that holds text on one line, no self-closing tags
//! -- because the files are compared byte for byte.

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::SecondsFormat;

use crate::account::{RangeError, wanted};
use crate::render::site::{Planned, PlannedItem, Site, generator};
use crate::render::time;
use kite_site::term;

/// One file of the site that is not a page.
pub struct Extra {
    /// The bytes a build would write, shared rather than copied: the same feed
    /// answers every request for it, and a name that costs nothing to hand over
    /// is what makes an XML file as cheap to send as an empty answer.
    pub body: axum::body::Bytes,
    pub content_type: &'static str,
}

/// What an XML file is served as, which is what the Go side's MIME table says
/// for the name it is written under.
const XML: &str = "text/xml; charset=utf-8";

impl Site {
    /// The files this site's completion hooks write, by the path within the
    /// site.
    ///
    /// Kept once built: the feed and the sitemap are the same bytes for as long
    /// as the site is, and the price of drawing them is not one a reader of
    /// either should pay twice.
    pub(crate) fn extras(&self) -> &BTreeMap<String, axum::body::Bytes> {
        self.written().get_or_init(|| {
            let config = self.config();
            let planned = self.planned();
            let mut files = BTreeMap::new();
            if config.build.sitemap {
                files.insert(
                    "sitemap.xml".to_owned(),
                    axum::body::Bytes::from(sitemap(self, &planned)),
                );
            }
            if config.build.feed {
                // Every name the feed is published under is the same feed, told
                // where it is: a reader that found it at an alias is given that
                // alias as the feed's own address.
                let names = std::iter::once("rss.xml".to_owned())
                    .chain(config.build.feed_aliases.iter().cloned());
                for name in names {
                    files.insert(
                        name.clone(),
                        axum::body::Bytes::from(feed(self, &planned, &name)),
                    );
                }
            }
            // Include files emitted by WASM `build_complete` hooks so live preview
            // serves the same plugin artifacts (e.g. `plugins/search/index.json`)
            // as `kite build`.
            if let Ok(emitted) = self.run_build_complete() {
                for (path, bytes) in emitted {
                    files.insert(path, axum::body::Bytes::from(bytes));
                }
            }
            files
        })
    }

    /// The file the site has at this path, when one of its hooks wrote it.
    ///
    /// A build writes these after the pages and over any static file of the
    /// same name, so a server answers them before it looks at the disk.
    pub(crate) fn extra(&self, path: &str) -> Option<Extra> {
        let path = path.split(['?', '#']).next().unwrap_or(path);
        let path = path.strip_prefix(self.prefix())?;
        // The path a build wrote it under, read the way Go's `path.Clean`
        // reads a request's: `//rss.xml`, `/rss.xml/` and `/a/../rss.xml` all
        // name the same file.
        let mut segments: Vec<&str> = Vec::new();
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    segments.pop();
                }
                written => segments.push(written),
            }
        }
        let name = segments.join("/");
        self.extras().get(&name).map(|body| Extra {
            body: body.clone(),
            content_type: content_type_for(&name),
        })
    }
}

/// MIME type for a generated extra file by its extension.
fn content_type_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "xml" => XML,
        "json" => "application/json; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "svg" => "image/svg+xml",
        "txt" | "md" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Serves one file the way `http.ServeContent` serves one whose modification
/// time is not known: no name to keep it under, a range of it answered, and the
/// whole of it otherwise.
pub(crate) fn served(file: Extra, head: bool, headers: &HeaderMap) -> Response {
    let size = file.body.len();
    let asked = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let span = match asked.map(|range| wanted(range, size)) {
        Some(Err(RangeError::Malformed)) => return unsatisfied("invalid range", None),
        Some(Err(RangeError::NotOverlapping)) => {
            return unsatisfied("invalid range: failed to overlap", Some(size));
        }
        Some(Ok(span)) => span,
        None => None,
    };

    let mut body = file.body;
    let mut length = size;
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, file.content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCEPT_RANGES, "bytes");
    if let Some(span) = span {
        let last = span.start + span.length - 1;
        response = response.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {}-{last}/{size}", span.start),
        );
        // A part names a slice of the same bytes rather than a copy of them.
        body = body.slice(span.start..span.start + span.length);
        length = span.length;
    }
    response = response.header(header::CONTENT_LENGTH, length.to_string());
    if head {
        body = axum::body::Bytes::new();
    }
    response
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// A range that cannot be answered, in the words `http.ServeContent` uses.
///
/// The name the file was to be kept under is dropped with it: an error is not
/// the file, and a cache told to keep the error as one would keep it for a
/// year (`serveError` in Go's `net/http` deletes the same four names).
fn unsatisfied(text: &str, size: Option<usize>) -> Response {
    let mut response = Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(size) = size {
        response = response.header(header::CONTENT_RANGE, format!("bytes */{size}"));
    }
    response
        .body(Body::from(format!("{text}\n")))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `sitemap.xml`: every page of the site that says something, and when it last
/// did.
fn sitemap(site: &Site, planned: &[Planned]) -> Vec<u8> {
    let base = &site.config().site.base_url;
    let mut root = Node::group(
        "urlset",
        &[("xmlns", "http://www.sitemaps.org/schemas/sitemap/0.9")],
    );
    for page in planned.iter().filter(|page| !page.empty) {
        let mut url = Node::group("url", &[]);
        url.push(Node::text("loc", &absolute(base, &page.url)));
        // A page that has never been edited has no date to give, and a date of
        // zero is not one; the sitemap leaves it out rather than lying.
        if let Some(item) = &page.item
            && item.updated_at != 0
        {
            url.push(Node::text("lastmod", &stamp(item.updated_at)));
        }
        root.push(url);
    }
    document(root)
}

/// The feed, as the file of this name: RSS 2.0, with as many items as the site
/// asks for, newest first.
fn feed(site: &Site, planned: &[Planned], name: &str) -> Vec<u8> {
    let config = site.config();
    let base = &config.site.base_url;
    let limit = match config.build.feed_limit {
        asked if asked > 0 => asked as usize,
        _ => 20,
    };
    // Only the kinds a site feeds are fed, which is the kinds it says it lists
    // in a feed: a page is in the feed because of what it is, not where it is.
    let fed: Vec<&str> = site
        .kinds()
        .iter()
        .filter(|kind| kind.feed)
        .map(|kind| kind.kind.as_str())
        .collect();
    let mut entries: Vec<&Planned> = planned
        .iter()
        .filter(|page| !page.empty)
        .filter(|page| {
            page.item
                .as_ref()
                .is_some_and(|item| fed.contains(&item.kind.as_str()))
        })
        .collect();
    entries.sort_by(|a, b| {
        let left = a.item.as_ref().expect("an entry is a page with an item");
        let right = b.item.as_ref().expect("an entry is a page with an item");
        right
            .published_at
            .cmp(&left.published_at)
            .then_with(|| right.id.cmp(&left.id))
    });
    entries.truncate(limit);

    let mut root = Node::group("rss", &[("version", "2.0")]);
    if !base.is_empty() {
        root.attr("xmlns:atom", "http://www.w3.org/2005/Atom");
    }
    let covered = entries.iter().any(|page| {
        page.item
            .as_ref()
            .is_some_and(|item| !item.cover.trim().is_empty())
    });
    if covered {
        root.attr("xmlns:media", "http://search.yahoo.com/mrss/");
    }

    let mut channel = Node::group("channel", &[]);
    channel.push(Node::text("title", &config.site.title));
    channel.push(Node::text("link", base));
    channel.push(Node::text("description", &config.site.description));
    if !config.site.language.is_empty() {
        channel.push(Node::text("language", &config.site.language));
    }
    channel.push(Node::text("generator", &generator()));
    if let Some(first) = entries
        .first()
        .and_then(|page| page.item.as_ref().and_then(|item| item.published_at))
    {
        channel.push(Node::text("lastBuildDate", &rfc1123(first)));
    }
    if !base.is_empty() {
        channel.push(Node::leaf(
            "atom:link",
            &[
                ("href", &under(base, name)),
                ("rel", "self"),
                ("type", "application/rss+xml"),
            ],
        ));
    }
    for page in entries {
        let item = page.item.as_ref().expect("an entry is a page with an item");
        let mut entry = Node::group("item", &[]);
        entry.push(Node::text("title", &page.title));
        entry.push(Node::text("link", &absolute(base, &page.url)));
        entry.push(Node::text_with(
            "guid",
            &[("isPermaLink", "false")],
            &item.id,
        ));
        if let Some(published) = item.published_at {
            entry.push(Node::text("pubDate", &rfc1123(published)));
        }
        // What a link to the item shows: what it says about itself, or else
        // the opening of its text.
        let described = match item.description.is_empty() {
            true => page.excerpt.as_str(),
            false => item.description.as_str(),
        };
        if !described.is_empty() {
            entry.push(Node::text("description", described));
        }
        for term in categories(item) {
            entry.push(Node::text("category", &term));
        }
        if let Some(addressed) = cover(base, page) {
            entry.push(Node::leaf(
                "media:content",
                &[("url", &addressed), ("medium", "image")],
            ));
        }
        channel.push(entry);
    }
    root.push(channel);
    document(root)
}

/// An item's terms, by taxonomy in name order and as the item writes them. A
/// term written twice, in one taxonomy or two, is given once; one with no
/// address is not a term at all.
fn categories(item: &PlannedItem) -> Vec<String> {
    let mut taxonomies: Vec<&(String, Vec<String>)> = item.taxonomies.iter().collect();
    taxonomies.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (_, terms) in taxonomies {
        for term in terms {
            let slug = term::slug(term);
            if slug.is_empty() || seen.contains(&slug) {
                continue;
            }
            seen.push(slug);
            out.push(term.trim().to_owned());
        }
    }
    out
}

/// An item's cover, addressed the way a theme addresses one: a full address as
/// it is, one from the site's root under the site's own path, and anything else
/// from the page's own address.
fn cover(base: &str, page: &Planned) -> Option<String> {
    let item = page.item.as_ref()?;
    let written = item.cover.trim();
    if written.is_empty() {
        return None;
    }
    let parsed = Url::parse(written);
    if parsed.refused() {
        return None;
    }
    let page_url = absolute(base, &page.url);
    let mut target = parsed;
    if target.scheme.is_none() && target.host.is_none() && target.path.starts_with('/') {
        // From the site's root, which is where the site lives under this host:
        // a cover from the root is the base URL's path and then its own.
        let start = base.find("://").map(|at| at + 3);
        let base_path = start.and_then(|start| base[start..].find('/').map(|at| start + at));
        if let Some(at) = base_path {
            target.path = format!("{}{}", base[at..].trim_end_matches('/'), target.path);
        }
    }
    Some(resolve(&page_url, &target))
}

/// `time.RFC3339`, which is what the sitemap writes a time in.
fn stamp(unix: i64) -> String {
    time::instant(unix).to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// `time.RFC1123Z`, which is what a feed writes a time in.
fn rfc1123(unix: i64) -> String {
    time::instant(unix)
        .format("%a, %d %b %Y %H:%M:%S %z")
        .to_string()
}

/// The address of a page of the site, from the site's own address.
fn absolute(base: &str, rel: &str) -> String {
    if base.is_empty() || rel.starts_with("//") {
        return rel.to_owned();
    }
    if rel.contains("://") {
        return rel.to_owned();
    }
    let Some((scheme, rest)) = base.split_once("://") else {
        return rel.to_owned();
    };
    let (host, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    if rel.starts_with('/') {
        return format!("{scheme}://{host}{}", clean(rel));
    }
    let dir = match path.rfind('/') {
        Some(at) => &path[..at + 1],
        None => "/",
    };
    format!("{scheme}://{host}{}", clean(&format!("{dir}{rel}")))
}

/// A file of the site, under the address of the site it belongs to.
fn under(base: &str, name: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        name.trim_start_matches('/')
    )
}

/// A path with its `.` and `..` segments resolved, as resolving a reference
/// does.
fn clean(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    let joined = out.join("/");
    match path.ends_with('/') && !joined.is_empty() {
        true => format!("/{joined}/"),
        false => format!("/{joined}"),
    }
}

/// As much of an address as deciding where a cover points takes: whether it
/// names a scheme or a host, and its path.
struct Url {
    scheme: Option<String>,
    host: Option<String>,
    path: String,
}

impl Url {
    fn parse(written: &str) -> Self {
        let mut rest = written;
        let mut scheme = None;
        if let Some(at) = rest.find(':') {
            let named = &rest[..at];
            let ok = named
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic())
                && named
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'));
            // A bare `cover.png:80` is a path with a colon in it, not a scheme:
            // a scheme needs a name this one could be.
            if ok {
                scheme = Some(named.to_ascii_lowercase());
                rest = &rest[at + 1..];
            }
        }
        let mut host = None;
        if let Some(without) = rest.strip_prefix("//") {
            let end = without.find(['/', '?', '#']).unwrap_or(without.len());
            host = Some(without[..end].to_owned());
            rest = &without[end..];
        }
        let end = rest.find(['?', '#']).unwrap_or(rest.len());
        Self {
            scheme,
            host,
            path: rest[..end].to_owned(),
        }
    }

    /// Whether this is an address a cover may not name: anything but the web,
    /// such as `data:` or a `javascript:` one.
    fn refused(&self) -> bool {
        match &self.scheme {
            Some(scheme) => !matches!(scheme.as_str(), "http" | "https"),
            None => false,
        }
    }
}

/// A reference resolved against the address of a page, as a browser resolves
/// one: an address with a host is itself, one from the root is from the host,
/// and anything else is from the page's own directory.
fn resolve(page: &str, target: &Url) -> String {
    if target.host.is_some() {
        let scheme = target.scheme.clone().unwrap_or_else(|| {
            page.split("://")
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
        });
        return format!(
            "{scheme}://{}{}",
            target.host.as_deref().unwrap_or_default(),
            target.path
        );
    }
    if target.path.is_empty() {
        return page.to_owned();
    }
    let (origin, path) = match host_of(page) {
        Some(parts) => parts,
        None => (page, "/"),
    };
    if target.path.starts_with('/') {
        return format!("{origin}{}", clean(&target.path));
    }
    let dir = match path.rfind('/') {
        Some(at) => &path[..at + 1],
        None => "/",
    };
    format!("{origin}{}", clean(&format!("{dir}{}", target.path)))
}

/// A page's address split into its host and its path, when it has a path.
fn host_of(page: &str) -> Option<(&str, &str)> {
    let start = page.find("://")? + 3;
    let at = page[start..].find('/')?;
    Some(page.split_at(start + at))
}

/// One element of an XML document.
enum Node {
    /// An element with text in it, which Go writes on one line.
    Text {
        name: &'static str,
        attrs: Vec<(&'static str, String)>,
        text: String,
    },
    /// An element with elements in it, which Go writes one level down.
    Group {
        name: &'static str,
        attrs: Vec<(&'static str, String)>,
        children: Vec<Node>,
    },
}

impl Node {
    fn group(name: &'static str, attrs: &[(&'static str, &str)]) -> Self {
        Self::Group {
            name,
            attrs: attrs
                .iter()
                .map(|(key, value)| (*key, (*value).to_owned()))
                .collect(),
            children: Vec::new(),
        }
    }

    fn text(name: &'static str, text: &str) -> Self {
        Self::text_with(name, &[], text)
    }

    fn text_with(name: &'static str, attrs: &[(&'static str, &str)], text: &str) -> Self {
        Self::Text {
            name,
            attrs: attrs
                .iter()
                .map(|(key, value)| (*key, (*value).to_owned()))
                .collect(),
            text: text.to_owned(),
        }
    }

    /// An element with attributes and no text, which Go writes as an opening
    /// and a closing tag with nothing between them.
    fn leaf(name: &'static str, attrs: &[(&'static str, &str)]) -> Self {
        Self::text_with(name, attrs, "")
    }

    fn push(&mut self, child: Node) {
        match self {
            Self::Group { children, .. } => children.push(child),
            Self::Text { .. } => {}
        }
    }

    /// Adds an attribute to the element, which is only ever done to the root:
    /// a namespace is declared where the document begins.
    fn attr(&mut self, key: &'static str, value: &str) {
        match self {
            Self::Group { attrs, .. } | Self::Text { attrs, .. } => {
                attrs.push((key, value.to_owned()));
            }
        }
    }
}

/// A document with its declaration in front, as `encoding/xml`'s encoder
/// writes one.
fn document(root: Node) -> Vec<u8> {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    write(&root, 0, &mut out);
    out.push('\n');
    out.into_bytes()
}

fn write(node: &Node, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    match node {
        Node::Text { name, attrs, text } => {
            out.push('\n');
            out.push_str(&indent);
            open(name, attrs, out);
            escape(text, out);
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
        Node::Group {
            name,
            attrs,
            children,
        } => {
            out.push('\n');
            out.push_str(&indent);
            open(name, attrs, out);
            for child in children {
                write(child, depth + 1, out);
            }
            out.push('\n');
            out.push_str(&indent);
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
    }
}

fn open(name: &str, attrs: &[(&str, String)], out: &mut String) {
    out.push('<');
    out.push_str(name);
    for (key, value) in attrs {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        escape(value, out);
        out.push('"');
    }
    out.push('>');
}

/// The escapes `encoding/xml` writes, character for character.
fn escape(text: &str, out: &mut String) {
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            ch => out.push(ch),
        }
    }
}
