//! `GET /api/v1/settings`: what a project can be configured with, and what it is
//! set to.
//!
//! Two of the four blocks are the file's own: the site's description, how new
//! items start, how listings are cut. The third is the theme's, and it is the
//! reason this answer is more than a copy of `kite.yaml`: a theme declares its
//! own settings in `theme.yaml`, so a settings form for a theme nobody on this
//! side has heard of arrives as data. The schema travels with the values, which
//! is what lets a client draw the form without knowing what any of it means.
//!
//! `writable` is the last block and the one a form needs before it draws
//! anything: every path a save may name. It is not derived from what this
//! implementation can write — a route that is not ported yet still reports the
//! path, because the list describes the configuration file, not this server.

use axum::http::header;
use axum::response::Response;

use kite_site::schema::Values;

use crate::api;
use crate::contents::{State, internal};
use crate::wire;

/// Every configuration path the API accepts, in the order the Go side lists it.
///
/// A list rather than a rule: the configuration file is the one place where a
/// mistake breaks the whole site, so a client cannot reach a key nobody designed
/// a control for.
pub const SETTABLE: [&str; 15] = [
    "site.title",
    "site.description",
    "site.baseURL",
    "site.language",
    "site.author",
    "site.keywords",
    "site.timezone",
    "site.noindex",
    "site.headHTML",
    "site.footerHTML",
    "content.defaultCategory",
    "theme.name",
    "build.pageSize",
    "build.feedLimit",
    "plugins.enabled",
];

/// The prefix that covers the keys a theme declares for itself. They cannot be
/// listed above because only the theme knows them; each is checked against the
/// theme's own schema instead.
pub const SETTABLE_PREFIX: &str = "theme.settings.";

/// The prefix that covers the site's menus, one path each, as `menus.main`.
pub const MENUS_PREFIX: &str = "menus.";

/// `GET /api/v1/settings`.
pub async fn get(state: &State) -> Response {
    let project = state.project().await;
    let config = &project.config;
    let theme = &project.theme;

    let mut writable: Vec<String> = SETTABLE.iter().map(|path| (*path).to_owned()).collect();
    writable.push(format!("{SETTABLE_PREFIX}*"));
    writable.push(format!("{MENUS_PREFIX}*"));

    let settings = wire::Settings {
        site: wire::SiteSettings {
            title: config.site.title.clone(),
            description: config.site.description.clone(),
            base_url: config.site.base_url.clone(),
            language: config.site.language.clone(),
            author: config.site.author.clone(),
            keywords: config.site.keywords.0.clone(),
            timezone: config.site.timezone.clone(),
            noindex: config.site.no_index,
            head_html: config.site.head_html.clone(),
            footer_html: config.site.footer_html.clone(),
        },
        content: wire::ContentSettings {
            default_category: config.content.new_category(&config.site.language),
        },
        build: wire::BuildSettings {
            page_size: config.build.page_size,
            feed_limit: config.build.feed_limit,
            // What the theme declares, and over it what the site says: a site
            // that has an opinion about how long a page is keeps it.
            pagination: page_sizes(&theme.pagination, &config.build.pagination),
        },
        theme: wire::ThemeSettings {
            name: config.theme.name.clone(),
            schema: theme.settings.clone(),
            values: theme.settings.resolve(&config.theme.settings),
            menus: theme
                .menus
                .iter()
                .map(|menu| wire::ThemeMenu {
                    name: menu.name.clone(),
                    label: menu.label.clone(),
                    description: menu.description.clone(),
                    depth: menu.levels(),
                })
                .collect(),
        },
        menus: config
            .menus
            .iter()
            .map(|(name, entries)| (name.clone(), menu_entries(entries)))
            .collect(),
        writable,
    };

    let mut response = match api::succeed(&settings) {
        Ok(response) => response,
        Err(err) => return internal(err.into()),
    };
    // A configuration form saves with `If-Match`, so the answer has to say which
    // revision it was drawn from: the digest of the file's own bytes.
    if let Some(etag) = header_value(&project.revision) {
        response.headers_mut().insert(header::ETAG, etag);
    }
    response
}

/// The page sizes in force: what the theme asks for, overlaid with what the site
/// says, since `build.pagination` is the site's last word on its own listings.
fn page_sizes(
    from_theme: &std::collections::BTreeMap<String, i64>,
    from_site: &std::collections::BTreeMap<String, i64>,
) -> std::collections::BTreeMap<String, i64> {
    let mut out = from_theme.clone();
    for (kind, size) in from_site {
        out.insert(kind.clone(), *size);
    }
    out
}

/// A stored menu as it travels: the fields `kite.yaml` holds, in that order.
fn menu_entries(entries: &[kite_site::config::MenuEntry]) -> Vec<wire::MenuEntry> {
    entries
        .iter()
        .map(|entry| wire::MenuEntry {
            name: entry.name.clone(),
            url: entry.url.clone(),
            params: entry.params.clone(),
            children: menu_entries(&entry.children),
        })
        .collect()
}

/// A revision as an `ETag` header value: quoted, so that it is a strong
/// validator and a client cannot mistake it for text to send unquoted.
fn header_value(revision: &str) -> Option<axum::http::HeaderValue> {
    axum::http::HeaderValue::from_str(&format!("\"{revision}\"")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_site_that_says_nothing_about_a_listing_takes_the_themes_page_size() {
        let theme = BTreeMap::from([("home".to_owned(), 5)]);
        let sizes = page_sizes(&theme, &BTreeMap::new());
        assert_eq!(sizes.get("home"), Some(&5));
    }

    #[test]
    fn a_site_that_says_how_long_a_page_is_keeps_its_own_answer() {
        let theme = BTreeMap::from([("home".to_owned(), 5), ("list".to_owned(), 20)]);
        let site = BTreeMap::from([("home".to_owned(), 3)]);
        let sizes = page_sizes(&theme, &site);
        assert_eq!(sizes.get("home"), Some(&3), "the site has the last word");
        assert_eq!(sizes.get("list"), Some(&20), "and only about its own keys");
    }

    #[test]
    fn every_path_a_save_may_name_is_listed_once() {
        assert_eq!(SETTABLE.len(), 15);
        assert!(
            !SETTABLE.iter().any(|path| path.ends_with('*')),
            "the wildcards are added where they cover a prefix, not listed as paths"
        );
    }

    #[test]
    fn a_revision_is_a_quoted_strong_validator() {
        let value = header_value("sha256:abc").expect("a digest is header text");
        assert_eq!(value, "\"sha256:abc\"");
    }
}
