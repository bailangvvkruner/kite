//! `kite.yaml`, read the way the Go implementation reads it.
//!
//! The parsing is Rust's — serde over `serde_yaml` — but the *result* has to be
//! the same document the Go side builds, down to the defaults an absent key
//! falls back to. That is why `Default` here is not "all zeros" but a
//! transcription of `config.Default()`, and why the order is: start from the
//! defaults, lay the file over them, lay the environment over that, then
//! normalise, then validate.
//!
//! Three validations are deliberately missing (see `KNOWN_GAPS`): they need a
//! minisign verifier, the content slugger and a time zone database, and none of
//! them changes a single byte this crate prints.

use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde::Serialize;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq, Serializer};

/// The file that marks a project root.
pub const NAME: &str = "kite.yaml";

/// Used when a project does not name a language.
pub const DEFAULT_LANGUAGE: &str = "en";

/// What this crate does not check yet, and why it is safe not to.
///
/// * `apps.key` — verifying a minisign public key needs a verifier crate.
/// * `content.defaultCategory` — `CheckCategory` is defined in terms of the
///   content slugger, which lives with the content types.
/// * `site.timezone` — `time.LoadLocation` reads a zone database; Windows and a
///   scratch container need the one Go embeds.
///
/// Each of them only ever *refuses* a configuration. A dump of an accepted
/// config is unaffected, so the parity this crate is built for holds; what it
/// does not yet hold for is "the same invalid file is refused by both".
pub const KNOWN_GAPS: &str = "apps.key, content.defaultCategory, site.timezone";

/// A YAML value of no declared shape, as `map[string]any` is on the Go side.
#[derive(Debug, Clone, PartialEq)]
pub enum Any {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Seq(Vec<Any>),
    Map(BTreeMap<String, Any>),
}

impl<'de> Deserialize<'de> for Any {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Any;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any YAML value")
            }
            fn visit_unit<E: de::Error>(self) -> Result<Any, E> {
                Ok(Any::Null)
            }
            fn visit_none<E: de::Error>(self) -> Result<Any, E> {
                Ok(Any::Null)
            }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Any, D::Error> {
                Any::deserialize(d)
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Any, E> {
                Ok(Any::Bool(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Any, E> {
                Ok(Any::Int(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Any, E> {
                Ok(i64::try_from(v).map_or(Any::Float(v as f64), Any::Int))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Any, E> {
                Ok(Any::Float(v))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Any, E> {
                Ok(Any::Str(v.to_owned()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Any, E> {
                Ok(Any::Str(v))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Any, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = seq.next_element()? {
                    out.push(v);
                }
                Ok(Any::Seq(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Any, A::Error> {
                let mut out = BTreeMap::new();
                while let Some((k, v)) = map.next_entry::<String, Any>()? {
                    out.insert(k, v);
                }
                Ok(Any::Map(out))
            }
        }
        d.deserialize_any(V)
    }
}

impl Serialize for Any {
    /// Writes the value as JSON, the way `encoding/json` writes a
    /// `map[string]any`.
    ///
    /// The one place this is not just `serde_json`'s own mind: a whole number
    /// stays a whole number. Go marshals `float64(1)` as `1`, while a JSON
    /// writer that is handed a float writes `1.0`, and a theme's `min: 1` would
    /// arrive at the studio as a different value than the one the Go side sends.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Any::Null => serializer.serialize_none(),
            Any::Bool(value) => serializer.serialize_bool(*value),
            Any::Int(value) => serializer.serialize_i64(*value),
            Any::Float(value) => crate::config::go_f64(*value, serializer),
            Any::Str(value) => serializer.serialize_str(value),
            Any::Seq(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Any::Map(values) => {
                let mut map = serializer.serialize_map(Some(values.len()))?;
                for (key, value) in values {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
        }
    }
}

/// Writes a `float64` the way `encoding/json` writes it: a whole number has no
/// fractional part, so `1` does not arrive as `1.0`.
///
/// The reason it matters: two implementations writing the same value in two
/// spellings is exactly what a client that diffs two answers cannot see past.
/// The one case this does not reproduce is Go's exponent spelling (`1e+21`) for
/// magnitudes no form field should ever hold.
pub(crate) fn go_f64<S: Serializer>(value: f64, serializer: S) -> Result<S::Ok, S::Error> {
    /// The largest magnitude where an `f64` names every integer exactly.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    match (value.fract() == 0.0 && value.abs() < EXACT).then_some(value as i64) {
        Some(whole) => serializer.serialize_i64(whole),
        None => serializer.serialize_f64(value),
    }
}

/// Writes a `float64` the way `fmt.Sprint` writes it, for the one place a
/// number travels as text: a field that asks for text and is handed a number.
///
/// Go prints a float with `%v`, which is the shortest digits in decimal form
/// while the magnitude sits between 1e-4 and 1e6, and in exponent form outside
/// that range: `1e+06` rather than `1000000`. A template handed the same
/// configuration has always seen the former, and a settings form that read the
/// latter would look like a different value.
pub fn go_float_text(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let magnitude = value.abs();
    if (1e-4..1e6).contains(&magnitude) {
        return format!("{value}");
    }
    // `{:e}` prints the shortest digits that round-trip, in the shape
    // `1.23456789e8`, which only the exponent has to be rewritten to Go's
    // two-digit form with a sign.
    let text = format!("{value:e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{mantissa}e{sign}{:02}", exponent.abs())
}

/// A list of keywords, written as a list or as one line separated by commas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Keywords(pub Vec<String>);

impl<'de> Deserialize<'de> for Keywords {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Keywords;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of keywords, or one line of them")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Keywords, E> {
                Ok(Keywords(clean_keywords(split_keywords(v))))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Keywords, A::Error> {
                let mut words = Vec::new();
                while let Some(w) = seq.next_element::<String>()? {
                    words.push(w);
                }
                Ok(Keywords(clean_keywords(words)))
            }
        }
        d.deserialize_any(V)
    }
}

/// Splits a line at commas, ASCII or full width.
pub fn split_keywords(line: &str) -> Vec<String> {
    line.split([',', '，', '、']).map(str::to_owned).collect()
}

/// Trims each word and drops the empty ones and repeats.
fn clean_keywords(words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        let word = word.trim();
        if word.is_empty() || out.iter().any(|seen| seen == word) {
            continue;
        }
        out.push(word.to_owned());
    }
    out
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Site {
    pub title: String,
    pub description: String,
    #[serde(rename = "baseURL")]
    pub base_url: String,
    pub language: String,
    pub author: String,
    pub keywords: Keywords,
    pub timezone: String,
    #[serde(rename = "noindex")]
    pub no_index: bool,
    #[serde(rename = "headHTML")]
    pub head_html: String,
    #[serde(rename = "footerHTML")]
    pub footer_html: String,
    pub params: BTreeMap<String, Any>,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            title: "A Kite site".to_owned(),
            description: String::new(),
            base_url: String::new(),
            language: DEFAULT_LANGUAGE.to_owned(),
            author: String::new(),
            keywords: Keywords::default(),
            timezone: String::new(),
            no_index: false,
            head_html: String::new(),
            footer_html: String::new(),
            params: BTreeMap::new(),
        }
    }
}

/// A kind of content the site declares of its own.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Type {
    pub kind: String,
    pub label: String,
    pub dir: String,
    pub route: String,
    pub layout: String,
    pub taxonomies: Vec<String>,
    /// The fields the studio's form is generated from, in declaration order.
    /// A schema, not a map: two fields may share a key prefix and the order is
    /// what the form is drawn in.
    pub fields: crate::schema::Schema,
    pub order: String,
    pub feed: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Content {
    pub store: String,
    pub dir: String,
    /// Unset, it is Uncategorized; empty, a new item starts with none.
    #[serde(rename = "defaultCategory")]
    pub default_category: Option<String>,
    pub types: Vec<Type>,
}

impl Default for Content {
    fn default() -> Self {
        Self {
            store: "file".to_owned(),
            dir: "content".to_owned(),
            default_category: None,
            types: Vec::new(),
        }
    }
}

impl Content {
    /// The category a new item starts in, or "" for none.
    pub fn new_category(&self, language: &str) -> String {
        match &self.default_category {
            Some(name) => name.clone(),
            None => uncategorized(language).to_owned(),
        }
    }
}

/// What a site in a language calls the category of an item nobody filed.
pub fn uncategorized(language: &str) -> &'static str {
    let tag = language.to_ascii_lowercase();
    // Traditional Chinese and Japanese happen to share a word, and zh-hant has
    // to be told apart from the zh- that follows it, so the order is the rule.
    if tag == "ja"
        || tag.starts_with("ja-")
        || tag == "zh-tw"
        || tag == "zh-hk"
        || tag == "zh-mo"
        || tag.starts_with("zh-hant")
    {
        "未分類"
    } else if tag == "zh" || tag.starts_with("zh-") {
        "未分类"
    } else {
        "Uncategorized"
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub settings: BTreeMap<String, Any>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Markdown {
    #[serde(rename = "unsafeHTML")]
    pub unsafe_html: bool,
    pub typographer: bool,
    #[serde(rename = "hardWraps")]
    pub hard_wraps: bool,
    #[serde(rename = "highlightTheme")]
    pub highlight_theme: String,
}

impl Default for Markdown {
    fn default() -> Self {
        Self {
            unsafe_html: false,
            typographer: false,
            hard_wraps: false,
            highlight_theme: "github".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Build {
    pub output: String,
    #[serde(rename = "urlStyle")]
    pub url_style: String,
    #[serde(rename = "pageSize")]
    pub page_size: i64,
    pub pagination: BTreeMap<String, i64>,
    pub minify: bool,
    pub sitemap: bool,
    pub feed: bool,
    #[serde(rename = "feedLimit")]
    pub feed_limit: i64,
    #[serde(rename = "feedAliases")]
    pub feed_aliases: Vec<String>,
    pub stamp: bool,
}

impl Default for Build {
    fn default() -> Self {
        Self {
            output: "public".to_owned(),
            url_style: "directory".to_owned(),
            page_size: 10,
            pagination: BTreeMap::new(),
            minify: false,
            sitemap: true,
            feed: true,
            feed_limit: 20,
            feed_aliases: Vec::new(),
            stamp: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Publish {
    pub publisher: String,
    pub branch: String,
    #[serde(rename = "commitMessage")]
    pub message: String,
    pub ping: Vec<String>,
}

impl Default for Publish {
    fn default() -> Self {
        Self {
            publisher: "git".to_owned(),
            branch: "main".to_owned(),
            message: String::new(),
            ping: Vec::new(),
        }
    }
}

/// Chooses the plugins a site runs and holds their settings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(from = "PluginsWritten")]
pub struct Plugins {
    pub enabled: Vec<String>,
    pub settings: BTreeMap<String, BTreeMap<String, Any>>,
}

/// A plain list is the plugins to run, and a map is the whole section.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum PluginsWritten {
    List(Vec<String>),
    Section {
        #[serde(default)]
        enabled: Vec<String>,
        #[serde(default)]
        settings: BTreeMap<String, BTreeMap<String, Any>>,
    },
}

impl From<PluginsWritten> for Plugins {
    fn from(written: PluginsWritten) -> Self {
        match written {
            PluginsWritten::List(enabled) => Self {
                enabled,
                settings: BTreeMap::new(),
            },
            PluginsWritten::Section { enabled, settings } => Self { enabled, settings },
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Apps {
    pub index: String,
    pub key: String,
}

/// One link of a menu, as a site lists it under `menus`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MenuEntry {
    pub name: String,
    pub url: String,
    pub params: BTreeMap<String, Any>,
    pub children: Vec<MenuEntry>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub site: Site,
    pub content: Content,
    pub theme: Theme,
    pub markdown: Markdown,
    pub build: Build,
    pub publish: Publish,
    pub plugins: Plugins,
    pub apps: Apps,
    pub menus: BTreeMap<String, Vec<MenuEntry>>,
}

/// What went wrong with a configuration file, as the Go side words it.
#[derive(Debug)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

fn fail<T>(message: impl Into<String>) -> Result<T, ConfigError> {
    Err(ConfigError(message.into()))
}

/// Reads `kite.yaml` from a project root and applies defaults, environment
/// overrides, normalisation and validation, in that order.
///
/// A file written by an editor on Windows often starts with a byte order mark,
/// and `serde_yaml` reads one as the end of a document rather than as the start
/// of a file: a document with two top level keys then arrives as two documents
/// and is refused. Go's own reader has no such trouble, so a project that builds
/// there would not build here. The mark is dropped before the parse -- it is a
/// signature on the file, not part of the document.
pub fn load(root: &Path) -> Result<Config, ConfigError> {
    let path = root.join(NAME);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return fail(format!("config: {NAME} not found in {}", root.display()));
        }
        Err(err) => return fail(format!("config: {err}")),
    };
    let text = crate::yaml::strip_bom(&text);
    let mut config: Config = match serde_yaml::from_str(text) {
        Ok(config) => config,
        Err(err) => return fail(format!("config: parse {NAME}: {err}")),
    };
    apply_env(&mut config);
    config.normalize();
    config.validate()?;
    Ok(config)
}

/// Lets `KITE_` variables override the file, which is how a CI job points a
/// build at a different base URL without editing the repository.
fn apply_env(c: &mut Config) {
    fn get(key: &str) -> Option<String> {
        env::var(key).ok().filter(|v| !v.is_empty())
    }
    if let Some(v) = get("KITE_SITE_TITLE") {
        c.site.title = v;
    }
    if let Some(v) = get("KITE_SITE_BASEURL") {
        c.site.base_url = v;
    }
    if let Some(v) = get("KITE_SITE_LANGUAGE") {
        c.site.language = v;
    }
    if let Some(v) = get("KITE_THEME") {
        c.theme.name = v;
    }
    if let Some(v) = get("KITE_BUILD_OUTPUT") {
        c.build.output = v;
    }
    if let Some(v) = get("KITE_BUILD_URLSTYLE") {
        c.build.url_style = v;
    }
    if let Some(v) = get("KITE_BUILD_PAGESIZE")
        && let Ok(n) = v.trim().parse::<i64>()
    {
        c.build.page_size = n;
    }
    if let Some(v) = get("KITE_APPS_URL") {
        c.apps.index = v;
    }
    if let Some(v) = get("KITE_APPS_KEY") {
        c.apps.key = v;
    }
}

impl Config {
    pub(crate) fn normalize(&mut self) {
        while self.site.base_url.ends_with('/') {
            self.site.base_url.pop();
        }
        if self.build.page_size <= 0 {
            self.build.page_size = 10;
        }
        if self.build.feed_limit <= 0 {
            self.build.feed_limit = 20;
        }
        for alias in &mut self.build.feed_aliases {
            *alias = alias.trim().trim_start_matches('/').to_owned();
        }
        for endpoint in &mut self.publish.ping {
            *endpoint = endpoint.trim().to_owned();
        }
        if self.build.output.is_empty() {
            self.build.output = "public".to_owned();
        }
        if self.build.url_style.is_empty() {
            self.build.url_style = "directory".to_owned();
        }
        if self.theme.name.is_empty() {
            self.theme.name = "default".to_owned();
        }
        if self.site.language.is_empty() {
            self.site.language = DEFAULT_LANGUAGE.to_owned();
        }
        if let Some(name) = &self.content.default_category {
            self.content.default_category = Some(name.trim().to_owned());
        }
    }

    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        match self.build.url_style.as_str() {
            "directory" | "extension" => {}
            other => {
                return fail(format!(
                    "config: unknown build.urlStyle {other:?} (want directory or extension)"
                ));
            }
        }
        let index = &self.apps.index;
        if !index.is_empty() && !index.starts_with("https://") && !index.starts_with("http://") {
            return fail(format!(
                "config: apps.index {index:?} is not an http or https address"
            ));
        }
        match self.content.store.as_str() {
            "" | "file" => {}
            other => {
                return fail(format!(
                    "config: content.store {other:?} is not implemented yet (only file)"
                ));
            }
        }
        if !well_formed_language(&self.site.language) {
            return fail(format!(
                "config: site.language {:?} is not a language tag (want something like en or zh-CN)",
                self.site.language
            ));
        }
        if !is_local(&self.build.output) {
            return fail(format!(
                "config: build.output {:?} leaves the project (want a path inside it, or an absolute one)",
                self.build.output
            ));
        }
        self.check_feed_aliases()?;
        self.check_pings()?;
        self.check_pagination()?;
        self.check_menus()?;
        let mut seen = Vec::with_capacity(self.plugins.enabled.len());
        for id in &self.plugins.enabled {
            if !valid_plugin_id(id) {
                return fail(format!(
                    "config: plugins.enabled: {id:?} is not a plugin id (want lowercase words joined by -)"
                ));
            }
            if seen.contains(&id.as_str()) {
                return fail(format!("config: plugins.enabled lists {id:?} twice"));
            }
            seen.push(id.as_str());
        }
        Ok(())
    }

    fn check_feed_aliases(&self) -> Result<(), ConfigError> {
        let mut seen: Vec<&str> = Vec::with_capacity(self.build.feed_aliases.len());
        for alias in &self.build.feed_aliases {
            // The extension is what follows the final dot of the final element,
            // as `path.Ext` reads it.
            let last = alias.rsplit('/').next().unwrap_or(alias);
            let ext = match last.rfind('.') {
                Some(at) => last[at..].to_ascii_lowercase(),
                None => String::new(),
            };
            if alias.is_empty() || alias.ends_with('/') || alias.contains("..") {
                return fail(format!(
                    "config: build.feedAliases: {alias:?} is not a file within the site"
                ));
            }
            if ext.is_empty() || ext == ".html" || ext == ".htm" {
                return fail(format!(
                    "config: build.feedAliases: {alias:?} is not a feed's file name (want something like index.xml)"
                ));
            }
            if alias == "rss.xml" || alias == "sitemap.xml" || alias == "kite-build.json" {
                return fail(format!(
                    "config: build.feedAliases: Kite writes {alias} itself"
                ));
            }
            if seen.contains(&alias.as_str()) {
                return fail(format!("config: build.feedAliases lists {alias:?} twice"));
            }
            seen.push(alias);
        }
        Ok(())
    }

    fn check_pings(&self) -> Result<(), ConfigError> {
        let mut seen: Vec<&str> = Vec::with_capacity(self.publish.ping.len());
        for endpoint in &self.publish.ping {
            let rest = endpoint
                .strip_prefix("http://")
                .or_else(|| endpoint.strip_prefix("https://"));
            let host = rest.map(|rest| {
                let at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                &rest[..at]
            });
            if host.unwrap_or("").is_empty() {
                return fail(format!(
                    "config: publish.ping: {endpoint:?} is not an http or https address"
                ));
            }
            if seen.contains(&endpoint.as_str()) {
                return fail(format!("config: publish.ping lists {endpoint:?} twice"));
            }
            seen.push(endpoint);
        }
        Ok(())
    }

    fn check_pagination(&self) -> Result<(), ConfigError> {
        for (kind, size) in &self.build.pagination {
            if !matches!(kind.as_str(), "home" | "list" | "term") {
                return fail(format!(
                    "config: build.pagination: {kind:?} is not a kind of listing (want home, list or term)"
                ));
            }
            if *size < 0 {
                return fail(format!(
                    "config: build.pagination: {kind}: {size} is not a page size (want 0 for all on one page, or more)"
                ));
            }
        }
        Ok(())
    }

    fn check_menus(&self) -> Result<(), ConfigError> {
        valid_menus(&self.menus).map_err(|problem| ConfigError(format!("config: menus: {problem}")))
    }
}

/// Bounds on a site's menus, well past any real one.
pub const MAX_MENU_ENTRIES: usize = 200;
pub const MAX_MENU_DEPTH: usize = 3;

fn check_menu(
    where_: &str,
    entries: &[MenuEntry],
    depth: usize,
    count: &mut usize,
) -> Result<(), String> {
    if depth > MAX_MENU_DEPTH {
        return Err(format!(
            "{where_}: a menu goes at most {MAX_MENU_DEPTH} levels deep"
        ));
    }
    for (i, entry) in entries.iter().enumerate() {
        *count += 1;
        if *count > MAX_MENU_ENTRIES {
            return Err(format!(
                "{where_}: a menu holds at most {MAX_MENU_ENTRIES} links"
            ));
        }
        if entry.name.trim().is_empty() {
            return Err(format!("{where_} > link {}: give the link a name", i + 1));
        }
        let at = format!("{where_} > {}", entry.name);
        if entry.url.trim().is_empty() && entry.children.is_empty() {
            return Err(format!("{at}: give the link a url, or links under it"));
        }
        check_menu(&at, &entry.children, depth + 1, count)?;
    }
    Ok(())
}

/// Checks a site's menus, in the words the studio shows for the same rule.
///
/// The message carries no prefix: the loader adds one, and a save refuses a menu
/// with the sentence alone, which is what the Go side's `ValidMenus` says. Two
/// readers, one rule, and a menu that a build would refuse cannot be stored.
pub fn valid_menus(
    menus: &std::collections::BTreeMap<String, Vec<MenuEntry>>,
) -> Result<(), String> {
    for (name, entries) in menus {
        if !valid_menu_name(name) {
            return Err(format!(
                "{name:?} is not a menu name (want lowercase letters, digits and _, starting with a letter)"
            ));
        }
        let mut count = 0usize;
        check_menu(name, entries, 1, &mut count)?;
    }
    Ok(())
}

/// The shape of a BCP 47 tag: a language, then optional subtags.
///
/// The shape is checked rather than the tag looked up, for the reason the Go
/// side gives: what this catches is a typo, not a missing registry entry.
pub fn well_formed_language(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&first.len()) || !first.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|part| {
        (2..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// The shape of a plugin's id: lowercase words joined by `-`.
fn valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// The shape of a menu's name: a template reaches it as a field.
pub fn valid_menu_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b) if b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether a build may write here: an absolute output is used as it stands, a
/// relative one has to stay inside the project.
///
/// Go's `filepath.IsLocal` also refuses reserved Windows names, which this does
/// not; the difference only shows on a configuration nobody can build with.
fn is_local(path: &str) -> bool {
    if Path::new(path).is_absolute() {
        return true;
    }
    if path.is_empty() {
        return false;
    }
    !path.split(['/', '\\']).any(|segment| segment == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Config {
        let mut config: Config = serde_yaml::from_str(text).expect("parses");
        config.normalize();
        config.validate().expect("valid");
        config
    }

    #[test]
    fn an_empty_file_is_the_default_site() {
        let config = parse("site:\n  title: A Kite site\n");
        assert_eq!(config.build.page_size, 10);
        assert_eq!(config.build.feed_limit, 20);
        assert_eq!(config.build.output, "public");
        assert_eq!(config.theme.name, "default");
        assert_eq!(config.site.language, "en");
        assert!(config.build.sitemap && config.build.feed && config.build.stamp);
        assert!(config.content.default_category.is_none());
    }

    // The Go side reads a line of words and a list as the same list, because a
    // hand written kite.yaml usually writes the line.
    #[test]
    fn keywords_are_a_list_or_a_line() {
        let line = parse("site:\n  keywords: a, b，c、a\n");
        assert_eq!(line.site.keywords.0, ["a", "b", "c"]);
        let list = parse("site:\n  keywords:\n    - a\n    - b\n");
        assert_eq!(list.site.keywords.0, ["a", "b"]);
    }

    #[test]
    fn plugins_are_a_list_or_a_section() {
        let list = parse("plugins:\n  - seo\n  - rss\n");
        assert_eq!(list.plugins.enabled, ["seo", "rss"]);
        let section =
            parse("plugins:\n  enabled:\n    - seo\n  settings:\n    seo:\n      key: v\n");
        assert_eq!(section.plugins.enabled, ["seo"]);
        assert_eq!(
            section.plugins.settings["seo"]["key"],
            Any::Str("v".to_owned())
        );
    }

    // Unset means Uncategorized in the site's language; empty means none, and
    // the difference is a pointer on the Go side.
    #[test]
    fn a_default_category_is_unset_empty_or_named() {
        assert_eq!(parse("").content.new_category("zh-CN"), "未分类");
        assert_eq!(parse("").content.new_category("en"), "Uncategorized");
        assert_eq!(parse("").content.new_category("ja"), "未分類");
        assert_eq!(
            parse("content:\n  defaultCategory: \"\"\n")
                .content
                .new_category("en"),
            ""
        );
        assert_eq!(
            parse("content:\n  defaultCategory: Notes\n")
                .content
                .new_category("en"),
            "Notes"
        );
    }

    #[test]
    fn a_base_url_loses_its_trailing_slash() {
        assert_eq!(
            parse("site:\n  baseURL: https://x.test/a/\n").site.base_url,
            "https://x.test/a"
        );
    }

    #[test]
    fn language_tags_are_checked_by_shape() {
        assert!(well_formed_language("en"));
        assert!(well_formed_language("zh-CN"));
        assert!(well_formed_language("zh-Hant-TW"));
        assert!(!well_formed_language(""));
        assert!(!well_formed_language("e"));
        assert!(!well_formed_language("en_US"));
        assert!(!well_formed_language("en-"));
    }

    #[test]
    fn a_plugin_id_is_lowercase_words_joined_by_dashes() {
        assert!(valid_plugin_id("seo"));
        assert!(valid_plugin_id("open-graph"));
        assert!(!valid_plugin_id(""));
        assert!(!valid_plugin_id("Seo"));
        assert!(!valid_plugin_id("open--graph"));
        assert!(!valid_plugin_id("-seo"));
        assert!(!valid_plugin_id("open_graph"));
    }

    #[test]
    fn output_must_stay_inside_the_project() {
        assert!(is_local("public"));
        assert!(is_local("build/site"));
        assert!(is_local("C:\\out"));
        assert!(!is_local(""));
        assert!(!is_local("../out"));
        assert!(!is_local("build/../../out"));
    }
}
