//! Renders a configuration as text two implementations can compare.
//!
//! Same idea as `kite-index-dump`: one line per value, `path = token`, paths
//! sorted so that a disagreement lands on a line number. The Go half is
//! `internal/config/config_parity_test.go`.
//!
//! A declared type's `fields` are rendered too, at `v2`. A schema is not a map
//! of scalars — it has an order, which a map cannot hold and a form must keep —
//! so it gets a shape of its own: one indexed block per field, nested schemas
//! beneath their parent. Comparing it is what keeps the studio's form the same
//! on both sides.
//!
//! Floats — `min`, `max`, `step`, and any float default — print as `f*` or `~`,
//! presence rather than digits, for the reason given at [`Writer::any_value`].
//! Everything else in the file is here, including the values nobody wrote: the
//! defaults are half the contract.

use std::collections::BTreeMap;

use crate::config::{Any, Config, Keywords, MenuEntry};
use crate::schema::Schema;

/// Bumped when the shape of the text changes.
pub const HEADER: &str = "kite-site-config v2";

/// Renders the whole configuration.
pub fn render(config: &Config) -> String {
    let mut lines: Vec<(String, String)> = Vec::new();
    let mut out = Writer(&mut lines);

    out.scalar("apps.index", &config.apps.index);
    out.scalar("apps.key", &config.apps.key);

    out.scalar("build.feed", &config.build.feed);
    for (i, alias) in config.build.feed_aliases.iter().enumerate() {
        out.scalar(&format!("build.feedAliases[{i}]"), alias);
    }
    out.scalar("build.feedLimit", &config.build.feed_limit);
    out.scalar("build.minify", &config.build.minify);
    out.scalar("build.output", &config.build.output);
    out.scalar("build.pageSize", &config.build.page_size);
    for (kind, size) in &config.build.pagination {
        out.scalar(&format!("build.pagination.{kind}"), size);
    }
    out.scalar("build.sitemap", &config.build.sitemap);
    out.scalar("build.stamp", &config.build.stamp);
    out.scalar("build.urlStyle", &config.build.url_style);

    out.scalar("content.dir", &config.content.dir);
    out.scalar("content.store", &config.content.store);
    match &config.content.default_category {
        Some(name) => out.scalar("content.defaultCategory", name),
        None => out.null("content.defaultCategory"),
    }
    for (i, declared) in config.content.types.iter().enumerate() {
        let at = format!("content.types[{i}]");
        out.scalar(&format!("{at}.dir"), &declared.dir);
        out.scalar(&format!("{at}.feed"), &declared.feed);
        out.scalar(&format!("{at}.kind"), &declared.kind);
        out.scalar(&format!("{at}.label"), &declared.label);
        out.scalar(&format!("{at}.layout"), &declared.layout);
        out.scalar(&format!("{at}.order"), &declared.order);
        out.scalar(&format!("{at}.route"), &declared.route);
        for (j, term) in declared.taxonomies.iter().enumerate() {
            out.scalar(&format!("{at}.taxonomies[{j}]"), term);
        }
        out.schema(&format!("{at}.fields"), &declared.fields);
    }

    out.scalar("markdown.hardWraps", &config.markdown.hard_wraps);
    out.scalar("markdown.highlightTheme", &config.markdown.highlight_theme);
    out.scalar("markdown.typographer", &config.markdown.typographer);
    out.scalar("markdown.unsafeHTML", &config.markdown.unsafe_html);

    for (name, entries) in &config.menus {
        out.menu(&format!("menus.{name}"), entries);
    }

    for (i, id) in config.plugins.enabled.iter().enumerate() {
        out.scalar(&format!("plugins.enabled[{i}]"), id);
    }
    for (id, settings) in &config.plugins.settings {
        out.any_map(&format!("plugins.settings.{id}"), settings);
    }

    out.scalar("publish.branch", &config.publish.branch);
    out.scalar("publish.commitMessage", &config.publish.message);
    for (i, endpoint) in config.publish.ping.iter().enumerate() {
        out.scalar(&format!("publish.ping[{i}]"), endpoint);
    }
    out.scalar("publish.publisher", &config.publish.publisher);

    out.scalar("site.author", &config.site.author);
    out.scalar("site.baseURL", &config.site.base_url);
    out.scalar("site.description", &config.site.description);
    out.scalar("site.footerHTML", &config.site.footer_html);
    out.scalar("site.headHTML", &config.site.head_html);
    out.keywords("site.keywords", &config.site.keywords);
    out.scalar("site.language", &config.site.language);
    out.scalar("site.noindex", &config.site.no_index);
    out.any_map("site.params", &config.site.params);
    out.scalar("site.timezone", &config.site.timezone);
    out.scalar("site.title", &config.site.title);

    out.scalar("theme.name", &config.theme.name);
    out.any_map("theme.settings", &config.theme.settings);

    lines.sort();
    let mut text = String::from(HEADER);
    text.push('\n');
    for (path, token) in lines {
        text.push_str(&path);
        text.push(' ');
        text.push_str(&token);
        text.push('\n');
    }
    text
}

/// Collects one `path = token` line per value.
///
/// Sorting happens at the end rather than at every level, so that the order the
/// lines were written in cannot show up in the dump.
struct Writer<'a>(&'a mut Vec<(String, String)>);

impl Writer<'_> {
    fn push(&mut self, path: &str, token: String) {
        self.0.push((path.to_owned(), token));
    }

    fn null(&mut self, path: &str) {
        self.push(path, "~".to_owned());
    }

    fn scalar<T: Scalar>(&mut self, path: &str, value: &T) {
        self.push(path, value.token());
    }

    fn keywords(&mut self, path: &str, keywords: &Keywords) {
        for (i, word) in keywords.0.iter().enumerate() {
            self.scalar(&format!("{path}[{i}]"), word);
        }
    }

    fn menu(&mut self, path: &str, entries: &[MenuEntry]) {
        for (i, entry) in entries.iter().enumerate() {
            let at = format!("{path}[{i}]");
            self.scalar(&format!("{at}.name"), &entry.name);
            self.scalar(&format!("{at}.url"), &entry.url);
            self.any_map(&format!("{at}.params"), &entry.params);
            self.menu(&format!("{at}.children"), &entry.children);
        }
    }

    fn any_map(&mut self, path: &str, map: &BTreeMap<String, Any>) {
        for (key, value) in map {
            self.any_value(&format!("{path}.{key}"), value);
        }
    }

    /// One indexed block per field, in the order the form is drawn in.
    fn schema(&mut self, path: &str, schema: &Schema) {
        for (i, field) in schema.iter().enumerate() {
            let at = format!("{path}[{i}]");
            self.scalar(&format!("{at}.key"), &field.key);
            self.scalar(&format!("{at}.type"), &field.kind);
            self.scalar(&format!("{at}.label"), &field.label);
            self.scalar(&format!("{at}.help"), &field.help);
            match &field.default {
                Some(value) => self.any_value(&format!("{at}.default"), value),
                None => self.null(&format!("{at}.default")),
            }
            self.scalar(&format!("{at}.required"), &field.required);
            self.scalar(&format!("{at}.placeholder"), &field.placeholder);
            for (j, choice) in field.options.iter().enumerate() {
                self.scalar(&format!("{at}.options[{j}].value"), &choice.value);
                self.scalar(&format!("{at}.options[{j}].label"), &choice.label);
            }
            for (name, bound) in [("min", field.min), ("max", field.max), ("step", field.step)] {
                match bound {
                    Some(_) => self.push(&format!("{at}.{name}"), "f*".to_owned()),
                    None => self.null(&format!("{at}.{name}")),
                }
            }
            self.scalar(&format!("{at}.language"), &field.language);
            self.scalar(&format!("{at}.preview"), &field.preview);
            self.any_map(&format!("{at}.showIf"), &field.show_if);
            self.schema(&format!("{at}.fields"), &field.fields);
        }
    }

    fn any_value(&mut self, path: &str, value: &Any) {
        match value {
            Any::Null => self.null(path),
            Any::Bool(v) => self.scalar(path, v),
            Any::Int(v) => self.scalar(path, v),
            // A float's own text is `strconv.FormatFloat`'s, which this side
            // cannot reproduce without reimplementing it. The dump says one is
            // there; the digits are left to the side that owns the format, and
            // the parity fixtures keep settings to the shapes an admin form
            // writes.
            Any::Float(_) => self.push(path, "f*".to_owned()),
            Any::Str(v) => self.scalar(path, v),
            Any::Seq(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.any_value(&format!("{path}[{i}]"), item);
                }
            }
            Any::Map(map) => self.any_map(path, map),
        }
    }
}

/// The token a value prints as. Go's half applies the same rules.
trait Scalar {
    fn token(&self) -> String;
}

impl Scalar for bool {
    fn token(&self) -> String {
        if *self { "true" } else { "false" }.to_owned()
    }
}

impl Scalar for i64 {
    fn token(&self) -> String {
        format!("i{self}")
    }
}

impl Scalar for String {
    fn token(&self) -> String {
        format!("s{}", quoted(self))
    }
}

impl Scalar for &String {
    fn token(&self) -> String {
        format!("s{}", quoted(self))
    }
}

impl Scalar for str {
    fn token(&self) -> String {
        format!("s{}", quoted(self))
    }
}

/// Quotes and escapes text the way Go's `%q` does, so that a sentence naming
/// what a caller sent reads the same on both sides.
///
/// It is a replacement for `strconv.Quote` rather than a general escaper: the
/// characters Go gives a shorthand are spelled with one, and everything else
/// that is printable is left as it stands -- a refusal about a slug with a
/// space in it must not differ from the same refusal on the Go side.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn render_yaml(text: &str) -> String {
        let mut config: Config = serde_yaml::from_str(text).expect("parses");
        config.normalize();
        config.validate().expect("valid");
        render(&config)
    }

    #[test]
    fn the_dump_starts_with_its_header_and_is_sorted() {
        let text = render_yaml("site:\n  title: T\n");
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(HEADER));
        let paths: Vec<&str> = lines.map(|l| l.split(' ').next().unwrap()).collect();
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted);
    }

    #[test]
    fn the_defaults_are_in_the_dump() {
        let text = render_yaml("site:\n  title: T\n");
        assert!(text.contains("\nbuild.pageSize i10\n"));
        assert!(text.contains("\nbuild.feedLimit i20\n"));
        assert!(text.contains("\ntheme.name s\"default\"\n"));
        assert!(text.contains("\nsite.language s\"en\"\n"));
        assert!(text.contains("\ncontent.defaultCategory ~\n"));
    }

    #[test]
    fn a_body_spanning_lines_stays_one_line() {
        let text = render_yaml("site:\n  title: \"a\\nb\\\"c\"\n");
        assert!(text.contains(r#"site.title s"a\nb\"c""#), "{text}");
    }
}
