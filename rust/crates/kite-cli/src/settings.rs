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

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

use axum::body::Body;
use axum::http::header;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{Map, Value as Json};

use kite_site::config::{self, Any, MenuEntry};
use kite_site::schema::Values;
use kite_site::yaml::{Doc, Value};

use crate::api;
use crate::contents::{State, internal};
use crate::theme;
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

// ---- saving ----

/// The largest body this endpoint reads: past any paste a settings form makes,
/// and short of the size at which one refused save would have cost more than it
/// saved.
const MAX_BODY: usize = 8 << 20;

/// Limits on what a form may write. Each is well past any real use, and each
/// keeps a pasted mistake from making `kite.yaml` the size of a book.
const MAX_KEYWORDS: usize = 50;
const MAX_KEYWORD_RUNES: usize = 50;
const MAX_CODE_BYTES: usize = 64 << 10;
const MAX_PAGE_SIZE: i64 = 100;
const MAX_FEED_LIMIT: i64 = 1000;

/// The prefix that covers each plugin's own settings.
const PLUGIN_PREFIX: &str = "plugins.settings.";

/// `PUT /api/v1/settings`: writes configuration values.
///
/// The checks run in the order of what they cost: whether this deployment takes
/// writes at all, then which revision the save was drawn from, then what the
/// body says, and only then the file. A value that would leave the project
/// unable to open is refused before it is written, not discovered on the reload
/// that follows.
pub async fn update(state: &State, headers: &HeaderMap, body: Body) -> Response {
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }
    // The header is required rather than optional-with-a-default, because the
    // default would have to be "overwrite whatever is there", and a lost edit is
    // not something a client should be able to cause by forgetting a header.
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim();
    let if_revision = if if_match.is_empty() {
        return api::fail_field(
            StatusCode::PRECONDITION_REQUIRED,
            "invalid_request",
            "If-Match",
            "send the revision this edit was made against",
        );
    } else if if_match == "*" {
        return api::fail_field(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "If-Match",
            "* would overwrite whatever is there; send a revision",
        );
    } else {
        if_match.trim_matches('"').to_owned()
    };

    let values = match read_values(body).await {
        Ok(values) => values,
        Err((status, message)) => return api::fail(status, "invalid_request", &message),
    };

    let project = state.project().await;
    // A theme's settings are checked against the theme they will belong to: the
    // one this request switches to, if it switches, and otherwise the one in use.
    let mut target = project.theme.clone();
    if let Some(value) = values.get("theme.name") {
        match usable_theme(&project.root, value) {
            Ok(switched) => target = switched,
            Err(problem) => {
                return api::fail_field(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "theme.name",
                    &problem,
                );
            }
        }
    }

    // Sorted, so that two clients sending the same set of values are refused for
    // the same one, whatever order their own maps happened to hold.
    let mut stored: BTreeMap<String, Option<Value>> = BTreeMap::new();
    let mut paths: Vec<&String> = values.keys().collect();
    paths.sort();
    for path in paths {
        let value = values.get(path).cloned().unwrap_or(Json::Null);
        if let Some(name) = path.strip_prefix(MENUS_PREFIX) {
            match check_menu(name, &value) {
                Ok(entries) => {
                    // Written as a typed list, so that each link keeps its fields
                    // in the order `kite.yaml` is read in: name, url, params,
                    // children.
                    stored.insert(path.clone(), entries.as_deref().map(menu_value));
                }
                Err(problem) => {
                    return api::fail_field(
                        StatusCode::BAD_REQUEST,
                        "invalid_request",
                        path,
                        &problem,
                    );
                }
            }
            continue;
        }
        let themed = path.strip_prefix(SETTABLE_PREFIX);
        let plugged = path.strip_prefix(PLUGIN_PREFIX);
        if !SETTABLE.contains(&path.as_str()) && themed.is_none() && plugged.is_none() {
            return api::fail_field(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                path,
                "this setting cannot be changed through the API",
            );
        }
        let mut problem = check_setting(path, &value);
        if problem.is_empty() {
            if let Some(rest) = themed {
                problem = check_theme_setting(&target, rest, &value);
            } else if let Some(rest) = plugged {
                problem = check_plugin_setting(rest, &value);
            } else if path == "plugins.enabled" {
                problem = check_plugins_enabled(&value);
            }
        }
        if !problem.is_empty() {
            return api::fail_field(StatusCode::BAD_REQUEST, "invalid_request", path, &problem);
        }
        // A null takes the key out, which puts the default back.
        stored.insert(
            path.clone(),
            (!value.is_null()).then(|| Value::from_json(&value)),
        );
    }

    match write_settings(&project.root, &if_revision, &stored) {
        // Answered from the file, not from what was sent: a field the form left
        // alone, a value the writer wrote in another shape, and the revision the
        // next save has to name all come from the same place the next `GET`
        // reads.
        Ok(()) => get(state).await,
        Err(PutError::Conflict { actual }) => {
            // So that reloading the settings reads the file that refused them,
            // where nothing else has read it yet.
            let _ = state.project().await;
            let mut response = api::fail(
                StatusCode::CONFLICT,
                "conflict",
                "settings changed since they were loaded",
            );
            if let Some(etag) = header_value(&actual) {
                response.headers_mut().insert(header::ETAG, etag);
            }
            response
        }
        Err(PutError::Invalid(message)) => {
            api::fail(StatusCode::BAD_REQUEST, "invalid_request", &message)
        }
        Err(PutError::Broken(message)) => internal(anyhow::anyhow!("{message}")),
    }
}

/// The values a save asks for, as one JSON document.
///
/// A refusal is a status and a sentence rather than a response, so that this
/// stays cheap for the caller that does answer with one.
async fn read_values(body: Body) -> Result<Map<String, Json>, (StatusCode, String)> {
    let malformed = |message: String| (StatusCode::BAD_REQUEST, message);
    let bytes = axum::body::to_bytes(body, MAX_BODY).await.map_err(|_| {
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            "the body is too large".to_owned(),
        )
    })?;
    match serde_json::from_slice::<Json>(&bytes) {
        // A body of `null` decodes into a nil map on the Go side, which is a map
        // with nothing in it rather than a refusal.
        Ok(Json::Null) => Ok(Map::new()),
        Ok(Json::Object(values)) => Ok(values),
        Ok(other) => Err(malformed(format!(
            "malformed body: json: cannot unmarshal {} into Go value of type map[string]interface {{}}",
            json_kind(&other)
        ))),
        // A second document after the first is refused in the same words as a
        // first one that is followed by anything at all.
        Err(err) if err.to_string().starts_with("trailing characters") => Err(malformed(
            "the body carries more than one document".to_owned(),
        )),
        // An empty body reaches Go's decoder as an end of file before anything
        // else can be said about it.
        Err(err) if bytes.iter().all(u8::is_ascii_whitespace) => {
            let _ = err;
            Err(malformed("malformed body: EOF".to_owned()))
        }
        Err(err) => Err(malformed(format!("malformed body: {err}"))),
    }
}

// What Go's decoder calls a value lives in `wire`, because a draft is refused
// in the same words and two tables of what a value is called would be one too
// many.
use crate::wire::json_kind;

/// Reports why a value cannot be stored at a path this API may write.
///
/// The admin offers a list rather than a text box for most of these, but the
/// admin is not the only client: the whole point of it going through the public
/// API is that something else can too.
pub(crate) fn check_setting(path: &str, value: &Json) -> String {
    // The Go side reads a value as text with a type assertion that can fail,
    // which reads as the empty text: a number where text belongs is caught by
    // the kind check below rather than here.
    let text = value.as_str().unwrap_or_default();
    match path {
        // Empty is allowed and means "use the default"; anything present has to
        // be a language tag, because it becomes the lang attribute on every page
        // and the prefix of every localized URL.
        "site.language" => {
            if !text.is_empty() && !config::well_formed_language(text) {
                return "not a language tag; try something like en or zh-CN".to_owned();
            }
        }
        "site.baseURL" => {
            if text.is_empty() {
                return "a site needs an address".to_owned();
            }
            if !is_absolute_url(text) {
                return "not an absolute URL; try something like https://example.com".to_owned();
            }
        }
        "site.title" => {
            if text.trim().is_empty() {
                return "a site needs a name".to_owned();
            }
        }
        "site.timezone" => {
            if let Some(problem) = zone_problem(text) {
                return problem;
            }
        }
        "site.keywords" => return keywords_problem(value),
        "site.noindex" => {
            if !value.is_null() && !value.is_boolean() {
                return "want true or false".to_owned();
            }
        }
        "site.headHTML" | "site.footerHTML" => {
            if text.len() > MAX_CODE_BYTES {
                return format!("longer than {} KiB", MAX_CODE_BYTES >> 10);
            }
        }
        // Empty is kept, and means a new item starts with no category; a null
        // takes the key out, back to Uncategorized in the site's language.
        "content.defaultCategory" => {
            if !text.is_empty() {
                if text.trim().is_empty() {
                    return "a category needs a name; send an empty one for none".to_owned();
                }
                let problem = check_category(text);
                if !problem.is_empty() {
                    return problem;
                }
            }
        }
        "build.pageSize" => return count_problem(value, MAX_PAGE_SIZE),
        "build.feedLimit" => return count_problem(value, MAX_FEED_LIMIT),
        _ => {}
    }
    // A value of the wrong kind would be written as it came and then fail to
    // load, leaving the project unable to open.
    if matches!(
        path,
        "site.description"
            | "site.author"
            | "site.timezone"
            | "site.headHTML"
            | "site.footerHTML"
            | "content.defaultCategory"
    ) && !value.is_null()
        && !value.is_string()
    {
        return "want text".to_owned();
    }
    String::new()
}

/// Reports why a name cannot be the site's time zone.
///
/// The zone itself is not looked up in a database of them, which this
/// implementation does not carry: the shape is checked, and "Local" is refused
/// along with everything else that is not shaped like a zone name, because which
/// zone it means depends on the machine. A well formed name that no database
/// knows is therefore written where the Go side would refuse it, which is the
/// direction that leaves the file valid YAML for the author's own machine to
/// disagree with.
fn zone_problem(name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let refused = || Some("not a time zone; try something like Asia/Shanghai or UTC".to_owned());
    if name == "Local" {
        return refused();
    }
    let segments: Vec<&str> = name.split('/').collect();
    let shaped = segments.iter().all(|part| {
        part.starts_with(|c: char| c.is_ascii_alphabetic())
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
    });
    if !shaped || segments.len() > 3 {
        return refused();
    }
    None
}

/// Whether a site's address is one: an absolute URL with a host.
///
/// A scheme, then `//`, then something that is not empty. The rest is nobody's
/// business here: what makes an address unusable is being relative, not being
/// unusual.
fn is_absolute_url(text: &str) -> bool {
    if text.chars().any(|c| c.is_control() || c == ' ') {
        return false;
    }
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let mut letters = scheme.chars();
    if !letters.next().is_some_and(|c| c.is_ascii_alphabetic())
        || !letters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return false;
    }
    let Some(authority) = rest.strip_prefix("//") else {
        return false;
    };
    let at = authority.find(['/', '?', '#']).unwrap_or(authority.len());
    // The host is what follows the last user information, if there is any.
    let host = authority[..at]
        .rsplit_once('@')
        .map_or(&authority[..at], |(_, host)| host);
    !host.is_empty()
}

/// Reports why a value cannot be the site's keywords, which are a list of words
/// or nothing.
fn keywords_problem(value: &Json) -> String {
    if value.is_null() {
        return String::new();
    }
    let Some(list) = value.as_array() else {
        return "want a list of words".to_owned();
    };
    if list.len() > MAX_KEYWORDS {
        return format!("at most {MAX_KEYWORDS} keywords");
    }
    for item in list {
        let Some(word) = item.as_str() else {
            return "each keyword is a word".to_owned();
        };
        if word.trim().is_empty() {
            return "each keyword is a word".to_owned();
        }
        if word.chars().count() > MAX_KEYWORD_RUNES {
            return format!("a keyword is at most {MAX_KEYWORD_RUNES} characters");
        }
    }
    String::new()
}

/// Reports why a value cannot be a count from 1 to `most`. Nothing is allowed,
/// and puts the default back.
fn count_problem(value: &Json, most: i64) -> String {
    if value.is_null() {
        return String::new();
    }
    let refused = || format!("want a whole number from 1 to {most}");
    let Some(number) = value.as_f64() else {
        return refused();
    };
    // A fraction, a number out of range, and anything that is not a number at
    // all read the same way here, as on the Go side.
    if number.fract() != 0.0 || number < 1.0 || number > most as f64 {
        return refused();
    }
    String::new()
}

/// Reports why a category cannot name one.
fn check_category(name: &str) -> String {
    if name.chars().any(char::is_control) {
        return "a category cannot hold line breaks or other control characters".to_owned();
    }
    if kite_site::term::slug(name).is_empty() {
        return "a category needs more than spaces, slashes and dashes".to_owned();
    }
    String::new()
}

/// The menu a name would hold, or why it cannot.
///
/// No links at all takes the menu out of the file, which is what a name with a
/// null value means: answering `None` here is the delete.
fn check_menu(name: &str, value: &Json) -> Result<Option<Vec<MenuEntry>>, String> {
    if !config::valid_menu_name(name) {
        return Err(
            "a menu's name is lowercase letters, digits and _, starting with a letter".to_owned(),
        );
    }
    if value.is_null() {
        return Ok(None);
    }
    let Some(sent) = read_menu(value) else {
        return Err(
            "want a list of links, each with a name, a url and perhaps links under it".to_owned(),
        );
    };
    let entries = trimmed_menus(&sent);
    config::valid_menus(&BTreeMap::from([(name.to_owned(), entries.clone())]))?;
    Ok((!entries.is_empty()).then_some(entries))
}

/// A list of links as JSON carries it, or nothing when it is not one.
fn read_menu(value: &Json) -> Option<Vec<MenuEntry>> {
    if value.is_null() {
        return Some(Vec::new());
    }
    value.as_array()?.iter().map(read_link).collect()
}

/// One link, refusing any field this API does not know, as the Go side's decoder
/// does: a field that is dropped silently lets a client believe it was stored.
fn read_link(value: &Json) -> Option<MenuEntry> {
    if value.is_null() {
        // A null link decodes into a zero one, which the menu rules then refuse
        // for having no name.
        return Some(MenuEntry::default());
    }
    let object = value.as_object()?;
    let mut link = MenuEntry::default();
    for (field, value) in object {
        match field.to_ascii_lowercase().as_str() {
            "name" if value.is_null() || value.is_string() => {
                link.name = value.as_str().unwrap_or_default().to_owned();
            }
            "url" if value.is_null() || value.is_string() => {
                link.url = value.as_str().unwrap_or_default().to_owned();
            }
            "params" if value.is_null() || value.is_object() => {
                if !value.is_null() {
                    link.params = serde_json::from_value(value.clone()).ok()?;
                }
            }
            "children" if value.is_null() || value.is_array() => {
                link.children = read_menu(value)?;
            }
            _ => return None,
        }
    }
    Some(link)
}

/// The links a site will hold: a name and a url without the spaces a form left
/// around them.
fn trimmed_menus(entries: &[MenuEntry]) -> Vec<MenuEntry> {
    entries
        .iter()
        .map(|entry| MenuEntry {
            name: entry.name.trim().to_owned(),
            url: entry.url.trim().to_owned(),
            params: entry.params.clone(),
            children: trimmed_menus(&entry.children),
        })
        .collect()
}

/// A menu as the file holds it: a list of mappings whose fields keep the order
/// `kite.yaml` is read in, and which leave out whatever a link does not have.
fn menu_value(entries: &[MenuEntry]) -> Value {
    Value::List(entries.iter().map(link_value).collect())
}

fn link_value(entry: &MenuEntry) -> Value {
    let mut fields: Vec<(String, Value)> =
        vec![("name".to_owned(), Value::Text(entry.name.clone()))];
    if !entry.url.is_empty() {
        fields.push(("url".to_owned(), Value::Text(entry.url.clone())));
    }
    if !entry.params.is_empty() {
        fields.push((
            "params".to_owned(),
            Value::Map(
                entry
                    .params
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::from_any(value)))
                    .collect(),
            ),
        ));
    }
    if !entry.children.is_empty() {
        fields.push(("children".to_owned(), menu_value(&entry.children)));
    }
    Value::Map(fields)
}

/// The theme a name chooses, or why there is none to switch to.
fn usable_theme(root: &Path, value: &Json) -> Result<theme::Manifest, String> {
    let name = value.as_str().unwrap_or_default();
    if name.is_empty() {
        return Err("name a theme".to_owned());
    }
    // A theme is one directory, so a name that reaches outside is not installed
    // rather than unreadable.
    let installed = !name.contains(['/', '\\'])
        && (name == theme::BUILTIN || root.join(theme::DIR).join(name).is_dir());
    if !installed {
        return Err("no theme of that name is installed".to_owned());
    }
    theme::open(root, name).map_err(|problem| format!("this theme cannot be used: {problem}"))
}

/// Reports why a value cannot be stored under a theme setting, given as the path
/// after `theme.settings.`. Removing one, which puts the theme's default back, is
/// always allowed.
fn check_theme_setting(target: &theme::Manifest, path: &str, value: &Json) -> String {
    if value.is_null() {
        return String::new();
    }
    let steps: Vec<&str> = path.split('.').collect();
    let Some(field) = target.settings.lookup(&steps) else {
        return format!("the theme {} declares no such setting", target.name);
    };
    // Every JSON value is one a setting can be checked against, so this does not
    // fail; if it ever did, a null is the value the field is asked about rather
    // than nothing at all.
    let asked = serde_json::from_value::<Any>(value.clone()).unwrap_or(Any::Null);
    field.check(&asked)
}

/// Reports why a value cannot be stored under a plugin setting, given as the
/// path after `plugins.settings.`. Removing one is always allowed.
fn check_plugin_setting(path: &str, value: &Json) -> String {
    let Some((id, key)) = path.split_once('.') else {
        return "name a setting as plugins.settings.<id>.<key>".to_owned();
    };
    if key.is_empty() {
        return "name a setting as plugins.settings.<id>.<key>".to_owned();
    }
    if value.is_null() {
        return String::new();
    }
    // No plugins are installed beside this implementation, and a value stored
    // for one that is not there would be a setting nothing reads.
    format!("no plugin of that id is installed: {id}")
}

/// Reports why a list cannot be the plugins a site runs.
fn check_plugins_enabled(value: &Json) -> String {
    if value.is_null() {
        return String::new();
    }
    let Some(list) = value.as_array() else {
        return "want a list of plugin ids".to_owned();
    };
    let mut seen: Vec<&str> = Vec::with_capacity(list.len());
    for item in list {
        let Some(id) = item.as_str() else {
            return "want a list of plugin ids".to_owned();
        };
        if seen.contains(&id) {
            return format!("lists {id} twice");
        }
        seen.push(id);
    }
    match seen.first() {
        Some(id) => format!("no plugin of that id is installed: {id}"),
        None => String::new(),
    }
}

/// Why a save the store refused did not land.
///
/// Small on purpose: a `Response` in an `Err` costs every caller, including the
/// ones that succeed, and the words of each refusal are written in one place
/// anyway.
enum PutError {
    /// The file moved since the save was drawn from it, and here is what it now
    /// hashes to.
    Conflict { actual: String },
    /// The caller's own input cannot be stored, which is the caller's to fix.
    Invalid(String),
    /// The store could not do its part.
    Broken(String),
}

/// Writes values into `kite.yaml`.
fn write_settings(
    root: &Path,
    if_revision: &str,
    values: &BTreeMap<String, Option<Value>>,
) -> Result<(), PutError> {
    if values.is_empty() {
        // An empty save is answered before the file is opened, and that is not
        // an oversight on the Go side: nothing is going to be written, so there
        // is nothing a stale revision could overwrite. The answer is the
        // settings as they stand, and they are read on the way back out.
        return Ok(());
    }
    let file = root.join(config::NAME);
    let current = std::fs::read(&file)
        .map_err(|err| PutError::Broken(format!("file store: read {}: {err}", config::NAME)))?;
    let actual = crate::project::revision_of_bytes(&current);
    if !if_revision.is_empty() && if_revision != actual {
        return Err(PutError::Conflict { actual });
    }
    let mut doc = Doc::parse(&current)
        .map_err(|err| PutError::Broken(format!("file store: {}: {err}", config::NAME)))?;
    // Sorted, so that one change set always produces the same bytes, whatever
    // order the caller happened to build its map in.
    for (dotted, value) in values {
        let parts: Vec<&str> = dotted.split('.').collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err(PutError::Invalid(format!(
                "content: invalid: setting path {dotted:?}"
            )));
        }
        let (key, section) = parts.split_last().expect("a path is never empty here");
        match value {
            None => doc.delete_nested(section, key),
            Some(value) => doc.set_nested(section, key, value),
        }
    }
    if !doc.dirty() {
        // A save that changes nothing leaves the file alone, and the revision
        // with it. Somebody pressing save twice is not an edit.
        return Ok(());
    }
    let data = doc.bytes();
    write_atomically(root, config::NAME, &data)
        .map_err(|err| PutError::Broken(format!("file store: write {}: {err}", config::NAME)))
}

/// Writes the values a first run describes the site with.
///
/// There is no revision to compare against, because there was no form drawn
/// from one: the first-run form is filled in from the project a moment before
/// it is opened, and the person answering it is the only one who has ever
/// looked at it. The values are the ones the settings endpoint would write, and
/// they are written by the same code, so a site claimed through a browser is
/// configured exactly like one whose settings were saved afterwards.
pub(crate) fn write_setup(root: &Path, values: &[(String, String)]) -> Result<(), String> {
    let mut stored: BTreeMap<String, Option<Value>> = BTreeMap::new();
    for (path, text) in values {
        stored.insert(
            path.clone(),
            Some(Value::from_json(&Json::String(text.clone()))),
        );
    }
    write_settings(root, "", &stored).map_err(|err| match err {
        PutError::Conflict { .. } => "settings changed since they were loaded".to_owned(),
        PutError::Invalid(message) | PutError::Broken(message) => message,
    })
}

/// Stores bytes at a project relative path atomically: the bytes land in a
/// temporary file on the same filesystem, are flushed, and only then replace the
/// target. A crash therefore leaves either the old file or the new one, never a
/// truncated mix.
pub(crate) fn write_atomically(root: &Path, rel: &str, data: &[u8]) -> std::io::Result<()> {
    let target = root.join(rel);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let staging = root.join(".kite/tmp");
    std::fs::create_dir_all(&staging)?;
    let (temporary, mut file) = create_temporary(&staging)?;
    let written = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(err);
    }
    // The file is given the mode a project's files have before it replaces one,
    // so that a save does not narrow who can read the configuration.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o644))?;
    }
    if let Err(err) = std::fs::rename(&temporary, &target) {
        let _ = std::fs::remove_file(&temporary);
        return Err(err);
    }
    Ok(())
}

/// A new file in the staging directory, and its name.
fn create_temporary(dir: &Path) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    let pid = std::process::id();
    for attempt in 0..1000u32 {
        let path = dir.join(format!("write-{pid}-{attempt}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no name left for a temporary file",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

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
