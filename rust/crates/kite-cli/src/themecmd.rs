//! Saying what themes a site can choose, and whether the one it named draws.
//!
//! `kite theme list` answers a question about a project rather than about a
//! theme: which names `theme.name` could hold, and which one it holds now. A
//! theme that cannot be drawn is listed with the reason, because a theme that
//! has quietly vanished from a list is harder to fix than one that says what is
//! wrong with it.
//!
//! What "cannot be drawn" means here is this build's answer and not the Go
//! side's. The two draw with different engines from different directories (see
//! `render::theme`), so a theme the Go side could use is one this build says it
//! cannot, in as many words. Listing it as usable and then failing at build time
//! would move the same sentence to a worse place.

use std::path::Path;

use anyhow::Context;
use kite_site::yaml::{Doc, Value};
use serde::Serialize;

use crate::render::theme::Theme;
use crate::theme;

/// One theme a site could choose, as the list reports it.
///
/// The field names are the Go side's, because this is the shape its `--json`
/// prints and a script that reads one build's list should read the other's.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(rename = "builtin")]
    pub builtin: bool,
    pub active: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// A theme a project could use, and whether it can actually be drawn.
pub struct Installed {
    pub name: String,
    pub builtin: bool,
    /// What the theme says it is, even when it cannot be drawn: a title and a
    /// version are how a person recognises the directory they are looking at.
    pub manifest: Option<theme::Manifest>,
    pub problem: String,
}

/// Lists the themes a project can choose from: the one built into Kite, then
/// each directory of `themes/` in name order.
///
/// The built-in theme is always listed and never fails: it is in the binary, so
/// there is nothing on disk for it to disagree with.
pub fn themes(root: &Path) -> Vec<Installed> {
    let mut out = vec![installed(theme::BUILTIN, true, root)];
    let Ok(entries) = std::fs::read_dir(root.join(theme::DIR)) else {
        return out;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_str()?.to_owned();
            // A symbolic link to a theme kept elsewhere is followed, so the test
            // is what the link points at rather than what the link is.
            let is_dir = std::fs::metadata(&path)
                .map(|meta| meta.is_dir())
                .unwrap_or(false);
            (is_dir && !name.starts_with('.')).then_some(name)
        })
        .collect();
    names.sort();

    for name in names {
        let mut one = installed(&name, false, root);
        // `default` always means the built-in theme, whatever a directory called
        // that holds: a theme filed under a name nothing can choose is a theme
        // nobody will ever see, and saying so is the only way to notice.
        if name == theme::BUILTIN {
            one.manifest = None;
            one.problem = "the name default always chooses the theme built into Kite, so this \
                           directory is never used; rename it to choose it"
                .to_owned();
        } else if !valid_dir_name(&name) {
            one.manifest = None;
            one.problem =
                "a theme's directory name may hold only letters, digits, dots, - and _".to_owned();
        }
        out.push(one);
    }
    out
}

/// Reads one theme far enough to say whether it can be drawn.
///
/// The manifest is read on its own first, because a theme with a typo in one
/// template is still a theme with a name: reporting the name lets a person see
/// which directory the complaint is about.
fn installed(name: &str, builtin: bool, root: &Path) -> Installed {
    let mut one = Installed {
        name: name.to_owned(),
        builtin,
        manifest: None,
        problem: String::new(),
    };
    // The built-in theme is read from the binary rather than from a directory,
    // so `theme.name: default` and a site with no `theme:` section both find it.
    let dir = match builtin {
        true => None,
        false => Some(root.join(theme::DIR).join(name)),
    };
    if let Some(dir) = &dir {
        // The manifest is read without being checked, for the title and version.
        if let Ok(text) = std::fs::read_to_string(dir.join(theme::MANIFEST))
            && let Ok(manifest) = theme::parse(&text)
        {
            one.manifest = Some(manifest);
        }
    } else if let Ok(manifest) = theme::open(root, theme::BUILTIN) {
        one.manifest = Some(manifest);
    }

    // Then whether it draws: the whole theme is loaded, which parses every
    // template. That is what a build would do, so this answers the question a
    // build would answer rather than a cheaper one beside it.
    if let Err(err) = Theme::new(root, name, "en") {
        one.problem = format!("{err}");
    }
    one
}

/// A theme's directory name is a name, not a path: it is chosen by being spelled
/// after `theme.name`, so it may not hold a separator or a step off the path.
fn valid_dir_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
        && !name.starts_with('.')
}

/// Reports the list for the project this directory is inside of.
pub fn run_list(json: bool) -> anyhow::Result<std::process::ExitCode> {
    let root = crate::project::open_root()?;
    let config = kite_site::config::load(&root)?;
    Ok(list(&root, &config.theme.name, json))
}

/// Answers the list as data: one row per theme a project could choose.
fn list_rows(root: &Path, active: &str) -> Vec<Row> {
    themes(root)
        .into_iter()
        .map(|one| {
            let (title, version) = match &one.manifest {
                Some(manifest) => (manifest.title.clone(), manifest.version.clone()),
                None => (String::new(), String::new()),
            };
            Row {
                // A directory named after the built-in theme is listed with its
                // reason, but it is not the theme the site draws with: the name
                // means the one in the binary, whatever the directory holds.
                active: one.name == active && (one.builtin || one.name != theme::BUILTIN),
                name: one.name,
                title,
                version,
                builtin: one.builtin,
                problem: one.problem,
            }
        })
        .collect()
}

/// Reports the list, as a table or as JSON.
pub fn list(root: &Path, active: &str, json: bool) -> std::process::ExitCode {
    let rows = list_rows(root, active);

    if json {
        // Two spaces and a trailing newline, which is what the Go side's encoder
        // writes: a script that reads one build's list reads the other's.
        match serde_json::to_string_pretty(&rows) {
            Ok(text) => println!("{text}"),
            Err(err) => {
                eprintln!("kite: cannot write the list: {err}");
                return std::process::ExitCode::FAILURE;
            }
        }
        return std::process::ExitCode::SUCCESS;
    }

    for row in &rows {
        let mark = match row.active {
            true => "*",
            false => " ",
        };
        let title = match row.builtin {
            true => format!("{} (built in)", row.title),
            false => row.title.clone(),
        };
        println!(
            "{mark}  {:<20} {:<10} {}",
            row.name,
            row.version,
            title.trim()
        );
        if !row.problem.is_empty() {
            println!("     {}", row.problem);
        }
    }
    std::process::ExitCode::SUCCESS
}

/// Sets `theme.name` to a theme that is installed and can be drawn.
///
/// The message for each way this can fail is a sentence rather than a
/// traceback, because a theme that is installed but un draw able is the case a
/// person is least able to guess their way out of.
pub fn run_use(name: &str) -> anyhow::Result<std::process::ExitCode> {
    let root = crate::project::open_root()?;
    let config = kite_site::config::load(&root)?;
    let one = themes(&root)
        .into_iter()
        .find(|one| one.name == name)
        .with_context(|| {
            format!("theme {name} is not installed; 'kite theme list' shows the ones that are")
        })?;
    if !one.problem.is_empty() {
        anyhow::bail!("theme {name} cannot be used: {}", one.problem);
    }
    // The same test `theme list` puts a `*` beside, so the two commands cannot
    // disagree about which theme a site is built with.
    if one.name == config.theme.name && (one.builtin || one.name != theme::BUILTIN) {
        println!("{name} is in use already");
        return Ok(std::process::ExitCode::SUCCESS);
    }
    set_theme_name(&root, name)?;
    println!("the site is built with {name} now");
    Ok(std::process::ExitCode::SUCCESS)
}

/// Deletes a theme's directory, provided it is not the one in use.
///
/// The settings under `theme.settings` stay: every theme shares that section,
/// so switching back finds them where they were.
pub fn run_remove(name: &str) -> anyhow::Result<std::process::ExitCode> {
    let root = crate::project::open_root()?;
    let config = kite_site::config::load(&root)?;
    let one = themes(&root)
        .into_iter()
        .find(|one| one.name == name)
        .with_context(|| format!("theme {name} is not installed"))?;
    if one.builtin {
        anyhow::bail!("the theme built into Kite cannot be removed");
    }
    if one.name == config.theme.name && (one.builtin || one.name != theme::BUILTIN) {
        anyhow::bail!("theme {name} is in use; run 'kite theme use default' or another first");
    }
    let dir = root.join(theme::DIR).join(name);
    std::fs::remove_dir_all(&dir)
        .map_err(|err| anyhow::anyhow!("file store: remove {}: {err}", dir.display()))?;
    // The directory is named the way the site names it -- `themes/paper`, not the
    // absolute path it happens to be at here -- because a path from this machine
    // is not something a person can act on anywhere else.
    println!(
        "removed {}; the settings under theme.settings stay in {}",
        std::path::Path::new(theme::DIR).join(name).display(),
        kite_site::config::NAME
    );
    Ok(std::process::ExitCode::SUCCESS)
}

/// Writes `theme.name` into the configuration, leaving every other line alone.
fn set_theme_name(root: &Path, name: &str) -> anyhow::Result<()> {
    let file = root.join(kite_site::config::NAME);
    let current = std::fs::read(&file)
        .map_err(|err| anyhow::anyhow!("file store: read {}: {err}", kite_site::config::NAME))?;
    let mut doc = Doc::parse(&current)
        .map_err(|err| anyhow::anyhow!("file store: {}: {err}", kite_site::config::NAME))?;
    doc.set_nested(&["theme"], "name", &Value::Text(name.to_owned()));
    if !doc.dirty() {
        // The name was already written there. Rewriting the file would only
        // give it a new revision, and a revision is not an edit.
        return Ok(());
    }
    crate::settings::write_atomically(root, kite_site::config::NAME, &doc.bytes())
        .map_err(|err| anyhow::anyhow!("file store: write {}: {err}", kite_site::config::NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project directory holding whatever a case needs.
    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kite-themecmd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes the directory");
        dir
    }

    /// Puts a theme on disk: the templates of the built-in one, which are the
    /// ones this build can draw, under a name of the case's choosing.
    fn install(root: &std::path::Path, name: &str) {
        let dir = root.join(theme::DIR).join(name);
        std::fs::create_dir_all(&dir).expect("makes the theme");
        for (file, text) in crate::render::theme::FILES {
            let path = dir.join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("makes the directory");
            }
            std::fs::write(path, text).expect("writes the template");
        }
        // The manifest is the Go side's own: it is read by both, so a theme is
        // described the same way whichever side is looking at it.
        std::fs::write(dir.join(theme::MANIFEST), theme::DEFAULT).expect("writes the manifest");
    }

    fn rows(root: &std::path::Path, active: &str) -> Vec<Row> {
        list_rows(root, active)
    }

    #[test]
    fn a_site_that_names_nothing_lists_the_built_in_theme_as_active() {
        let root = scratch("builtin");
        // A site with no `theme:` section is configured with the built-in
        // theme's own name, so `default` is what it draws with.
        let list = rows(&root, theme::BUILTIN);
        assert_eq!(
            list.len(),
            1,
            "a site with no themes/ has only the built-in one"
        );
        assert_eq!(list[0].name, theme::BUILTIN);
        assert!(list[0].builtin);
        assert!(list[0].active);
        assert!(
            list[0].problem.is_empty(),
            "the built-in theme cannot fail: it is in the binary"
        );
    }

    #[test]
    fn a_theme_is_active_when_it_is_the_one_named() {
        let root = scratch("active");
        install(&root, "paper");
        let rows = rows(&root, "paper");
        let names: Vec<&str> = rows.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(
            names,
            vec![theme::BUILTIN, "paper"],
            "name order, built-in first"
        );
        let paper = rows
            .iter()
            .find(|one| one.name == "paper")
            .expect("is listed");
        assert!(
            paper.problem.is_empty(),
            "a theme made of this build's own templates is one it can draw"
        );
        assert!(paper.active, "the site names it");
        assert!(
            !rows[0].active,
            "the built-in theme is not what the site draws with"
        );
    }

    #[test]
    fn a_name_that_holds_nothing_usable_is_listed_with_its_reason() {
        let root = scratch("broken");
        // Three ways to be unusable, and each has to say which one it is: a
        // directory that is not named like a name, a directory named after the
        // built-in theme, and a directory that is not a theme at all.
        std::fs::create_dir_all(root.join(theme::DIR).join("bad.name!")).expect("makes it");
        std::fs::create_dir_all(root.join(theme::DIR).join(theme::BUILTIN)).expect("makes it");
        std::fs::create_dir_all(root.join(theme::DIR).join("empty")).expect("makes it");

        let rows = rows(&root, theme::BUILTIN);
        let problem = |name: &str| {
            // A directory named after the built-in theme is the second row with
            // that name: the first one is the theme in the binary.
            rows.iter()
                .filter(|one| one.name == name && !one.builtin)
                .map(|one| one.problem.clone())
                .next()
                .unwrap_or_default()
        };
        assert_eq!(
            problem("bad.name!"),
            "a theme's directory name may hold only letters, digits, dots, - and _"
        );
        assert_eq!(
            problem(theme::BUILTIN),
            "the name default always chooses the theme built into Kite, so this directory is \
             never used; rename it to choose it"
        );
        assert_eq!(
            problem("empty"),
            "theme: read theme.yaml: open theme.yaml: The system cannot find the file specified."
        );
    }

    #[test]
    fn a_theme_written_for_go_is_listed_as_one_this_build_cannot_draw() {
        let root = scratch("go-theme");
        let dir = root.join(theme::DIR).join("legacy");
        std::fs::create_dir_all(dir.join("layouts")).expect("makes the directory");
        std::fs::write(dir.join(theme::MANIFEST), theme::DEFAULT).expect("writes the manifest");
        let rows = rows(&root, "");
        let legacy = rows
            .iter()
            .find(|one| one.name == "legacy")
            .expect("is listed, so that the reason can be read");
        assert!(
            legacy.problem.contains("Go's templates"),
            "a theme this build cannot draw says so, rather than failing later: {}",
            legacy.problem
        );
    }

    #[test]
    fn a_file_under_themes_is_not_a_theme() {
        // A stray file under themes/ is somebody's note, not a theme: listing it
        // would answer a question nobody asked with a complaint.
        let root = scratch("file");
        std::fs::create_dir_all(root.join(theme::DIR)).expect("makes it");
        std::fs::write(root.join(theme::DIR).join("notes.txt"), "hello").expect("writes it");
        let names: Vec<String> = rows(&root, "").into_iter().map(|one| one.name).collect();
        assert_eq!(names, vec![theme::BUILTIN.to_owned()]);
    }

    #[test]
    fn naming_a_theme_leaves_the_rest_of_the_configuration_alone() {
        // `theme use` is a write to a file a person also edits by hand, so the
        // lines it does not touch have to come back exactly as they were.
        let root = scratch("set-name");
        let before =
            "site:\n  title: A Site\n  language: en\nbuild:\n  pageSize: 3\ntheme:\n  name: old\n";
        std::fs::write(root.join(kite_site::config::NAME), before).expect("writes it");
        set_theme_name(&root, "paper").expect("writes the name");
        let after = std::fs::read_to_string(root.join(kite_site::config::NAME)).expect("reads it");
        assert_eq!(
            after,
            "site:\n  title: A Site\n  language: en\nbuild:\n  pageSize: 3\ntheme:\n  name: paper\n"
        );
    }

    #[test]
    fn naming_the_theme_it_already_names_does_not_rewrite_the_file() {
        // A save that changes nothing would give the file a new revision, and a
        // revision is what a studio form is holding: rewriting it would make a
        // form go stale over a command that changed nothing.
        let root = scratch("same-name");
        let before = "theme:\n  name: paper\n";
        std::fs::write(root.join(kite_site::config::NAME), before).expect("writes it");
        let was = std::fs::metadata(root.join(kite_site::config::NAME))
            .expect("reads it")
            .modified()
            .expect("has a time");
        set_theme_name(&root, "paper").expect("says nothing");
        let now = std::fs::metadata(root.join(kite_site::config::NAME))
            .expect("reads it")
            .modified()
            .expect("has a time");
        assert_eq!(was, now, "the file was not written again");
    }
}
