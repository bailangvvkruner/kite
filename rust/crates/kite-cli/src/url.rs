//! Where an item's page lives.
//!
//! The API reports a `url` for every item, and a caller compares it against the
//! address bar. That makes it a contract, even though nothing here renders a
//! page: the same item, asked of either implementation, has to be given the
//! same address. So this is the Go resolver's arithmetic (`internal/render/url`),
//! not an approximation of it — the base URL's path, the URL style, the locale
//! prefix and the kind's route, in that order.

use kite_site::config::Config;
use kite_site::types::Kind;

/// How a link is spelled.
///
/// The style is the site's, not the caller's: a build writes the same address
/// the studio links to, which is why the file a page is written to is worked
/// out from the address rather than beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    /// `/posts/hello/`, which a static host and a dynamic server both serve.
    Directory,
    /// `/posts/hello.html`, for a host without directory indexes.
    Extension,
}

impl Style {
    /// The style a project asked for.
    pub(crate) fn of(config: &Config) -> Self {
        match config.build.url_style.as_str() {
            "extension" => Self::Extension,
            _ => Self::Directory,
        }
    }

    /// A path within the site spelled the way this style spells it.
    ///
    /// The home page is the site's root under either style, so it keeps its
    /// bare `/` and never becomes `/index.html` in a link.
    pub(crate) fn decorate(self, path: &str) -> String {
        let trimmed = path.trim_matches('/');
        if trimmed.is_empty() {
            return "/".to_owned();
        }
        match self {
            Self::Extension => format!("/{trimmed}.html"),
            Self::Directory => format!("/{trimmed}/"),
        }
    }
}

/// Builds the site's links.
///
/// It is cloned into a plugin's injector so that a template's `asset` function
/// can answer without borrowing the site for as long as the site is alive.
#[derive(Debug, Clone)]
pub struct Resolver {
    /// The base URL's path without its trailing slash: empty for a site at the
    /// root of its host, `/blog` for one under a path.
    prefix: String,
    style: Style,
    default_locale: String,
    locale_prefix: bool,
    routes: std::collections::BTreeMap<String, String>,
}

impl Resolver {
    /// Reads the resolver out of a project's configuration.
    pub fn new(config: &Config, kinds: &[Kind]) -> Self {
        Self {
            prefix: base_path(&config.site.base_url),
            style: Style::of(config),
            default_locale: config.site.language.clone(),
            locale_prefix: true,
            routes: kinds
                .iter()
                .map(|kind| (kind.kind.clone(), kind.route.clone()))
                .collect(),
        }
    }

    /// The link to a path within the site, such as `rss.xml` or `/about/`, with
    /// or without its leading slash.
    ///
    /// A full URL, a protocol-relative one, a fragment or a query comes back as
    /// it is. Unlike Hugo's `relURL`, a leading slash does not step out of the
    /// base path: a path given to Kite is always one of the site's own.
    pub fn rel(&self, link: &str) -> String {
        if external(link) {
            return link.to_owned();
        }
        format!("{}/{}", self.prefix, link.trim_start_matches('/'))
    }

    /// Where an item of `kind` with `slug` appears, for a reader of `locale`.
    pub fn for_item(&self, kind: &str, slug: &str, locale: &str) -> String {
        let path = match self.routes.get(kind) {
            Some(route) => expand(route, &[("slug", slug), ("kind", kind)]),
            // A kind this project does not declare is linked by its slug
            // alone, which is what the Go resolver does rather than refusing.
            None => format!("/{slug}"),
        };
        self.finish(locale, &path)
    }

    /// Where a taxonomy's own listing appears, for a reader of `locale`.
    ///
    /// The pattern is not a setting: the Go side hard-codes `/:taxonomy` beside
    /// its `/:taxonomy/:term`, so a site that could configure one could not the
    /// other.
    pub fn for_taxonomy(&self, taxonomy: &str, locale: &str) -> String {
        let path = expand(
            TAXONOMY_ROUTE,
            &[("taxonomy", &crate::db::term_slug(taxonomy))],
        );
        self.finish(locale, &path)
    }

    /// Where one term's listing appears, for a reader of `locale`.
    ///
    /// Every way of writing a term with the same slug leads here, which is what
    /// makes `Go` and `go` one term rather than two pages with half the items
    /// each.
    pub fn for_term(&self, taxonomy: &str, term: &str, locale: &str) -> String {
        let path = expand(
            TERM_ROUTE,
            &[
                ("taxonomy", &crate::db::term_slug(taxonomy)),
                ("term", &crate::db::term_slug(term)),
            ],
        );
        self.finish(locale, &path)
    }

    fn finish(&self, locale: &str, path: &str) -> String {
        let mut path = path.to_owned();
        if self.locale_prefix && !locale.is_empty() && locale != self.default_locale {
            path = format!("/{locale}{path}");
        }
        // The base path goes on last: under the extension style the home page
        // is /blog/, not /blog.html.
        format!("{}{}", self.prefix, self.decorate(&path))
    }

    fn decorate(&self, path: &str) -> String {
        self.style.decorate(path)
    }
}

/// Whether a link points away from this site, in which case nothing is put in
/// front of it.
///
/// A fragment, a query and a protocol-relative address all leave the site's own
/// path behind, and so does anything with a scheme: `url.Parse` reads `a:b` as
/// one, so a bare `mailto:` and an `https:` are the same answer here.
fn external(link: &str) -> bool {
    if link.starts_with('#') || link.starts_with('?') || link.starts_with("//") {
        return true;
    }
    let mut chars = link.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for ch in chars {
        match ch {
            ':' => return true,
            'a'..='z' | 'A'..='Z' | '0'..='9' | '+' | '-' | '.' => {}
            _ => return false,
        }
    }
    false
}

/// How a taxonomy's listing is addressed, before the site's own prefix.
///
/// Its terms are addressed by the pair beside it: `/tags/` lists, `/tags/go/`
/// is one term.
const TAXONOMY_ROUTE: &str = "/:taxonomy";

/// How one term's listing is addressed: the taxonomy, then the term, both by
/// their slugs. Both patterns are hard-coded on the Go side, so a site that
/// could configure one could not the other.
const TERM_ROUTE: &str = "/:taxonomy/:term";

/// The path part of a base URL, without its trailing slash.
///
/// Only the path is needed, so this does not parse a URL properly: a value with
/// no scheme is a path of its own, which is how a site says "this host, under
/// /blog".
fn base_path(base_url: &str) -> String {
    let rest = match base_url.find("://") {
        Some(at) => &base_url[at + 3..],
        None => base_url,
    };
    let rest = match base_url.find("://") {
        Some(_) => match rest.find('/') {
            Some(slash) => &rest[slash..],
            None => "",
        },
        None => rest,
    };
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    rest.trim_end_matches('/').to_owned()
}

/// Substitutes `:name` placeholders in a route pattern.
fn expand(pattern: &str, values: &[(&str, &str)]) -> String {
    if pattern.is_empty() {
        return "/".to_owned();
    }
    let mut out: Vec<String> = Vec::new();
    for segment in pattern.trim_matches('/').split('/') {
        match segment.strip_prefix(':') {
            Some(name) => {
                if let Some((_, value)) = values.iter().find(|(key, _)| *key == name) {
                    out.push(path_segments(value));
                }
            }
            None => out.push(segment.to_owned()),
        }
    }
    format!("/{}", out.join("/"))
}

/// Escapes a value one segment at a time, so a slug such as `projects/tideline`
/// is two segments rather than one holding `%2F`.
fn path_segments(value: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for part in value.split('/') {
        let escaped = match part {
            "" => continue,
            // A dot is a step up the path everywhere else; here it is a name.
            "." | ".." => "%2E".repeat(part.len()),
            part => path_escape(part),
        };
        parts.push(escaped);
    }
    parts.join("/")
}

/// Percent-encodes only what a path segment must escape.
///
/// Encoding every non-ASCII byte would turn a Chinese slug into an unreadable
/// address, so letters and digits of any script stay as they are.
pub(crate) fn path_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if safe_in_path(ch) {
            out.push(ch);
            continue;
        }
        let mut buf = [0u8; 4];
        for byte in ch.encode_utf8(&mut buf).as_bytes() {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn safe_in_path(ch: char) -> bool {
    match ch {
        'a'..='z' | 'A'..='Z' | '0'..='9' => true,
        '-' | '.' | '_' | '~' | '!' | '$' | '&' | '\'' | '(' | ')' | '*' | '+' | ',' | ';'
        | '=' | ':' | '@' => true,
        ch if ch.is_ascii() => false,
        ch => ch.is_alphabetic() || ch.is_numeric() || is_mark(ch),
    }
}

/// Whether a character is a combining mark, which a slug may keep.
fn is_mark(ch: char) -> bool {
    matches!(ch,
        '\u{0300}'..='\u{036F}'
        | '\u{1AB0}'..='\u{1AFF}'
        | '\u{1DC0}'..='\u{1DFF}'
        | '\u{20D0}'..='\u{20FF}'
        | '\u{FE20}'..='\u{FE2F}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use kite_site::types;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A project written to disk and loaded the way the server loads one, so
    /// that the tests exercise the defaults `config::load` settles rather than
    /// a struct filled in by hand.
    fn resolver(yaml: &str) -> Resolver {
        let config = load(yaml);
        let kinds = types::kinds(&config).expect("declares");
        Resolver::new(&config, &kinds)
    }

    fn load(yaml: &str) -> Config {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "kite-url-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).expect("create the project");
        std::fs::write(root.join("kite.yaml"), yaml).expect("write the project");
        let config = kite_site::config::load(&root).expect("load the project");
        let _ = std::fs::remove_dir_all(&root);
        config
    }

    #[test]
    fn an_item_is_linked_through_its_kind_route() {
        let r = resolver("site:\n  baseURL: https://example.com\n");
        assert_eq!(r.for_item("post", "hello", ""), "/posts/hello/");
        assert_eq!(r.for_item("page", "about", ""), "/about/");
    }

    #[test]
    fn the_base_path_comes_before_everything() {
        let r = resolver("site:\n  baseURL: https://example.github.io/blog/\n");
        assert_eq!(r.for_item("post", "hello", ""), "/blog/posts/hello/");
    }

    #[test]
    fn the_extension_style_names_a_file() {
        let r = resolver("site:\n  baseURL: https://example.com\nbuild:\n  urlStyle: extension\n");
        assert_eq!(r.for_item("post", "hello", ""), "/posts/hello.html");
    }

    #[test]
    fn a_locale_that_is_not_the_default_goes_in_front() {
        let r = resolver("site:\n  baseURL: https://example.com\n  language: en\n");
        assert_eq!(r.for_item("post", "hello", "en"), "/posts/hello/");
        assert_eq!(r.for_item("post", "hello", "zh"), "/zh/posts/hello/");
    }

    #[test]
    fn a_declared_kind_links_where_it_says() {
        let r = resolver(
            "site:\n  baseURL: https://example.com\ncontent:\n  types:\n    - kind: note\n      dir: notes\n",
        );
        assert_eq!(r.for_item("note", "first", ""), "/notes/first/");
    }

    #[test]
    fn a_term_is_addressed_by_its_slug_however_it_is_written() {
        let r = resolver("site:\n  baseURL: https://example.com\n");
        assert_eq!(r.for_term("tags", "Web Dev", ""), "/tags/web-dev/");
        // One slug, one page: the spelling does not change the address.
        assert_eq!(r.for_term("tags", "web-dev", ""), "/tags/web-dev/");
        assert_eq!(r.for_term("tags", " GO ", ""), "/tags/go/");

        let under = resolver("site:\n  baseURL: https://example.github.io/blog/\n");
        assert_eq!(under.for_term("tags", "Go", ""), "/blog/tags/go/");

        let extension =
            resolver("site:\n  baseURL: https://example.com\nbuild:\n  urlStyle: extension\n");
        assert_eq!(extension.for_term("tags", "Go", ""), "/tags/go.html");
    }

    #[test]
    fn a_link_inside_the_site_carries_the_base_path() {
        let r = resolver("site:\n  baseURL: https://example.com\n");
        assert_eq!(r.rel("photo.png"), "/photo.png");
        assert_eq!(r.rel("/static/photo.png"), "/static/photo.png");

        let under = resolver("site:\n  baseURL: https://example.github.io/blog/\n");
        assert_eq!(under.rel("/static/photo.png"), "/blog/static/photo.png");

        // What leaves the site is not touched: a theme may link out, and a
        // base path in front of `https://` is not a link at all.
        assert_eq!(r.rel("https://example.org/a"), "https://example.org/a");
        assert_eq!(r.rel("//cdn.example.org/a"), "//cdn.example.org/a");
        assert_eq!(r.rel("mailto:me@example.org"), "mailto:me@example.org");
        assert_eq!(r.rel("#top"), "#top");
        assert_eq!(r.rel("?q=1"), "?q=1");
        // A colon after a slash is part of the path, not a scheme.
        assert_eq!(r.rel("a/b:c"), "/a/b:c");
    }

    #[test]
    fn a_slug_is_escaped_one_segment_at_a_time() {
        let r = resolver("site:\n  baseURL: https://example.com\n");
        assert_eq!(r.for_item("post", "a b", ""), "/posts/a%20b/");
        assert_eq!(
            r.for_item("post", "projects/tideline", ""),
            "/posts/projects/tideline/"
        );
        assert_eq!(r.for_item("post", "中文", ""), "/posts/中文/");
        assert_eq!(r.for_item("post", "..", ""), "/posts/%2E%2E/");
    }
}
