//! The JSON the API answers in.
//!
//! Every type here is spelled the way `internal/api/wire.go` spells it: the
//! same field names, in the same order, with the same ones left out when they
//! are empty. Field order is not decoration 闂?`encoding/json` writes a struct's
//! fields in declaration order, so a client that diffs two answers (and the
//! parity tests certainly do) sees a reordering as a change.
//!
//! Two Go habits are reproduced on purpose:
//!
//! * A string is escaped so that `<`, `>` and `&` never appear literally, which
//!   `encoding/json` does by default to make a JSON document safe inside HTML.
//! * A time is written as RFC 3339 in UTC, and a time the item does not record
//!   is left out rather than sent as the year 1.

use std::collections::BTreeMap;
use std::str::FromStr as _;

use kite_site::config::Any;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::Row;
use crate::url::Resolver;

/// One row of a listing.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub id: String,
    pub kind: String,
    pub slug: String,
    pub title: String,
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub locale: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub excerpt: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub taxonomies: BTreeMap<String, Vec<String>>,
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub locator: String,
    pub revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub pinned: bool,
}

/// One item in full: a summary, then what only a single item carries.
#[derive(Debug, Serialize)]
pub struct Item {
    #[serde(flatten)]
    pub summary: Summary,
    pub body: String,
    pub body_format: String,
    #[serde(skip_serializing_if = "is_empty_meta")]
    pub meta: crate::meta::Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<String>,
}

/// One page of results, and the cursor that continues them.
///
/// There is no offset and no page number: a cursor is the only position this
/// API hands out, because over a set that is being edited an offset both
/// repeats and skips rows, and paging cannot be redesigned once clients depend
/// on it.
#[derive(Debug, Serialize)]
pub struct List<T> {
    pub items: Vec<T>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub next_cursor: String,
    pub has_more: bool,
    /// Present only when the request asked for it: counting is a second query
    /// over the whole filtered set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

impl<T> List<T> {
    /// A list that does not page: every item there is, in one answer.
    ///
    /// The taxonomies and content types are declared by the site rather than
    /// grown by its author, so there is no set to page through -- but the shape
    /// is the same one, because a client should not need two readers for two
    /// lists.
    pub fn whole(items: Vec<T>) -> Self {
        Self {
            items,
            next_cursor: String::new(),
            has_more: false,
            total: None,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Whether an item has no metadata, which is what `omitempty` asks before it
/// drops the field: a Go `map[string]any` with no entries is left out.
fn is_empty_meta(value: &crate::meta::Value) -> bool {
    match value {
        crate::meta::Value::Map(pairs) => pairs.is_empty(),
        _ => false,
    }
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

/// The name Go's decoder gives a value in its refusal to read it as another.
pub(crate) fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// A field schema as it travels: `kite_site::schema::Field` with the wire's
/// own omission rules, which are the Go side's `omitempty` tags.
pub type Schema = Vec<kite_site::schema::Field>;

/// One kind of content as the studio reads it: what it is called, where its
/// items live, and the form it draws for them.
///
/// The studio knows nothing about posts and pages of its own: it asks this once
/// and draws whatever it is told, which is what makes a kind a site declares
/// appear in the studio with no code on the client side.
#[derive(Debug, Serialize)]
pub struct ContentType {
    pub kind: String,
    pub label: String,
    pub dir: String,
    pub route: String,
    /// How the items are stored, `bundle` or `single`. Not the template they
    /// are drawn with; those are `layouts`.
    pub layout: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub taxonomies: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sortable: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Schema,
    /// The terms a new item of this kind starts with, by taxonomy: the site's
    /// default category, mostly, so a post is filed before it is written.
    #[serde(rename = "new_terms", skip_serializing_if = "Option::is_none")]
    pub new_terms: Option<BTreeMap<String, Vec<String>>>,
    /// The templates the site's theme offers this kind.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<LayoutOption>,
}

/// One template an item may choose by name.
#[derive(Debug, Serialize)]
pub struct LayoutOption {
    pub name: String,
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The kinds it is offered to; empty means every one, which is why it is
    /// almost always absent.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
}

/// The site itself: what an author opened, and what a client needs to draw a
/// shell around it before any item exists.
///
/// It is the first request the studio makes, which makes it the answer that
/// decides whether a screen can be drawn at all 闂?the counts it carries are
/// what the sidebar reads, and `writable` is what tells the editor whether it
/// may offer a save button.
#[derive(Debug, Serialize)]
pub struct SiteInfo {
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub base_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,

    /// The cell of the store x runtime matrix this server is running in, so a
    /// client can tell what it is talking to without guessing from behavior.
    pub store: String,
    pub runtime: String,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub theme: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// The Kite release this site builds with.
    pub kite: crate::release::KiteRelease,

    /// Whether this server stores what the studio sends. One started without
    /// `--write` shows the site and refuses every change.
    pub writable: bool,

    /// Content the index refused to load, such as a file with no id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,

    /// The number of items per kind.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, i64>,
}

/// What a server says about its first run.
///
/// Everything but `required` is absent once there is nothing left to do, and the
/// rest is what the form starts from: the project's own description, the name to
/// suggest, and the shortest password that would be kept. A client needs the
/// last one to refuse a short password before asking a server that anyone can
/// reach at this point to do it.
#[derive(Debug, Serialize)]
pub struct SetupState {
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<SiteSettings>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub min_password_length: i32,
    /// A folder with no site in it yet, where the form describes the site and
    /// asks for no account. Not a state this server can be in, and kept in the
    /// shape so that a client reading it needs no special case.
    #[serde(skip_serializing_if = "is_false")]
    pub new_site: bool,
}

/// What a client is told about signing in.
///
/// The account name is absent until the caller has one, because a name is half
/// of a credential and an anonymous request has no business learning it.
/// `required` is reported regardless, since a client cannot decide whether to
/// draw a sign-in form without it.
#[derive(Debug, Default, Serialize)]
pub struct SessionInfo {
    pub required: bool,
    pub authenticated: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// When the session runs out. Absent for a request that has none, and for
    /// one whose session has no end in sight 闂?which this server never issues.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

/// Who is using the studio, and how they sign in.
///
/// In the Go side's field order, because the two answers are compared as bytes:
/// a field moved here is a field moved in every client's reading.
#[derive(Debug, Serialize)]
pub struct AccountInfo {
    /// Whether the studio asks for a password.
    pub protected: bool,
    /// The name that signs in. Absent while nothing guards the studio.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// `file` for an account stored in the project, `environment` for one a
    /// deployment sets, which is changed where it is set.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Whether the name and password can be set from here.
    pub editable: bool,
    /// Whether the password can be taken away from here, which only a server
    /// nobody else can reach allows.
    pub removable: bool,
    /// Whether the name and picture can be changed.
    pub profile_editable: bool,
    pub min_password_length: i32,
    pub profile: Profile,
    /// Where the picture is, named by its content so that a browser never shows
    /// an old one. Absent when there is none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub avatar: String,
    /// The caller's own session, absent on a studio that needs none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<AccountSession>,
}

/// How the person using the studio is shown in it.
///
/// Never published: the site's author is `site.author` in `kite.yaml`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub email: String,
}

/// The caller's session, as the menu that ends it reads it.
#[derive(Debug, Serialize)]
pub struct AccountSession {
    pub expires_at: String,
    pub remembered: bool,
}

/// One term, how many items carry it, and where its page lives.
///
/// `variants` are the other ways the items wrote this term -- `go` beside `Go`
/// -- most used first. A term written one way only has none, and an empty list
/// is left out rather than sent as an empty one: the client draws what it is
/// given.
#[derive(Debug, Serialize)]
pub struct TermCount {
    pub term: String,
    pub count: i64,
    pub url: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
}

/// One taxonomy and how many terms it holds.
///
/// The count is of distinct terms, not of the items carrying them: a term list
/// draws each term once however many items write it.
#[derive(Debug, Serialize)]
pub struct Taxonomy {
    pub name: String,
    pub terms: i64,
    pub url: String,
}

/// One file an item keeps beside it.
///
/// Three addresses, deliberately: `path` is where the bytes live in the
/// repository, `url` is where the file appears on the site, and `link` is what
/// belongs in the markdown. A bundle publishes its files beside the page, so
/// the markdown links one by its name alone -- which is what keeps the source
/// readable in an editor and on GitHub.
#[derive(Debug, Serialize)]
pub struct Media {
    pub name: String,
    pub path: String,
    pub url: String,
    pub link: String,
    pub size: u64,
    /// What a browser takes the file for, left out when the extension is one
    /// nobody knows.
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub media_type: String,
    /// Whether the photo named where it was taken, and that was taken out
    /// before it was stored.
    #[serde(skip_serializing_if = "is_false")]
    pub location_removed: bool,
}

/// The files an item keeps beside it.
#[derive(Debug, Serialize)]
pub struct MediaList {
    /// Whether the item keeps files of its own at all. One kept as a single
    /// file has none: what is dropped on it goes among the site's own.
    pub bundle: bool,
    pub items: Vec<Media>,
}

/// Everything a project lets a configuration form see and set.
///
/// The shape is the file's own vocabulary rather than the theme's: a form asks
/// for `site.base_url` because `kite.yaml` says `baseURL`, and `writable` is the
/// list of paths a save may name, so a client can offer what it may do instead
/// of discovering it by being refused.
#[derive(Debug, Serialize)]
pub struct Settings {
    pub site: SiteSettings,
    pub content: ContentSettings,
    pub build: BuildSettings,
    pub theme: ThemeSettings,
    /// The site's menus by name. Which of them the theme draws, and how deep,
    /// is `theme.menus`.
    pub menus: BTreeMap<String, Vec<MenuEntry>>,
    pub writable: Vec<String>,
}

/// One link of a site's menu, as `kite.yaml` holds it.
#[derive(Debug, Serialize)]
pub struct MenuEntry {
    pub name: String,
    /// A path within the site, such as `/about/`, or a full address. Empty for
    /// an entry that only heads its children.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Any>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<MenuEntry>,
}

/// The site's own description.
///
/// Read as well as written, because the first-run form sends back what it was
/// given plus the two answers the project cannot supply. An unknown field is
/// refused here for the same reason it is refused in the body it travels in:
/// dropping it silently would let a client believe it had described itself.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SiteSettings {
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub base_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// An IANA zone dates are shown in, empty to show each date in the zone it
    /// was written with.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub timezone: String,
    /// Asks search engines to leave the site out of their results.
    #[serde(skip_serializing_if = "is_false")]
    pub noindex: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub head_html: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub footer_html: String,
}

/// How new items start.
#[derive(Debug, Serialize)]
pub struct ContentSettings {
    /// The category a new item of a kind with categories starts in, empty for
    /// none.
    pub default_category: String,
}

/// How the site's listings and feed are cut.
#[derive(Debug, Serialize)]
pub struct BuildSettings {
    pub page_size: i64,
    pub feed_limit: i64,
    /// The kinds of listing that do not page by `page_size`, and how many items
    /// a page of each shows: what the theme declares, and over it
    /// `build.pagination`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pagination: BTreeMap<String, i64>,
}

/// A theme's declared settings and their current values.
#[derive(Debug, Serialize)]
pub struct ThemeSettings {
    pub name: String,
    #[serde(skip_serializing_if = "Schema::is_empty")]
    pub schema: Schema,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Any>,
    /// The menus the theme draws, which the site fills in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub menus: Vec<ThemeMenu>,
}

/// A menu a theme draws.
#[derive(Debug, Serialize)]
pub struct ThemeMenu {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// How many levels of links it draws; 1 is a row of links.
    pub depth: i64,
}

/// Who made a theme.
#[derive(Debug, Serialize)]
pub struct ThemeAuthor {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
}

/// An installed theme, as the studio's theme page lists it.
///
/// A theme that cannot be drawn still has a name and a problem: saying a site
/// has no such theme would be a worse answer than saying why it is broken.
#[derive(Debug, Serialize)]
pub struct ThemeInfo {
    /// The name `theme.name` in `kite.yaml` chooses the theme by.
    pub name: String,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<ThemeAuthor>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub homepage: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The range of Kite versions the theme is made for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub requires: String,
    /// The theme built into Kite, which cannot be removed.
    pub builtin: bool,
    /// The theme in use.
    pub active: bool,
    /// Where a picture of the theme is served, if it has one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub screenshot: String,
    /// Why the theme cannot be used. One with a problem cannot be switched to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// A theme with what it can be configured with, and what it would be
/// configured to.
#[derive(Debug, Serialize)]
pub struct ThemeDetail {
    #[serde(flatten)]
    pub info: ThemeInfo,
    #[serde(skip_serializing_if = "Schema::is_empty")]
    pub schema: Schema,
    /// What the theme reads from `theme.settings` in `kite.yaml`: the stored
    /// values it can use, and its own defaults for the rest.
    pub values: BTreeMap<String, Any>,
    /// The settings `kite.yaml` holds a value for. The others are the theme's
    /// defaults, and follow the theme when it changes them.
    pub stored: Vec<String>,
    /// The templates the theme offers items to choose.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<LayoutOption>,
}

/// Who made a plugin.
#[derive(Debug, Serialize)]
pub struct PluginAuthor {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
}

/// An installed plugin, in the language the request asks for when the plugin
/// has a pack for it.
#[derive(Debug, Serialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<PluginAuthor>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub homepage: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub requires: String,
    /// The site runs it.
    pub enabled: bool,
    /// It adds code to pages.
    pub injects: bool,
    /// The build hooks its module runs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hooks: Vec<String>,
    /// The other sites its code has visitors' browsers load from, which is
    /// worth knowing before turning it on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// Why it cannot be used.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// A plugin with its settings: the form, what each field holds now, and which
/// of them the site stores rather than defaults.
#[derive(Debug, Serialize)]
pub struct PluginDetail {
    #[serde(flatten)]
    pub info: PluginInfo,
    #[serde(skip_serializing_if = "Schema::is_empty")]
    pub schema: Schema,
    pub values: BTreeMap<String, Any>,
    pub stored: Vec<String>,
}

/// One term with every item that carries it: what renaming or removing the term
/// would change.
#[derive(Debug, Clone, Serialize)]
pub struct TermDetail {
    /// The term's name as the term list gives it: the way most of the items
    /// outside the trash write it.
    pub term: String,
    /// How many items outside the trash carry the term, as the term list counts
    /// it.
    pub count: i64,
    pub url: String,
    /// The other ways its items write the term, as the term list gives them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    /// Every item carrying the term, trashed ones included and marked: a change
    /// to the term reaches them too, so that restoring one does not bring back a
    /// term that was renamed or removed.
    pub items: Vec<TermItem>,
}

/// One item that carries a term.
#[derive(Debug, Clone, Serialize)]
pub struct TermItem {
    #[serde(flatten)]
    pub summary: Summary,
    #[serde(skip_serializing_if = "is_false")]
    pub trashed: bool,
}

/// Projects an indexed row onto the wire, as `summaryOf` does.
pub fn summary_of(
    row: &Row,
    terms: &BTreeMap<String, Vec<String>>,
    resolver: &Resolver,
) -> Summary {
    Summary {
        id: row.id.clone(),
        kind: row.kind.clone(),
        slug: row.slug.clone(),
        title: row.title.clone(),
        status: row.status.clone(),
        locale: row.locale.clone(),
        excerpt: row.excerpt.clone(),
        taxonomies: terms.clone(),
        url: resolver.for_item(&row.kind, &row.slug, &row.locale),
        locator: row.locator.clone(),
        revision: row.revision.clone(),
        created_at: timestamp(Some(row.created_at)),
        updated_at: timestamp(Some(row.updated_at)),
        published_at: timestamp(row.published_at),
        // A single item leaves this out: it is for a list that wants a date
        // when the item records none of its own. A listing fills it from the
        // source file's own modification time.
        modified_at: timestamp_nanos(row.modified_ns),
        pinned: pinned(&row.meta_json),
    }
}

/// Projects an indexed row onto the wire, as `itemOf` does.
///
/// The excerpt is left out, and that is not an omission: a single item is
/// projected from the item itself, whose summary does not carry one 闂?only a
/// listing has an excerpt to show. Sending it anyway would be a field a client
/// reads for an item and not for the same item in a list.
pub fn item_of(row: &Row, terms: &BTreeMap<String, Vec<String>>, resolver: &Resolver) -> Item {
    let mut summary = summary_of(row, terms, resolver);
    summary.excerpt = String::new();
    Item {
        summary,
        body: row.body.clone(),
        body_format: row.body_format.clone(),
        meta: crate::meta::of(&row.meta_json),
        aliases: aliases(&row.aliases_json),
        deleted_at: timestamp(row.deleted_at),
    }
}

/// Projects an item the server has just written onto the wire, as `itemOf`
/// does for a row.
///
/// The Go side re-reads the item it stored from the index it has just
/// reconciled. There is no indexer here -- the rows in the read model are the Go
/// side's -- so the same answer is built from the file that was written. What
/// the two paths must agree about is the item itself, and both derive it from
/// the decoded file: the same defaults for a missing title or slug, the same
/// timestamps, and metadata as the YAML holds it.
///
/// A single item has no excerpt: its summary never carries one, and only a
/// listing has an excerpt to show.
pub fn item_from(item: &kite_site::item::Item, resolver: &Resolver) -> Item {
    let summary = summary_of_item(item, None, resolver);
    Item {
        summary,
        body: item.body.clone(),
        body_format: "markdown".to_owned(),
        meta: crate::meta::Value::Map(
            item.meta
                .iter()
                .map(|(key, value)| (key.clone(), crate::meta::Value::from_json(&json_of(value))))
                .collect(),
        ),
        aliases: item.aliases.clone(),
        deleted_at: timestamp(item.deleted_at),
    }
}

/// Projects an item read from its own file onto the wire, as `summaryOf` does
/// for a row the index holds.
///
/// The two fields a row carries and a file does not are worked out here: the
/// excerpt, which is what the indexer computes from the description or the
/// opening of the body, and the moment the file changed, which is its mtime.
/// Everything else is the item's own, so this is the same item a read of it
/// answers -- which is what lets a change answer with the set it has just
/// rewritten rather than with an index it may not own.
pub fn summary_of_file(
    item: &kite_site::item::Item,
    modified_ns: i64,
    resolver: &Resolver,
) -> Summary {
    summary_of_item(item, Some(modified_ns), resolver)
}

/// The one projection of a decoded item, with the two fields a file does not
/// hold decided by the caller: a single item has no excerpt (only a listing
/// shows one) and no modification time (the store's knowledge rather than the
/// item's).
fn summary_of_item(
    item: &kite_site::item::Item,
    modified_ns: Option<i64>,
    resolver: &Resolver,
) -> Summary {
    Summary {
        id: item.id.clone(),
        kind: item.kind.clone(),
        slug: item.slug.clone(),
        title: item.title.clone(),
        status: item.status.clone(),
        locale: item.locale.clone(),
        excerpt: match modified_ns {
            Some(_) => kite_index::write::excerpt_of(item),
            None => String::new(),
        },
        taxonomies: item.taxonomies.iter().cloned().collect(),
        url: resolver.for_item(&item.kind, &item.slug, &item.locale),
        locator: item.locator.clone(),
        revision: item.revision.clone(),
        created_at: timestamp(Some(item.created_at)),
        updated_at: timestamp(Some(item.updated_at)),
        published_at: timestamp(item.published_at),
        modified_at: modified_ns.and_then(timestamp_nanos),
        pinned: item
            .meta
            .iter()
            .any(|(key, value)| key == "pinned" && value.as_bool() == Some(true)),
    }
}

/// A value as the JSON a client reads, with Go's own spelling of a number.
///
/// The Go side turns the file into `any` and marshals that: a mapping becomes an
/// object with its keys sorted, an integer stays an integer, and a float is
/// written the shortest way back, so `3.0` in a file is `3` on the wire. A row
/// in the read model holds the same shape already; a file written a moment ago
/// has no row yet, which is why it is built here.
fn json_of(value: &serde_yaml::Value) -> Value {
    match value {
        serde_yaml::Value::Null => Value::Null,
        serde_yaml::Value::Bool(flag) => Value::Bool(*flag),
        serde_yaml::Value::Number(number) => json_number(number),
        serde_yaml::Value::String(text) => Value::String(text.clone()),
        serde_yaml::Value::Sequence(items) => Value::Array(items.iter().map(json_of).collect()),
        serde_yaml::Value::Mapping(entries) => {
            let mut out = serde_json::Map::new();
            for (key, value) in entries {
                let key = match key {
                    serde_yaml::Value::String(text) => text.clone(),
                    other => format!("{other:?}"),
                };
                out.insert(key, json_of(value));
            }
            Value::Object(out)
        }
        // A tag is a note about a value, not a shape of its own.
        serde_yaml::Value::Tagged(tagged) => json_of(&tagged.value),
    }
}

/// A number as Go writes one: whole when it is whole, and otherwise the shortest
/// text that reads back as the same value.
fn json_number(number: &serde_yaml::Number) -> Value {
    if let Some(whole) = number.as_i64() {
        return Value::from(whole);
    }
    if let Some(whole) = number.as_u64() {
        return Value::from(whole);
    }
    let float = number.as_f64().unwrap_or_default();
    let text = kite_site::config::go_float_text(float);
    match serde_json::Number::from_str(&text) {
        Ok(number) => Value::Number(number),
        Err(_) => Value::from(float),
    }
}

/// Whether the author pinned the item, which is what `meta.pinned` means.
fn pinned(meta_json: &str) -> bool {
    crate::meta::of(meta_json).pins()
}

/// An item's aliases, as a list of paths this item also answers at.
fn aliases(aliases_json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(aliases_json).unwrap_or_default()
}

/// A unix second as the wire spells it.
///
/// Zero means "the item does not record this", not "1970": the index stores
/// the absence of a time as 0, and the Go reader turns that back into a time it
/// then leaves out of the answer. An epoch date in a studio is a date an author
/// would try to edit.
fn timestamp(unix: Option<i64>) -> Option<String> {
    let unix = unix.filter(|unix| *unix != 0)?;
    Some(rfc3339(unix))
}

/// A stored second as the Go command's own `time.Time` encodes it.
///
/// This is not the API's answer, and the difference is the point: `time.Time`
/// marshals itself whether or not it has a value, so the zero time goes out as
/// `0001-01-01T00:00:00Z` where the wire leaves the field out. A command that
/// printed a server's shape here would be printing a shape no client of this
/// command ever asked for.
pub(crate) fn time(unix: i64) -> String {
    match unix {
        0 => ZERO_TIME.to_owned(),
        unix => rfc3339(unix),
    }
}

/// A file's modification time as `time.Time` encodes it, which is the zero time
/// when there is none.
pub(crate) fn instant_of(nanos: i64) -> String {
    if nanos <= 0 {
        return ZERO_TIME.to_owned();
    }
    let seconds = nanos.div_euclid(1_000_000_000);
    let fraction = nanos.rem_euclid(1_000_000_000);
    let whole = rfc3339(seconds);
    if fraction == 0 {
        return whole;
    }
    let mut places = format!("{fraction:09}");
    while places.ends_with('0') {
        places.pop();
    }
    format!("{}.{places}Z", whole.trim_end_matches('Z'))
}

/// What Go writes for the zero `time.Time`.
const ZERO_TIME: &str = "0001-01-01T00:00:00Z";

/// A source file's modification time, which is in nanoseconds and is carried
/// with them: it says when a file changed, and two saves a second apart are two
/// different answers.
fn timestamp_nanos(nanos: i64) -> Option<String> {
    if nanos <= 0 {
        return None;
    }
    let seconds = nanos.div_euclid(1_000_000_000);
    let fraction = nanos.rem_euclid(1_000_000_000);
    let whole = rfc3339(seconds);
    if fraction == 0 {
        return Some(whole);
    }
    // Go writes a fraction without its trailing zeros, so `.500` is `.5` there
    // and has to be here too.
    let mut places = format!("{fraction:09}");
    while places.ends_with('0') {
        places.pop();
    }
    Some(format!("{}.{places}Z", whole.trim_end_matches('Z')))
}

/// Now, in the shape a `time.Time` marshals to: RFC 3339 with whatever
/// fraction the clock has, without its trailing zeros.
///
/// The Go side writes these straight from the clock, so the fraction is as long
/// as the clock is fine -- which is the one thing on the wire that two runs
/// cannot share and a comparison has to normalize.
pub(crate) fn instant_now() -> Option<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    timestamp_nanos(i64::try_from(now.as_nanos()).ok()?)
}

/// An instant that is always there, such as when a session runs out.
///
/// Unlike `timestamp`, zero is a real answer here and is not dropped: a session
/// that ended at the epoch has ended, and saying so is not the same as saying
/// nothing.
///
/// And unlike every other date on the wire, this one is in the caller's own time
/// zone, because the Go side marshals it from a `time.Time` and that prints the
/// offset the machine is in. A browser reading `+08:00` and reading `Z` is
/// looking at the same instant, but the string it prints back to its author is
/// not the same one, and the two implementations have to agree about the string.
pub(crate) fn instant(unix: i64) -> String {
    let Some(utc) = chrono::DateTime::from_timestamp(unix, 0) else {
        // Beyond the range a date can be written in. Nothing can have issued a
        // session there, so the answer is the unix second itself rather than a
        // guess: it is still when the session runs out.
        return unix.to_string();
    };
    let text = utc
        .with_timezone(&chrono::Local)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    // Go's layout says `Z` for a zero offset and `+00:00` otherwise; RFC 3339 in
    // chrono calls that use_z, and the two spellings have to be one.
    match text.strip_suffix("+00:00") {
        Some(prefix) => format!("{prefix}Z"),
        None => text,
    }
}

fn rfc3339(unix: i64) -> String {
    let (days, seconds) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The day a time falls on, as Go's `Format("2006-01-02")` writes it.
///
/// A listing prints the publication date and nothing below it: the hour an
/// author published is on the item's own page, and a column of them in a list
/// is a column of the same hour repeated.
pub(crate) fn date(unix: i64) -> String {
    let (year, month, day) = civil_from_days(unix.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// The civil date of a count of days since 1970-01-01, by Howard Hinnant's
/// algorithm. It is the inverse of the one that reads a date in `kite-site`,
/// and it is here rather than in a date crate because one function is not a
/// dependency.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

/// JSON as Go writes it: the bytes of `serde_json`, with the characters
/// `encoding/json` escapes so a document can be embedded in HTML left escaped.
///
/// None of these characters can appear outside a string in valid JSON, so this
/// is a byte substitution rather than something that has to understand the
/// document it is editing.
pub fn go_escape(json: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len());
    let mut at = 0;
    while at < json.len() {
        match json[at] {
            // A backspace and a form feed have shorthand escapes in serde_json
            // and none in encoding/json, so they are spelled out here. The
            // escape is read as a unit, because `\\b` is a backslash followed by
            // the letter b and must be left alone.
            b'\\' if at + 1 < json.len() => {
                match json[at + 1] {
                    b'b' => out.extend_from_slice(b"\\u0008"),
                    b'f' => out.extend_from_slice(b"\\u000c"),
                    _ => out.extend_from_slice(&json[at..at + 2]),
                }
                at += 2;
            }
            b'<' => {
                out.extend_from_slice(b"\\u003c");
                at += 1;
            }
            b'>' => {
                out.extend_from_slice(b"\\u003e");
                at += 1;
            }
            b'&' => {
                out.extend_from_slice(b"\\u0026");
                at += 1;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    // U+2028 and U+2029 are valid JSON but end a line in some parsers, so Go
    // escapes them too. They are three bytes each, and never ASCII.
    let escaped = String::from_utf8_lossy(&out);
    if escaped.contains(['\u{2028}', '\u{2029}']) {
        return escaped
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029")
            .into_bytes();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_detail_writes_its_keys_in_the_go_sides_order() {
        let detail = ThemeDetail {
            info: ThemeInfo {
                name: "paper".to_owned(),
                title: "Paper".to_owned(),
                version: "1.0.0".to_owned(),
                description: "Written".to_owned(),
                author: Some(ThemeAuthor {
                    name: "Ada".to_owned(),
                    url: "https://example.com".to_owned(),
                }),
                license: "MIT".to_owned(),
                homepage: String::new(),
                tags: vec!["a".to_owned(), "b".to_owned()],
                requires: ">=0.1.0".to_owned(),
                builtin: false,
                active: true,
                screenshot: "/api/v1/themes/paper/screenshot".to_owned(),
                problem: String::new(),
            },
            schema: Vec::new(),
            values: BTreeMap::new(),
            stored: Vec::new(),
            layouts: Vec::new(),
        };
        assert_eq!(
            serde_json::to_string(&detail).unwrap(),
            concat!(
                r#"{"name":"paper","title":"Paper","version":"1.0.0","description":"Written","#,
                r#""author":{"name":"Ada","url":"https://example.com"},"license":"MIT","#,
                r#""tags":["a","b"],"requires":">=0.1.0","builtin":false,"active":true,"#,
                r#""screenshot":"/api/v1/themes/paper/screenshot","values":{},"stored":[]}"#,
            )
        );

        // A theme nothing is known about is the zero value the studio is handed
        // while the theme cannot be read: its name twice, and no values.
        let broken = ThemeDetail {
            info: ThemeInfo {
                name: "broken".to_owned(),
                title: "broken".to_owned(),
                version: String::new(),
                description: String::new(),
                author: None,
                license: String::new(),
                homepage: String::new(),
                tags: Vec::new(),
                requires: String::new(),
                builtin: false,
                active: false,
                screenshot: String::new(),
                problem: "theme broken: no theme.yaml".to_owned(),
            },
            schema: Vec::new(),
            values: BTreeMap::new(),
            stored: Vec::new(),
            layouts: Vec::new(),
        };
        assert_eq!(
            serde_json::to_string(&broken).unwrap(),
            concat!(
                r#"{"name":"broken","title":"broken","builtin":false,"active":false,"#,
                r#""problem":"theme broken: no theme.yaml","values":{},"stored":[]}"#,
            )
        );
    }

    #[test]
    fn a_plugin_detail_writes_its_keys_in_the_go_sides_order() {
        let detail = PluginDetail {
            info: PluginInfo {
                id: "probe".to_owned(),
                name: "Probe".to_owned(),
                version: "1.0.0".to_owned(),
                description: String::new(),
                author: None,
                license: String::new(),
                homepage: String::new(),
                requires: String::new(),
                enabled: true,
                injects: true,
                hooks: Vec::new(),
                hosts: vec!["giscus.app".to_owned()],
                problem: String::new(),
            },
            schema: Vec::new(),
            values: BTreeMap::new(),
            stored: vec!["plugins.settings.probe.message".to_owned()],
        };
        assert_eq!(
            serde_json::to_string(&detail).unwrap(),
            concat!(
                r#"{"id":"probe","name":"Probe","version":"1.0.0","enabled":true,"#,
                r#""injects":true,"hosts":["giscus.app"],"values":{},"#,
                r#""stored":["plugins.settings.probe.message"]}"#,
            )
        );
    }

    #[test]
    fn a_time_is_written_in_utc_seconds() {
        assert_eq!(timestamp(Some(0)), None);
        assert_eq!(
            timestamp(Some(1_795_519_526)).unwrap(),
            "2026-11-24T11:25:26Z"
        );
        assert_eq!(timestamp(None), None);
    }

    #[test]
    fn a_time_before_the_epoch_is_still_a_time() {
        assert_eq!(timestamp(Some(-1)).unwrap(), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn a_pinned_item_says_so() {
        assert!(pinned(r#"{"pinned":true}"#));
        assert!(!pinned(r#"{"pinned":"yes"}"#));
        assert!(!pinned("{}"));
        assert!(!pinned("not json"));
    }

    #[test]
    fn the_document_escapes_what_go_escapes() {
        let json = br#"{"body":"a <b> & c"}"#;
        assert_eq!(
            String::from_utf8(go_escape(json)).unwrap(),
            r#"{"body":"a \u003cb\u003e \u0026 c"}"#
        );
    }

    #[test]
    fn a_control_character_is_escaped_go_style() {
        // serde_json writes \b and \f; encoding/json does not.
        let json = serde_json::to_vec(&serde_json::json!({"t": "a\u{8}b\u{c}c"})).unwrap();
        assert_eq!(
            String::from_utf8(go_escape(&json)).unwrap(),
            r#"{"t":"a\u0008b\u000cc"}"#
        );
        // And a real backslash followed by the letter b keeps its letters.
        let json = serde_json::to_vec(&serde_json::json!({"t": "a\\b"})).unwrap();
        assert_eq!(
            String::from_utf8(go_escape(&json)).unwrap(),
            r#"{"t":"a\\b"}"#
        );
    }

    #[test]
    fn a_file_modification_time_keeps_its_fraction_but_not_its_zeros() {
        assert_eq!(timestamp_nanos(0), None);
        assert_eq!(
            timestamp_nanos(1_767_323_045_500_000_000).unwrap(),
            "2026-01-02T03:04:05.5Z"
        );
        assert_eq!(
            timestamp_nanos(1_767_323_045_000_000_000).unwrap(),
            "2026-01-02T03:04:05Z"
        );
        assert_eq!(
            timestamp_nanos(1_767_323_045_000_000_001).unwrap(),
            "2026-01-02T03:04:05.000000001Z"
        );
    }

    // The column keeps a float's `.0` so that a reader restores a `float64`,
    // and `encoding/json` then writes that float as the shortest text that
    // round-trips. All eight of these are what `json.Marshal` said about the
    // same stored meta, measured against the Go type.
}
