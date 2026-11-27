//! `kite theme` and `kite plugin`: the packages a site is built with.
//!
//! A theme is the markup a site's pages are drawn from; a plugin adds to them.
//! Both are a directory of files with a descriptor at its top, both travel as a
//! zip archive, and both are installed into a site by writing files. That is
//! why they share a command here rather than being two: the only thing that
//! differs is the descriptor's name and which files are part of the package.
//!
//! What a package is made of is the same rule on both sides:
//!
//! * the descriptor, and the file beside it that is the package's own body --
//!   a theme's screenshot, a plugin's wasm;
//! * every file in the folders that are part of it;
//! * and the license and readme beside the descriptor, whatever they are
//!   called, because a release that carries code carries what it is licensed
//!   under with it.
//!
//! Anything a computer adds on its own is left out, and anything that is not a
//! plain file is refused: an archive is unpacked by somebody else's machine, and
//! a symlink in one is a link that machine did not agree to.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};

/// Which kind of package a command is working on.
///
/// The difference between the two is four constants and two folders, and it is
/// held in one value rather than passed as four arguments to every function.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    /// What a message calls it: "theme" or "plugin".
    pub name: &'static str,
    /// The descriptor at the top of the package.
    pub manifest: &'static str,
    /// The folders whose files are part of it.
    pub dirs: &'static [&'static str],
}

pub const THEME: Kind = Kind {
    name: "theme",
    manifest: crate::theme::MANIFEST,
    dirs: &["layouts", "static", "assets", "i18n"],
};

pub const PLUGIN: Kind = Kind {
    name: "plugin",
    manifest: crate::plugin::MANIFEST,
    dirs: &["assets", "i18n"],
};

/// The theme contract this build implements.
const THEME_API_VERSION: &str = "kite/v1";

/// The module a plugin's build hooks are exported from.
const WASM: &str = "plugin.wasm";

/// Where a plugin publishes the files it carries with a site.
const ASSETS: &str = "assets";

#[derive(Debug, Subcommand)]
pub enum ThemeCmd {
    /// Start a theme in a new directory
    New(New),

    /// Pack a theme as the zip archive a release carries
    Pack(Pack),

    /// List the themes a site can use and which one it uses
    List,

    /// Build the site with an installed theme
    Use(ThemeName),

    /// Delete an installed theme that is not in use
    Remove(ThemeName),
}

/// A command that names one theme.
#[derive(Debug, Args)]
pub struct ThemeName {
    /// The name of the theme, as it is spelled in themes/
    pub name: String,
}

#[derive(Debug, Subcommand)]
pub enum PluginCmd {
    /// Start a plugin in a new directory
    New(New),

    /// Pack a plugin as the zip archive a release carries
    Pack(Pack),

    /// List the plugins in plugins/ and which are enabled
    List,

    /// Run a plugin, after the ones already enabled
    Enable(ThemeName),

    /// Stop running a plugin
    Disable(ThemeName),
}

#[derive(Debug, Args)]
pub struct New {
    /// the name of the theme, or the id of the plugin
    name: String,
}

#[derive(Debug, Args)]
pub struct Pack {
    /// the directory to pack, or the one this runs in
    dir: Option<String>,

    /// where to write the archive (default dist/<name>-<version>.zip in dir)
    #[arg(short = 'o', long)]
    output: Option<String>,
}

/// What packing a package reports, in the order the Go side's JSON has it.
#[derive(Debug, serde::Serialize)]
struct Packed {
    name: String,
    version: String,
    path: String,
    files: usize,
    size: usize,
    sha256: String,
}

pub fn run_theme(cmd: ThemeCmd, json: bool) -> std::process::ExitCode {
    match cmd {
        ThemeCmd::New(one) => new(THEME, &one, json),
        ThemeCmd::Pack(one) => pack(THEME, &one, json),
        ThemeCmd::List => match crate::themecmd::run_list(json) {
            Ok(code) => code,
            Err(err) => fail(format!("{err:#}")),
        },
        ThemeCmd::Use(one) => match crate::themecmd::run_use(&one.name) {
            Ok(code) => code,
            Err(err) => fail(format!("{err:#}")),
        },
        ThemeCmd::Remove(one) => match crate::themecmd::run_remove(&one.name) {
            Ok(code) => code,
            Err(err) => fail(format!("{err:#}")),
        },
    }
}

pub fn run_plugin(cmd: PluginCmd, json: bool) -> std::process::ExitCode {
    match cmd {
        PluginCmd::New(one) => new(PLUGIN, &one, json),
        PluginCmd::Pack(one) => pack(PLUGIN, &one, json),
        PluginCmd::List => match crate::plugincmd::run_list(json) {
            Ok(code) => code,
            Err(err) => fail(format!("{err:#}")),
        },
        PluginCmd::Enable(one) => match crate::plugincmd::run_switch(&one.name, true) {
            Ok(code) => code,
            Err(err) => fail(format!("{err:#}")),
        },
        PluginCmd::Disable(one) => match crate::plugincmd::run_switch(&one.name, false) {
            Ok(code) => code,
            Err(err) => fail(format!("{err:#}")),
        },
    }
}

fn fail(err: impl std::fmt::Display) -> std::process::ExitCode {
    eprintln!("kite: {err}");
    std::process::ExitCode::FAILURE
}

/// Starts a package in a new directory: the descriptor, and one of whatever it
/// exists to add.
///
/// The starter is not empty, because a file that has to be edited before it can
/// be used is a file somebody has to know the shape of. Every package starts
/// with one working piece of the thing it is, so that `pack` on it succeeds and
/// an install of what it packed draws something.
fn new(kind: Kind, cmd: &New, _json: bool) -> std::process::ExitCode {
    let name = cmd.name.as_str();
    match kind.name {
        "theme" => {
            if name == crate::theme::BUILTIN {
                return fail(format!(
                    "the name {name} belongs to the theme built into Kite"
                ));
            }
            if !valid_theme_name(name) {
                return fail(format!(
                    "{name:?} cannot name a theme: use letters, digits, dots, - and _"
                ));
            }
        }
        _ => {
            if !crate::kind::valid_plugin_id(name) {
                return fail(format!(
                    "{name:?} is not a plugin id: use lowercase words joined by -"
                ));
            }
        }
    }
    let here = PathBuf::from(name);
    if here.exists() {
        return fail(format!("{name} already exists"));
    }

    let files = match kind.name {
        "theme" => theme_starter(name),
        _ => plugin_starter(name),
    };
    for (file, body) in &files {
        let path = here.join(file);
        if let Some(parent) = path.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            return fail(err);
        }
        if let Err(err) = std::fs::write(&path, body) {
            return fail(err);
        }
    }
    // The order the files are written in is the map's, which is sorted: a
    // starter that writes the same bytes in the same order twice is one whose
    // diff is readable.
    println!("created {name}\n");
    match kind.name {
        "theme" => {
            println!("Next:");
            println!(
                "  edit {} and the templates in {}",
                here.join(crate::theme::MANIFEST).display(),
                here.join("layouts").display()
            );
            println!("  kite theme verify {name}");
            println!("  kite theme add {name}   (in a site)");
        }
        _ => {
            println!("Next:");
            println!("  edit {}", here.join(crate::plugin::MANIFEST).display());
            println!("  kite plugin verify {name}");
            println!("  kite plugin add {name}   (in a site)");
        }
    }
    std::process::ExitCode::SUCCESS
}

/// Packs a package as the archive a release carries, checking it the way an
/// install checks what it is given.
///
/// The check is the part that matters: an archive is written once by whoever
/// made the package and unpacked on machines they will never see, so the moment
/// to find out that it does not load is here, where it can still be fixed.
fn pack(kind: Kind, cmd: &Pack, json: bool) -> std::process::ExitCode {
    let dir = PathBuf::from(cmd.dir.as_deref().unwrap_or("."));
    let (name, version, names) = match read_manifest(kind, &dir) {
        Ok(one) => one,
        Err(err) => return fail(err),
    };
    let files = match package_files(&dir, &names, kind) {
        Ok(files) => files,
        Err(err) => return fail(err),
    };
    let archive = match crate::archive::pack(&name, &files) {
        Ok(bytes) => bytes,
        Err(err) => return fail(err),
    };
    // Read back what was just written, by the same reader an install uses, and
    // load it: a package that packs but does not load is worse than one that
    // refuses to pack, because the first is found by an author and the second
    // by the person who made it.
    match crate::archive::unpack(&archive, kind.name, kind.manifest, u64::MAX, usize::MAX) {
        Ok(unpacked) => {
            if let Err(err) = load(kind, &unpacked) {
                return fail(format!("the packed {} does not load: {err}", kind.name));
            }
        }
        Err(problem) => return fail(problem),
    }

    let output = match &cmd.output {
        Some(path) => PathBuf::from(path),
        None => dir.join("dist").join(format!("{name}-{version}.zip")),
    };
    if let Some(parent) = output.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        return fail(err);
    }
    if let Err(err) = std::fs::write(&output, &archive) {
        return fail(err);
    }

    let report = Packed {
        name: name.clone(),
        version: version.clone(),
        path: output.display().to_string(),
        files: files.len(),
        size: archive.len(),
        sha256: crate::apps::client::sum(&archive),
    };
    if json {
        match serde_json::to_string(&report) {
            Ok(text) => println!("{text}"),
            Err(err) => return fail(err),
        }
        return std::process::ExitCode::SUCCESS;
    }
    println!(
        "packed {name} {version} in {}: {} files, {} bytes",
        report.path, report.files, report.size
    );
    println!("sha256 {}", report.sha256);
    std::process::ExitCode::SUCCESS
}

/// Reads the descriptor of whatever is being packed, and the names of the files
/// beside it that go into the package whatever they are called.
///
/// A version has to be there: an archive is a release, and a release nobody can
/// ask for by version is one an index cannot list.
fn read_manifest(kind: Kind, dir: &Path) -> Result<(String, String, Vec<String>), String> {
    let text = std::fs::read_to_string(dir.join(kind.manifest))
        .map_err(|err| format!("{}: {err}", dir.join(kind.manifest).display()))?;
    let mut names = vec![kind.manifest.to_owned()];
    match kind.name {
        "theme" => {
            let manifest = crate::theme::parse(&text)?;
            if manifest.version.trim().is_empty() {
                return Err(format!(
                    "theme {}: give it a version in {} before packing it",
                    manifest.name, kind.manifest
                ));
            }
            // The screenshot is part of the package when it is there, under
            // whatever name the descriptor gave it.
            if !manifest.screenshot.is_empty() && dir.join(&manifest.screenshot).is_file() {
                names.push(manifest.screenshot.clone());
            }
            Ok((manifest.name, manifest.version, names))
        }
        _ => {
            let manifest = crate::plugin::check(&text)?;
            if manifest.version.trim().is_empty() {
                return Err(format!(
                    "plugin {}: give it a version in {} before packing it",
                    manifest.id, kind.manifest
                ));
            }
            // A plugin's body is its wasm, when it has one: a plugin that only
            // injects is a plugin with no wasm, and is not missing anything.
            if dir.join(WASM).is_file() {
                names.push(WASM.to_owned());
            }
            Ok((manifest.id, manifest.version, names))
        }
    }
}

/// Reads what a package is made of: the named files, every file in the folders
/// that are part of it, and the license and readme beside the descriptor.
///
/// Hidden files are left out, and anything but a plain file is refused, as an
/// install refuses it.
fn package_files(
    dir: &Path,
    names: &[String],
    kind: Kind,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    let mut total = 0u64;

    // The license and readme are part of the package whatever they are called:
    // a release carries what it is licensed under, and the file that says how
    // to use it.
    let mut names = names.to_vec();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if beside_the_manifest(&name) {
                names.push(name);
            }
        }
    }
    // Sorted, so that the same folder packs to the same bytes: the order the
    // file system hands out entries in is not part of the package.
    names.sort();
    names.dedup();

    let mut add = |rel: &str| -> Result<(), String> {
        let data = std::fs::read(dir.join(rel)).map_err(|err| format!("{rel}: {err}"))?;
        total += data.len() as u64;
        files.insert(rel.to_owned(), data);
        Ok(())
    };
    for name in &names {
        add(name)?;
    }

    for sub in kind.dirs {
        let root = dir.join(sub);
        let meta = match std::fs::metadata(&root) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(format!("{}: {err}", root.display())),
        };
        if !meta.is_dir() {
            return Err(format!("{} is not a folder", root.display()));
        }
        walk(&root, dir, true, &mut add)?;
    }
    Ok(files)
}

/// Adds every file under `root` to a package, relative to `base`.
///
/// A folder whose name starts with a dot is left out whole, and a file whose
/// name does: what a computer adds on its own is not what a package is made of.
fn walk(
    root: &Path,
    base: &Path,
    top: bool,
    add: &mut impl FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(root).map_err(|err| format!("{}: {err}", root.display()))?;
    let mut children = Vec::new();
    for entry in entries.flatten() {
        children.push(entry.path());
    }
    // Sorted for the same reason the names above are: the walk's order is the
    // archive's order, and a file system's is not a decision anybody made.
    children.sort();
    for path in children {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path).map_err(|err| format!("{name}: {err}"))?;
        if meta.is_dir() {
            walk(&path, base, false, add)?;
            continue;
        }
        if !meta.is_file() {
            // A symlink is not a plain file, and an archive of one would be
            // unpacked into a link the unpacking machine did not agree to.
            return Err(format!(
                "{} is not a plain file, and an install would refuse it",
                path.display()
            ));
        }
        let rel = path.strip_prefix(base).unwrap_or(&path);
        let rel = rel.to_string_lossy().replace('\\', "/");
        add(&rel)?;
    }
    let _ = top;
    Ok(())
}

/// Whether a file beside the descriptor is one a package carries whatever it is
/// called: its license, its notices, or its readme.
fn beside_the_manifest(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "license" | "licence" | "copying" | "notice" | "readme"
    )
}

/// Loads what a package is made of, the way an install loads it.
///
/// This is the check `pack` runs on its own output: an archive that was written
/// from files that do not load is an archive nobody can install.
fn load(kind: Kind, files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let manifest = files
        .get(kind.manifest)
        .ok_or_else(|| format!("the archive has no {}", kind.manifest))?;
    let text = String::from_utf8_lossy(manifest);
    match kind.name {
        "theme" => {
            crate::theme::parse(&text)?;
            Ok(())
        }
        _ => {
            crate::plugin::check(&text)?;
            Ok(())
        }
    }
}

/// A theme's name is one directory, and is spelled the way a directory on the
/// site's own machine can be: no separators, no step off it, and nothing a file
/// system would not make.
fn valid_theme_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !name.starts_with('.')
}

/// The theme a new one starts from: every kind of page, the site's main menu,
/// its words in a language pack, and light and dark by the `data-theme`
/// convention.
fn theme_starter(name: &str) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    files.insert(
        crate::theme::MANIFEST.to_owned(),
        format!(
            "name: {name}\ntitle: {name}\nversion: 0.1.0\napiVersion: {THEME_API_VERSION}\n\
             description: What this theme is for.\n\n\
             menus:\n  - name: main\n    label: Header\n    \
             description: The links across the top of every page.\n\n\
             settings:\n  - key: accent\n    type: color\n    \
             label: Accent color\n    default: \"#2f6fdb\"\n"
        ),
    );
    files.insert("layouts/baseof.html".to_owned(), THEME_BASE.to_owned());
    files.insert("layouts/list.html".to_owned(), THEME_LIST.to_owned());
    files.insert("layouts/single.html".to_owned(), THEME_SINGLE.to_owned());
    files.insert(
        "layouts/taxonomy.html".to_owned(),
        THEME_TAXONOMY.to_owned(),
    );
    files.insert("layouts/404.html".to_owned(), THEME_NOT_FOUND.to_owned());
    files.insert("i18n/en.yaml".to_owned(), THEME_WORDS.to_owned());
    files.insert("static/style.css".to_owned(), THEME_STYLE.to_owned());
    files
}

/// The plugin a new one starts from: one stylesheet on every page and one line
/// under every post, with a setting to say it.
fn plugin_starter(id: &str) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    files.insert(
        crate::plugin::MANIFEST.to_owned(),
        format!(
            "id: {id}\nname: {id}\nversion: 0.1.0\napiVersion: {}\n\
             description: What this plugin adds to a site.\n\n\
             inject:\n  - at: head\n    \
             html: <link rel=\"stylesheet\" href=\"{{{{ asset \"{id}.css\" }}}}\">\n  \
             - at: body\n    pages: [single]\n    kinds: [post]\n    \
             html: <p class=\"{id}\">{{{{ .Settings.message }}}}</p>\n\n\
             settings:\n  - key: message\n    type: string\n    \
             label: Message\n    default: Thanks for reading.\n",
            crate::plugin::API_VERSION
        ),
    );
    files.insert(
        format!("{ASSETS}/{id}.css"),
        format!(".{id} {{ font-style: italic; }}\n"),
    );
    files
}

const THEME_BASE: &str = r##"<!DOCTYPE html>
<html lang="{{ .Site.Language }}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{{ with .Page }}{{ with .Title }}{{ . }} · {{ end }}{{ end }}{{ .Site.Title }}</title>
  {{- with .Site.Description }}
  <meta name="description" content="{{ . }}">
  {{- end }}
  <link rel="stylesheet" href="{{ url.Rel "style.css" }}">
  <link rel="alternate" type="application/rss+xml" title="{{ .Site.Title }}" href="{{ url.Rel "rss.xml" }}">
  <style>:root { --accent: {{ default "#2f6fdb" .Site.ThemeSettings.accent }}; }</style>
  {{ .Site.HeadHTML }}
</head>
<body>
  <header>
    <a class="site" href="{{ url.For "home" }}">{{ .Site.Title }}</a>
    <nav>
      {{- $here := "" }}{{ with .Page }}{{ $here = .RelPermalink }}{{ end }}
      {{- range $item := .Site.Menus.main }}{{ with $item.URL }}
      <a href="{{ . }}"{{ if eq . $here }} aria-current="page"{{ end }}>{{ $item.Name }}</a>
      {{- end }}{{ else }}
      <a href="{{ url.For "list" "post" }}">{{ T "posts" }}</a>
      {{- end }}
    </nav>
  </header>
  <main>{{ block "main" . }}{{ end }}</main>
  <footer>{{ .Site.Title }}</footer>
  {{ .Site.FooterHTML }}
</body>
</html>
"##;

const THEME_LIST: &str = r#"{{ define "main" }}
  {{- with .Page }}{{ with .Title }}<h1>{{ . }}</h1>{{ end }}{{ end }}
  <ul class="posts">
    {{- range .Pages }}
    <li>
      <a href="{{ .RelPermalink }}">{{ .Title }}</a>
      {{- if not (time.IsZero .PublishDate) }}
      <time datetime="{{ time.Format "2006-01-02" .PublishDate }}">{{ time.Format "2006-01-02" .PublishDate }}</time>
      {{- end }}
    </li>
    {{- else }}
    <li>{{ T "empty" }}</li>
    {{- end }}
  </ul>
  {{- with .Paginator }}{{ if gt .TotalPages 1 }}
  <nav class="pages">
    {{ if .HasPrev }}<a rel="prev" href="{{ .PrevURL }}">{{ T "newer" }}</a>{{ end }}
    <span>{{ .PageNumber }} / {{ .TotalPages }}</span>
    {{ if .HasNext }}<a rel="next" href="{{ .NextURL }}">{{ T "older" }}</a>{{ end }}
  </nav>
  {{- end }}{{ end }}
{{ end }}
"#;

const THEME_SINGLE: &str = r#"{{ define "main" }}
  {{- with .Page }}
  <article>
    <h1>{{ .Title }}</h1>
    {{- if not (time.IsZero .PublishDate) }}
    <p class="meta"><time datetime="{{ time.Format "2006-01-02" .PublishDate }}">{{ time.Format "January 2, 2006" .PublishDate }}</time></p>
    {{- end }}
    {{ .Content }}
    {{- with .Terms "tags" }}
    <p class="meta">{{ range . }}<a href="{{ .RelPermalink }}">#{{ .Name }}</a> {{ end }}</p>
    {{- end }}
  </article>
  {{- end }}
{{ end }}
"#;

const THEME_TAXONOMY: &str = r#"{{ define "main" }}
  {{- with .Page }}{{ with .Title }}<h1>{{ . }}</h1>{{ end }}{{ end }}
  <ul class="posts">
    {{- range .Terms }}
    <li><a href="{{ .RelPermalink }}">{{ .Name }}</a> <span>{{ .Count }}</span></li>
    {{- end }}
  </ul>
{{ end }}
"#;

const THEME_NOT_FOUND: &str = r#"{{ define "main" }}
  <h1>{{ T "not_found" }}</h1>
  <p><a href="{{ url.For "home" }}">{{ T "home" }}</a></p>
{{ end }}
"#;

const THEME_WORDS: &str = r#"# The words the theme's pages say, read with T. A pack of another
# language, as zh-CN.yaml, says them in that language.
posts: Posts
empty: Nothing here yet.
newer: Newer
older: Older
not_found: Page not found
home: Back to the home page
"#;

const THEME_STYLE: &str = r#":root {
  color-scheme: light dark;
  --ink: #1d1d1f;
  --paper: #ffffff;
  --muted: #6e6e73;
}

/* The page follows the reader's system, and a page that sets data-theme on
   <html> to light or dark chooses for itself. */
@media (prefers-color-scheme: dark) {
  :root:not([data-theme="light"]) { --ink: #f5f5f7; --paper: #161617; --muted: #a1a1a6; }
}
:root[data-theme="dark"] { --ink: #f5f5f7; --paper: #161617; --muted: #a1a1a6; }

body {
  margin: 0 auto;
  max-width: 42rem;
  padding: 2rem 1rem;
  font: 17px/1.7 system-ui, sans-serif;
  color: var(--ink);
  background: var(--paper);
}
a { color: var(--accent); }
header { display: flex; flex-wrap: wrap; gap: 1.5rem; align-items: baseline; margin-bottom: 3rem; }
header .site { color: inherit; font-weight: 700; text-decoration: none; }
nav { display: flex; flex-wrap: wrap; gap: 1rem; }
nav a[aria-current] { font-weight: 600; text-decoration: none; }
.posts { list-style: none; padding: 0; }
.posts li { display: flex; justify-content: space-between; gap: 1rem; padding: .3rem 0; }
time, .meta, .posts span, footer { color: var(--muted); font-size: .9em; }
img { max-width: 100%; height: auto; }
footer { margin-top: 4rem; }
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_theme_is_a_theme_that_loads_and_packs() {
        // The starter is not a sketch: it has to parse as the descriptor of the
        // thing it starts, and be made of files a package may hold.
        let files = theme_starter("paper");
        let manifest = files.get(crate::theme::MANIFEST).expect("has a manifest");
        let parsed = crate::theme::parse(manifest).expect("parses");
        assert_eq!(parsed.name, "paper");
        assert_eq!(parsed.version, "0.1.0");

        // Every template it offers is a file in the package, and a theme's
        // layouts are what say which pages it can draw.
        assert!(files.contains_key("layouts/baseof.html"));
        assert!(files.contains_key("layouts/single.html"));
        assert!(files.contains_key("static/style.css"));
        assert!(files.contains_key("i18n/en.yaml"));
    }

    #[test]
    fn a_new_plugin_is_a_plugin_that_loads() {
        let files = plugin_starter("greet");
        let manifest = files.get(crate::plugin::MANIFEST).expect("has a manifest");
        let parsed = crate::plugin::check(manifest).expect("passes the check an install makes");
        assert_eq!(parsed.id, "greet");
        // A plugin that injects a stylesheet it does not carry is a plugin that
        // draws a broken link on every page.
        assert!(files.contains_key("assets/greet.css"));
    }

    #[test]
    fn a_license_is_part_of_a_package_whatever_it_is_called() {
        for name in ["LICENSE", "LICENSE.md", "licence", "COPYING", "Notice.txt"] {
            assert!(beside_the_manifest(name), "{name} is a license");
        }
        assert!(beside_the_manifest("README.md"));
        assert!(!beside_the_manifest("theme.yaml"));
        assert!(!beside_the_manifest("notes.txt"));
    }
}
