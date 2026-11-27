//! Putting a plugin's code into the pages it covers.
//!
//! A plugin's `inject` entries are templates, and this is the only place they
//! are drawn. What a template is told is the Go side's shape with the Go side's
//! names -- `Settings`, `Site`, `Page` -- so that an injection written for one
//! build is an injection for the other as long as it only reads values. The one
//! difference is the dot: Go's engine spells a variable `{{ .Settings.x }}` and
//! this one spells it `{{ Settings.x }}`, and the dot is dropped on the way in
//! (see `strip_dot`) rather than left to fail at the first page.
//!
//! Anything past reading values -- `{{ if }}`, `{{ range }}`, pipelines -- is
//! the two engines' own syntax, and an injection that uses it is refused with
//! the engine's own words. That is loud rather than quiet, which is what a
//! manifest written against another engine should be.

use std::collections::BTreeMap;
use std::path::Path;

use minijinja::{AutoEscape, Environment, Output, State, Value as Jinja};
use serde_json::{Value as Json, json};

use crate::plugin;
use crate::url::Resolver;
use kite_site::config::Any;

/// Whether a piece of code goes before `</head>` or before `</body>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Head,
    Body,
}

impl At {
    fn read(text: &str) -> Option<Self> {
        match text {
            "head" => Some(Self::Head),
            "body" => Some(Self::Body),
            _ => None,
        }
    }
}

/// One `inject` entry, with the conditions it carries.
#[derive(Debug, Clone)]
pub struct Rule {
    pub at: At,
    /// The kinds of page it covers, by the site's word for them: `home`,
    /// `single`, `list`, `taxonomy`, `term`. Empty covers every kind.
    pub pages: Vec<String>,
    /// The content kinds it covers, on a single page. Empty covers every kind.
    pub kinds: Vec<String>,
    /// Settings that have to hold for it to apply, by setting name.
    pub when: BTreeMap<String, Json>,
    /// Item params that stop it applying, by param name.
    pub skip: BTreeMap<String, Json>,
}

/// A page as an injection sees it.
///
/// The field names are Go's, because they are what a template says: `Page.URL`,
/// not `Page.url`. A template that reads one reads the same name on both sides.
pub struct PageInfo<'a> {
    pub url: &'a str,
    pub permalink: String,
    /// home, single, list, taxonomy, term or notFound.
    pub kind: &'a str,
    pub title: &'a str,
    /// The item's id, on a single page.
    pub id: &'a str,
    /// The item's content kind, on a single page.
    pub type_: &'a str,
    pub params: BTreeMap<String, Json>,
    pub published_at: Option<i64>,
}

impl PageInfo<'_> {
    fn json(&self) -> serde_json::Value {
        let mut out = json!({
            "URL": self.url,
            "Permalink": self.permalink,
            "Kind": self.kind,
        });
        let map = out.as_object_mut().expect("an object was just built");
        // Left out when empty, as Go leaves an `omitempty` field out: a
        // template testing one for truth is testing the same thing either way.
        if !self.title.is_empty() {
            map.insert("Title".to_owned(), json!(self.title));
        }
        if !self.id.is_empty() {
            map.insert("ID".to_owned(), json!(self.id));
        }
        if !self.type_.is_empty() {
            map.insert("Type".to_owned(), json!(self.type_));
        }
        if !self.params.is_empty() {
            map.insert("Params".to_owned(), json!(self.params));
        }
        if let Some(unix) = self.published_at {
            map.insert("PublishedAt".to_owned(), json!(instant(unix)));
        }
        out
    }
}

/// What a plugin is told about the site.
pub struct SiteInfo<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub base_url: &'a str,
    pub language: &'a str,
}

/// The injections of one plugin, ready to draw.
pub struct Injector {
    /// The plugin's id, which is also the first word of an error it raises.
    pub id: String,
    settings: BTreeMap<String, Json>,
    site: Json,
    rules: Vec<Rule>,
    env: Environment<'static>,
}

impl Injector {
    /// Reads the entries of a plugin that is enabled.
    ///
    /// Every template is parsed here, so that a broken one refuses the plugin
    /// when the site is read rather than failing the first page it covers.
    pub fn new(
        root: &Path,
        id: &str,
        settings: &BTreeMap<String, Json>,
        site: &SiteInfo<'_>,
        links: &Resolver,
    ) -> Result<Option<Self>, String> {
        let manifest = plugin::open(root, id)?;
        if manifest.inject.is_empty() {
            return Ok(None);
        }
        let mut env = Environment::new();
        env.set_keep_trailing_newline(true);
        env.set_formatter(|out: &mut Output, state: &State, value: &Jinja| {
            let escape = matches!(state.auto_escape(), AutoEscape::Html) && !value.is_safe();
            match escape {
                true => out.write_str(&escaped(&value.to_string())),
                false => write!(out, "{value}"),
            }
            .map_err(minijinja::Error::from)
        });

        let asset = links.clone();
        let plugin_id = id.to_owned();
        // `asset "style.css"` is `plugins/<id>/style.css`: a plugin's files are
        // published beside its own directory, not under an `assets/` prefix.
        env.add_function("asset", move |name: &str| {
            asset.rel(&format!("{}/{plugin_id}/{name}", plugin::DIR))
        });

        let mut rules = Vec::with_capacity(manifest.inject.len());
        for (at, entry) in manifest.inject.iter().enumerate() {
            let name = format!("plugin/{id}/inject/{}", at + 1);
            let text = as_jinja(&entry.html);
            env.add_template_owned(name, text)
                .map_err(|err| format!("plugin {id}: inject {}: {err}", at + 1))?;
            rules.push(Rule {
                // `validate` refuses an entry that names neither, so a value
                // that reached here is one of the two.
                at: At::read(&entry.at).unwrap_or(At::Body),
                pages: entry.pages.clone(),
                kinds: entry.kinds.clone(),
                when: entry.when.clone(),
                skip: entry.skip.clone(),
            });
        }

        Ok(Some(Self {
            id: id.to_owned(),
            settings: settings.clone(),
            site: json!({
                "Title": site.title,
                "Description": site.description,
                "BaseURL": site.base_url,
                "Language": site.language,
            }),
            rules,
            env,
        }))
    }

    /// Adds this plugin's code to a page, in the order the entries are written.
    ///
    /// A rule that does not cover the page contributes nothing, and neither
    /// does a plugin whose code is empty: a page with no injections in it is
    /// the page it was.
    pub fn apply(&self, html: String, page: &PageInfo<'_>) -> Result<String, String> {
        let mut head = String::new();
        let mut body = String::new();
        let data = json!({
            "Settings": self.settings,
            "Site": self.site,
            "Page": page.json(),
        });
        for (at, rule) in self.rules.iter().enumerate() {
            if !covers(rule, page, &self.settings) {
                continue;
            }
            let name = format!("plugin/{}/inject/{}", self.id, at + 1);
            let drawn = self
                .env
                .get_template(&name)
                .and_then(|one| one.render(&data))
                .map_err(|err| format!("{name}: {err}"))?;
            let into = match rule.at {
                At::Head => &mut head,
                At::Body => &mut body,
            };
            into.push_str(&drawn);
            // Go writes one newline after each piece, which is what keeps two
            // injections from running into one another on a line of their own.
            into.push('\n');
        }
        Ok(insert(html, &head, &body))
    }
}

/// Whether a rule applies to a page.
fn covers(rule: &Rule, page: &PageInfo<'_>, settings: &BTreeMap<String, Json>) -> bool {
    if !rule.pages.is_empty() && !rule.pages.iter().any(|one| one == page.kind) {
        return false;
    }
    if !rule.kinds.is_empty()
        && (page.kind != "single" || !rule.kinds.iter().any(|one| one == page.type_))
    {
        return false;
    }
    for (key, want) in &rule.when {
        if !matches(settings.get(key), want) {
            return false;
        }
    }
    for (key, value) in &rule.skip {
        if let Some(have) = page.params.get(key)
            && matches(Some(have), value)
        {
            return false;
        }
    }
    true
}

/// Compares a setting with what a rule wants of it, any of a list.
///
/// A switch is the case worth spelling out: front matter says a switch in more
/// words than YAML reads as one -- `yes`, `on` -- and a rule written `when:
/// {comments: true}` has to match a page that says `comments: yes`.
fn matches(have: Option<&Json>, want: &Json) -> bool {
    if let Json::Array(list) = want {
        return list.iter().any(|one| matches(have, one));
    }
    if let Json::Bool(flag) = want {
        match said(have).to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" => return *flag,
            "false" | "no" | "off" => return !*flag,
            _ => {}
        }
    }
    said(have) == said(Some(want))
}

/// How a value is written when it is compared as a string.
///
/// Go compares with `fmt.Sprint`, so a list is its bracketed form and a map its
/// dotted one; only the scalars are ever what a rule asks about.
fn said(value: Option<&Json>) -> String {
    match value {
        None | Some(Json::Null) => String::new(),
        Some(Json::Bool(one)) => one.to_string(),
        Some(Json::Number(one)) => one.to_string(),
        Some(Json::String(one)) => one.clone(),
        Some(Json::Array(_)) => "<list>".to_owned(),
        Some(Json::Object(_)) => "<map>".to_owned(),
    }
}

/// A date as Go writes one into JSON: RFC 3339 in UTC.
fn instant(unix: i64) -> String {
    crate::render::time::rfc3339(unix)
}

/// A value from `kite.yaml` as JSON, which is what a template is handed.
pub fn json_of(value: &Any) -> Json {
    match value {
        Any::Null => Json::Null,
        Any::Bool(one) => json!(one),
        Any::Int(one) => json!(one),
        Any::Float(one) => json!(one),
        Any::Str(one) => json!(one),
        Any::Seq(list) => Json::Array(list.iter().map(json_of).collect()),
        Any::Map(map) => {
            let mut out = serde_json::Map::new();
            for (key, one) in map {
                out.insert(key.clone(), json_of(one));
            }
            Json::Object(out)
        }
    }
}

/// A value from an item's front matter as JSON.
pub fn json_of_yaml(value: &serde_yaml::Value) -> Json {
    match value {
        serde_yaml::Value::Null => Json::Null,
        serde_yaml::Value::Bool(one) => json!(one),
        serde_yaml::Value::Number(one) => match (one.as_i64(), one.as_f64()) {
            (Some(one), _) => json!(one),
            (None, Some(one)) => json!(one),
            // A number no machine can hold reads as nothing rather than as the
            // nearest wrong one.
            _ => Json::Null,
        },
        serde_yaml::Value::String(one) => json!(one),
        serde_yaml::Value::Sequence(list) => Json::Array(list.iter().map(json_of_yaml).collect()),
        serde_yaml::Value::Mapping(map) => {
            let mut out = serde_json::Map::new();
            for (key, one) in map {
                out.insert(said_yaml(key), json_of_yaml(one));
            }
            Json::Object(out)
        }
        // A tag is read as the value it is on, which is what Go's YAML reader
        // gives a `map[string]any` without a decoder for the tag.
        serde_yaml::Value::Tagged(one) => json_of_yaml(&one.value),
    }
}

/// The front matter of an item, which is what a plugin's `skip` is read against.
pub fn params_of(item: &kite_site::item::Item) -> BTreeMap<String, Json> {
    let mut out = BTreeMap::new();
    for (key, value) in &item.meta {
        out.insert(key.clone(), json_of_yaml(value));
    }
    out
}

fn said_yaml(value: &serde_yaml::Value) -> String {
    match value {
        serde_yaml::Value::String(one) => one.clone(),
        other => format!("{other:?}"),
    }
}

/// Rewrites a Go injection as this engine's own syntax, as far as a value can
/// be read without the two engines agreeing on anything else.
///
/// Two differences are worth bridging, because they are what an injection that
/// only reads values is made of:
///
/// * a variable is spelled `{{ .Settings.x }}` in Go and `{{ Settings.x }}`
///   here, so the leading dot goes;
/// * a call is spelled `{{ asset "x.css" }}` in Go and `asset("x.css")` here,
///   so the parentheses are added.
///
/// Anything past that -- `{{ if }}`, `{{ range }}`, pipelines -- is the two
/// engines' own language, and a template using it fails when it is parsed, with
/// the engine's own words. That is loud rather than quiet.
fn as_jinja(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'{' && bytes.get(at + 1) == Some(&b'{') {
            out.push_str("{{");
            at += 2;
            // Go writes a space after the braces that this engine does not
            // need, and the dot that this engine has no use for.
            let start = at;
            while at < bytes.len() && (bytes[at] == b' ' || bytes[at] == b'\t') {
                at += 1;
            }
            if bytes.get(at) == Some(&b'.') {
                at += 1;
                while at < bytes.len() && (bytes[at] == b' ' || bytes[at] == b'\t') {
                    at += 1;
                }
            } else {
                out.push_str(&text[start..at]);
            }
            // A call: an identifier, whitespace, then a string. Go's engine
            // takes the argument that way and this one wants parentheses. The
            // identifier is only consumed once the string is seen, because
            // `Settings.x` also starts with a name.
            let mut probe = at;
            while probe < bytes.len()
                && (bytes[probe].is_ascii_alphanumeric() || bytes[probe] == b'_')
            {
                probe += 1;
            }
            let mut space = probe;
            while space < bytes.len() && (bytes[space] == b' ' || bytes[space] == b'\t') {
                space += 1;
            }
            if probe > at && space > probe && bytes.get(space) == Some(&b'"') {
                // The one argument runs to the closing quote, which Go's own
                // string syntax leaves unescaped inside these templates.
                let mut close = space + 1;
                while close < bytes.len() && bytes[close] != b'"' {
                    close += 1;
                }
                if close < bytes.len() {
                    out.push_str(&text[at..probe]);
                    out.push('(');
                    out.push_str(&text[space..=close]);
                    out.push(')');
                    at = close + 1;
                    continue;
                }
            }
            continue;
        }
        let step = text[at..].chars().next().map(char::len_utf8).unwrap_or(1);
        out.push_str(&text[at..at + step]);
        at += step;
    }
    out
}

/// Where the first `</head` with only whitespace after it starts.
fn head_end(html: &str) -> Option<usize> {
    find_end(html, "</head")
}

/// Where the first `<body` followed by a space or `>` starts.
fn body_start(html: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    while let Some(found) = lower[at..].find("<body") {
        let end = at + found + "<body".len();
        match html.as_bytes().get(end) {
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r') | Some(b'>') => {
                return Some(at + found);
            }
            _ => at = end,
        }
    }
    None
}

/// Where the last `</body` with only whitespace after it starts.
fn body_end(html: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    let mut last = None;
    while let Some(found) = lower[at..].find("</body") {
        let mut end = at + found + "</body".len();
        while matches!(
            html.as_bytes().get(end),
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
        ) {
            end += 1;
        }
        if html.as_bytes().get(end) == Some(&b'>') {
            last = Some(at + found);
        }
        at = at + found + "</body".len();
    }
    last
}

fn find_end(html: &str, tag: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    while let Some(found) = lower[at..].find(tag) {
        let mut end = at + found + tag.len();
        while matches!(
            html.as_bytes().get(end),
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
        ) {
            end += 1;
        }
        if html.as_bytes().get(end) == Some(&b'>') {
            return Some(at + found);
        }
        at = at + found + tag.len();
    }
    None
}

/// Puts head code before the first `</head>` and body code before the last
/// `</body>`.
///
/// A page that leaves either tag out, which HTML allows, gets the head code
/// before its body and the body code at its very end -- the same answer Go
/// gives, because a page with no `</head>` still has to have its head code
/// somewhere before the content it describes.
pub fn insert(html: String, head: &str, body: &str) -> String {
    let mut out = html;
    if !head.is_empty() {
        match head_end(&out) {
            Some(at) => out.insert_str(at, head),
            None => match body_start(&out) {
                Some(at) => out.insert_str(at, head),
                None => out.insert_str(0, head),
            },
        }
    }
    if !body.is_empty() {
        match body_end(&out) {
            Some(at) => out.insert_str(at, body),
            None => out.push_str(body),
        }
    }
    out
}

/// Go's HTML escaping, character for character.
fn escaped(text: &str) -> String {
    crate::render::theme::escaped(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_code_goes_before_the_first_head_end() {
        let out = insert(
            "<html><head><title>x</title></head><body>hi</body></html>".to_owned(),
            "<meta>\n",
            "",
        );
        assert_eq!(
            out,
            "<html><head><title>x</title><meta>\n</head><body>hi</body></html>"
        );
    }

    #[test]
    fn body_code_goes_before_the_last_body_end() {
        // A page can hold a body inside a comment or a template; the last one
        // is the page's own.
        let out = insert(
            "<html><body>a</body><body>b</body></html>".to_owned(),
            "",
            "<script></script>\n",
        );
        assert_eq!(
            out,
            "<html><body>a</body><body>b<script></script>\n</body></html>"
        );
    }

    #[test]
    fn a_page_with_no_head_gets_head_code_before_its_body() {
        let out = insert("<body>hi</body>".to_owned(), "<meta>\n", "");
        assert_eq!(out, "<meta>\n<body>hi</body>");
    }

    #[test]
    fn a_page_with_neither_tag_gets_head_code_first_and_body_code_last() {
        let out = insert("hi".to_owned(), "<meta>\n", "<script>\n");
        assert_eq!(out, "<meta>\nhi<script>\n");
    }

    #[test]
    fn a_tag_with_whitespace_or_an_attribute_is_still_the_tag() {
        let out = insert(
            "<HTML><HEAD ></HEAD ><BODY class=\"x\"></BODY >".to_owned(),
            "h",
            "b",
        );
        assert_eq!(out, "<HTML><HEAD >h</HEAD ><BODY class=\"x\">b</BODY >");
    }

    #[test]
    fn a_go_variable_reads_as_this_engines() {
        // The dot and the space before it are Go's way of spelling a variable;
        // both go, because this engine's spelling has neither.
        assert_eq!(as_jinja("{{ .Settings.x }}"), "{{Settings.x }}");
        assert_eq!(as_jinja("{{.Settings.x}}"), "{{Settings.x}}");
        // A value written this engine's way already is left exactly as it was.
        assert_eq!(as_jinja("{{ Settings.x }}"), "{{ Settings.x }}");
        // A dot inside a name or a string is not a variable.
        assert_eq!(as_jinja("{{ a.b }}"), "{{ a.b }}");
        assert_eq!(as_jinja("x {{ 'a.b' }}"), "x {{ 'a.b' }}");
    }

    #[test]
    fn a_go_call_reads_as_this_engines() {
        // Only the parentheses are added: the space around the argument is
        // Go's own layout and reads the same either way.
        assert_eq!(as_jinja("{{ asset \"a.css\" }}"), "{{ asset(\"a.css\") }}");
        assert_eq!(as_jinja("{{asset \"a.css\"}}"), "{{asset(\"a.css\")}}");
        // A value that is not a call is left as it was.
        assert_eq!(as_jinja("{{ x | length }}"), "{{ x | length }}");
    }

    #[test]
    fn a_switch_matches_the_words_front_matter_says_it_in() {
        let want = json!(true);
        assert!(matches(Some(&json!(true)), &want));
        assert!(matches(Some(&json!("yes")), &want));
        assert!(matches(Some(&json!("ON")), &want));
        assert!(!matches(Some(&json!("no")), &want));
        assert!(!matches(None, &want));
    }

    #[test]
    fn a_list_of_wants_matches_any_of_them() {
        let want = json!(["a", "b"]);
        assert!(matches(Some(&json!("b")), &want));
        assert!(!matches(Some(&json!("c")), &want));
    }

    fn page<'a>(kind: &'a str, kind_of_item: &'a str) -> PageInfo<'a> {
        PageInfo {
            url: "/x/",
            permalink: "https://example.com/x/".to_owned(),
            kind,
            title: "X",
            id: "x",
            type_: kind_of_item,
            params: BTreeMap::new(),
            published_at: None,
        }
    }

    fn rule(pages: &[&str], kinds: &[&str]) -> Rule {
        Rule {
            at: At::Head,
            pages: pages.iter().map(|one| (*one).to_owned()).collect(),
            kinds: kinds.iter().map(|one| (*one).to_owned()).collect(),
            when: BTreeMap::new(),
            skip: BTreeMap::new(),
        }
    }

    #[test]
    fn a_rule_naming_pages_covers_only_those() {
        let single = rule(&["single"], &[]);
        assert!(covers(&single, &page("single", "post"), &BTreeMap::new()));
        assert!(!covers(&single, &page("home", "post"), &BTreeMap::new()));
        // A rule with no pages covers every page.
        let every = rule(&[], &[]);
        assert!(covers(&every, &page("home", "post"), &BTreeMap::new()));
    }

    #[test]
    fn a_rule_naming_kinds_covers_only_the_pages_of_those_items() {
        let posts = rule(&[], &["post"]);
        assert!(covers(&posts, &page("single", "post"), &BTreeMap::new()));
        assert!(!covers(&posts, &page("single", "page"), &BTreeMap::new()));
        // A listing has no item, so no item kind can match it.
        assert!(!covers(&posts, &page("home", "post"), &BTreeMap::new()));
    }
}
