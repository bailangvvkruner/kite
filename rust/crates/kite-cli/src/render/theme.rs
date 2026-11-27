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

/// Why a theme cannot be drawn, in the two shapes the answer comes in.
///
/// The difference is not a detail: one says there is no theme by that name, the
/// other says what is wrong with the one that is there. A build names the theme
/// it failed on -- `themes/mine: ...` -- while a list already says which row it
/// is talking about, so the same sentence is prefixed in one place and not the
/// other. Which of the two it is is therefore decided where the failure happens
/// and carried here, rather than guessed from the text later.
#[derive(Debug)]
pub enum Failure {
    /// There is nothing by that name to draw with.
    Nowhere(anyhow::Error),
    /// There is, and it will not draw.
    Unusable(anyhow::Error),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Nowhere(err) | Failure::Unusable(err) => write!(f, "{err:#}"),
        }
    }
}

/// The origin a failure to draw is reported from, as the Go side spells it.
pub fn origin(name: &str) -> String {
    match name.is_empty() || name == BUILTIN {
        true => "built-in theme".to_owned(),
        false => format!("{DIR}/{name}"),
    }
}

impl Theme {
    /// Reads the theme a site names, with the site's words on top of it.
    ///
    /// A theme is where a page's shape comes from, so it is read the way the
    /// static files beside it are (see `static_files`): the built-in theme is
    /// the floor, a theme under `themes/<name>` is laid over it, and the site's
    /// own `layouts/` is laid over that. A site can therefore replace one
    /// template without owning the theme it came from.
    ///
    /// A name that cannot be used is an error rather than the built-in theme: a
    /// site that quietly drew with a theme other than the one it named would
    /// publish pages nobody chose.
    pub fn new(root: &Path, name: &str, language: &str) -> Result<Self, Failure> {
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

        // The built-in theme first: everything after it is an answer to one of
        // its templates, including a theme that has no opinion about a page.
        let mut files: Vec<(String, String)> = FILES
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
            .collect();

        // Then the theme the site named, then the site's own layouts.
        //
        // A theme read here is laid out like the built-in one: templates at the
        // top, partials in `partials/`. That is not the Go side's layout, which
        // keeps them under `layouts/` -- the two engines read different syntax,
        // so they cannot share a directory either.
        let installed = installed_dir(root, name)?;
        if let Some(dir) = &installed {
            files = layer(&files, dir).map_err(Failure::Unusable)?;
        }
        files = layer(&files, &root.join("layouts")).map_err(Failure::Unusable)?;

        // Every template is parsed here, once, so that a theme with a broken one
        // is a theme this build says it cannot draw rather than a page that
        // fails halfway through a build or a request.
        for (name, text) in &files {
            // The stylesheet is included into a page, not rendered on its own,
            // but it is a template all the same: one colour in it is the site's.
            if name.ends_with(".html") || name.ends_with(".css") {
                env.add_template_owned(name.clone(), text.clone())
                    .map_err(|err| Failure::Unusable(anyhow::anyhow!("{name}: {err}")))?;
            }
        }

        // A theme's words are looked up the way its templates are: whatever the
        // theme says first, the built-in wording for anything it leaves out.
        //
        // A language pack is a top-level `<language>.yaml`, or the same file
        // under `i18n/` -- the built-in theme carries its words at the top and a
        // theme a site installs keeps them in `i18n/`, and both are one table of
        // dotted keys here. The manifest is not a pack: `theme.yaml` is what the
        // theme *is*, not what it says.
        let mut packs: Vec<(String, String)> = files
            .iter()
            .filter_map(|(name, text)| {
                let bare = name.strip_prefix("i18n/").unwrap_or(name);
                let is_pack = bare != crate::theme::MANIFEST && bare.ends_with(".yaml");
                is_pack.then(|| (bare.to_owned(), text.clone()))
            })
            .collect();
        if let Some(dir) = &installed {
            packs.extend(files_from(&dir.join("i18n")).map_err(Failure::Unusable)?);
        }
        let words = Arc::new(Words::load(
            |asked| {
                let bare = asked.strip_prefix("i18n/").unwrap_or(asked);
                let spelled = match bare.ends_with(".yaml") {
                    true => bare.to_owned(),
                    false => format!("{bare}.yaml"),
                };
                packs
                    .iter()
                    .find(|(name, _)| name == bare || name == &spelled)
                    .map(|(_, text)| text.clone())
            },
            root,
            language,
        ));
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

/// The directory a site's own theme lives in, or nothing when it uses the
/// built-in one.
///
/// A name that cannot be used is an error rather than the built-in theme: a
/// site that quietly drew with a theme other than the one it named would
/// publish pages nobody chose, and the mistake would surface as pages rather
/// than as a line saying what to fix.
fn installed_dir(root: &Path, name: &str) -> Result<Option<std::path::PathBuf>, Failure> {
    // A site that names nothing, or names `default`, is the built-in theme.
    if name.is_empty() || name == BUILTIN {
        return Ok(None);
    }
    if !valid_name(name) {
        return Err(Failure::Nowhere(anyhow::anyhow!(
            "site: {name:?} cannot name a theme, which is one directory under {DIR}/"
        )));
    }
    let dir = root.join(DIR).join(name);
    if !dir.is_dir() {
        return Err(Failure::Nowhere(anyhow::anyhow!(
            "site: theme {name:?} not found in {DIR}/"
        )));
    }
    // A theme that keeps its templates under `layouts/` was written for the Go
    // side, and says so in the only place that matters: the shape on disk. It
    // cannot be drawn here, and the honest thing to say is which theme it is
    // rather than which line of it will not parse.
    if dir.join("layouts").is_dir() {
        return Err(Failure::Unusable(anyhow::anyhow!(
            "this theme is written for Go's templates; this build draws one with templates \
             at the top of the theme directory"
        )));
    }
    // The template names a page is drawn from are the theme's own, but what it
    // *is* is said by its manifest: a directory without one is not a theme, and
    // drawing with it would be inventing a theme out of whatever is in there.
    //
    // The wording is the Go side's, which reports this through `io/fs` and so
    // does not say what the operating system calls the mistake: a file that is
    // not there is one sentence in every locale. Saying the system's own words
    // here would make a message that changes with the language Windows speaks.
    let manifest = dir.join(crate::theme::MANIFEST);
    let text = std::fs::read_to_string(&manifest).map_err(|err| {
        Failure::Unusable(anyhow::anyhow!(
            "theme: read {}: open {}: {}",
            crate::theme::MANIFEST,
            crate::theme::MANIFEST,
            said(&err)
        ))
    })?;
    let manifest = crate::theme::parse(&text).map_err(|err| {
        Failure::Unusable(anyhow::anyhow!(
            "theme: parse {}: {err}",
            crate::theme::MANIFEST
        ))
    })?;
    // The descriptor is checked here rather than when a page fails to draw: a
    // theme whose settings a form cannot show is not a theme to build with, and
    // the sentence saying which line is wrong is worth more before the build
    // than during it. The checks and their wording are the Go side's, because
    // this is what `theme list` and the studio print.
    crate::theme::validate(&manifest).map_err(|err| Failure::Unusable(anyhow::anyhow!(err)))?;
    // A theme written for a Kite it is not running on is refused rather than
    // drawn and left to fail somewhere in a template.
    crate::requires::requires(
        "theme",
        &manifest.name,
        &manifest.requires,
        kite_core::VERSION,
    )
    .map_err(|err| Failure::Unusable(anyhow::anyhow!(err)))?;
    if !manifest.supports_static() {
        return Err(Failure::Unusable(anyhow::anyhow!(
            "the theme says it cannot be built into a static site"
        )));
    }
    Ok(Some(dir))
}

/// What the Go side's `io/fs` calls a failure to open a file.
///
/// These are not strings from this machine: `syscall.Errno` prints a fixed
/// English sentence whatever language the system speaks, and a message that
/// changes with the locale is one no test can hold still.
fn said(err: &std::io::Error) -> &'static str {
    match err.kind() {
        std::io::ErrorKind::NotFound => "The system cannot find the file specified.",
        std::io::ErrorKind::PermissionDenied => "Access is denied.",
        std::io::ErrorKind::IsADirectory => "The parameter is incorrect.",
        _ => "The parameter is incorrect.",
    }
}

/// A theme's name is one directory, never a path, and spelled the way a
/// directory is: no separators, no step off it, and starting with a letter or a
/// digit so that a dot means a dot.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Lays the files of a directory over a theme's, the directory winning.
///
/// A template is a name, not a place: a theme replaces one by carrying a file
/// of the same name, and a site replaces one of the theme's the same way.
fn layer(files: &[(String, String)], dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let mut out = files.to_vec();
    for (name, text) in files_from(dir)? {
        match out.iter().position(|(known, _)| *known == name) {
            Some(at) => out[at].1 = text,
            None => out.push((name, text)),
        }
    }
    Ok(out)
}

/// Every file under a directory, named by its path from there with forward
/// slashes.
///
/// A directory that is not there is no files, not an error: a theme without an
/// `i18n/`, or a site without `layouts/`, is a site that says everything the
/// built-in theme does.
fn files_from(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    walk(dir, "", &mut out)?;
    out.sort_by(|(left, _), (right, _)| left.cmp(right));
    Ok(out)
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) -> anyhow::Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    let mut names: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    names.sort();
    for path in names {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        // A dot file is the computer's, not the theme's.
        if name.starts_with('.') {
            continue;
        }
        let relative = match prefix.is_empty() {
            true => name.to_owned(),
            false => format!("{prefix}/{name}"),
        };
        if path.is_dir() {
            walk(&path, &relative, out)?;
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            out.push((relative, text));
        }
    }
    Ok(())
}

/// Escapes text the way `html/template` does in a page or an attribute.
///
/// The set is small and fixed: the five that would end an attribute or a tag,
/// and `+`, which Go escapes so that a query string survives an address bar.
pub(crate) fn escaped(text: &str) -> String {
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
