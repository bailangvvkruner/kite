//! The theme: the files a page is made of, and the words around them.
//!
//! A theme is embedded in the binary rather than read beside it, for the same
//! reason the admin is: one file to install, and no way for the pages to be an
//! older version than the program that serves them.

use std::path::Path;
use std::sync::Arc;

use minijinja::{AutoEscape, Environment, Output, State, Value};
use serde::Serialize;

use crate::render::i18n::Words;

include!(concat!(env!("OUT_DIR"), "/theme.rs"));

/// The theme Kite carries, which a project uses unless it names another.
pub const BUILTIN: &str = "default";

/// Where a project keeps the themes it names.
pub const DIR: &str = "themes";

/// The theme a site is drawn with.
pub struct Theme {
    env: Environment<'static>,
    words: Arc<Words>,
}

impl Theme {
    /// Reads the built-in theme, with the site's words on top of it.
    pub fn new(root: &Path, language: &str) -> anyhow::Result<Self> {
        let mut env = Environment::new();
        // A partial is a stretch of a page, not a document: the newline that
        // ends it is a newline the page needs back.
        env.set_keep_trailing_newline(true);
        // Go's escaping, character for character: it is what the pages were
        // written against, and it keeps a `+` in a stylesheet address from
        // becoming a space in a query string.
        env.set_formatter(|out: &mut Output, state: &State, value: &Value| {
            let escape = matches!(state.auto_escape(), AutoEscape::Html) && !value.is_safe();
            match escape {
                true => out.write_str(&escaped(&value.to_string())),
                false => write!(out, "{value}"),
            }
            .map_err(minijinja::Error::from)
        });
        for (name, text) in FILES {
            // The stylesheet is included into a page, not rendered on its own,
            // but it is a template all the same: one colour in it is the site's.
            if name.ends_with(".html") || name.ends_with(".css") {
                env.add_template(name, text)?;
            }
        }

        let words = Arc::new(Words::load(FILES, root, language));
        let plain = Arc::clone(&words);
        env.add_function("t", move |key: &str| plain.text(key));
        let counted = Arc::clone(&words);
        env.add_function("tn", move |key: &str, count: i64| counted.count(key, count));
        // A link a theme writes is not text a reader reads: the browser is
        // handed the address as built. A scheme that would run instead of
        // navigate is refused the way the Go side refuses one, because a menu
        // is written in configuration and configuration is not trusted code.
        env.add_filter("url", |value: String| {
            let scheme = value
                .trim_start()
                .split_once(':')
                .map(|(scheme, _)| scheme.to_ascii_lowercase())
                .unwrap_or_default();
            let refused = matches!(scheme.as_str(), "javascript" | "vbscript" | "data" | "file")
                && !value.trim_start().starts_with('/');
            match refused {
                true => Value::from_safe_string("#ZgotmplZ".to_owned()),
                false => Value::from_safe_string(value),
            }
        });

        Ok(Theme { env, words })
    }

    /// The words, for a page model that needs one before it renders.
    pub fn words(&self) -> &Words {
        &self.words
    }

    /// Draws a page of this kind, in the shape the most specific template the
    /// theme has gives it.
    ///
    /// A theme draws a kind of content in a file named for the kind, or in a
    /// directory named for it, and a layout the item's front matter names comes
    /// before either: that is how one theme gives a page a shape of its own.
    pub fn draw<S: Serialize>(
        &self,
        kind: &str,
        type_name: &str,
        layout: &str,
        context: &S,
    ) -> anyhow::Result<String> {
        let name = self.template(kind, type_name, layout)?;
        let template = self.env.get_template(&name)?;
        let value = Value::from_serialize(context);
        Ok(template.render(value)?)
    }

    /// The template a kind is drawn with, most specific first.
    ///
    /// A home, taxonomy and term are listings one and all, and a theme that
    /// draws no page of its own for one of them still has the listing's.
    pub fn template(&self, kind: &str, type_name: &str, layout: &str) -> anyhow::Result<String> {
        let mut candidates: Vec<String> = Vec::new();
        let bases: Vec<&str> = [layout, kind]
            .into_iter()
            .filter(|b| !b.is_empty())
            .collect();
        let prefixes: Vec<String> = match type_name.is_empty() {
            true => vec![String::new()],
            false => vec![format!("{type_name}/"), String::new()],
        };
        for prefix in &prefixes {
            for base in &bases {
                candidates.push(format!("{prefix}{base}.html"));
            }
        }
        if matches!(kind, "home" | "taxonomy" | "term") {
            candidates.push("list.html".to_owned());
        }
        for name in candidates {
            if self.env.get_template(&name).is_ok() {
                return Ok(name);
            }
        }
        anyhow::bail!(
            "the theme has no template for a {kind} page{}",
            match type_name.is_empty() {
                true => String::new(),
                false => format!(" of {type_name}"),
            }
        )
    }
}

/// Escapes text the way `html/template` does in a page or an attribute.
///
/// The set is small and fixed: the five that would end an attribute or a tag,
/// and `+`, which Go escapes so that a query string survives an address bar.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{0}' => out.push('\u{FFFD}'),
            '"' => out.push_str("&#34;"),
            '&' => out.push_str("&amp;"),
            '\'' => out.push_str("&#39;"),
            '+' => out.push_str("&#43;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}
