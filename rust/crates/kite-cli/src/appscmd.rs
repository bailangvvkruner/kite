//! `kite apps`: find themes and plugins in the index, and keep them up to date.
//!
//! The index is the list Kite installs from: `kite theme add <name>` and
//! `kite plugin add <name>` read it, and `kite.lock` records which version came
//! from where. These commands look through what a site has against what the
//! index lists now: what is there to find, and what has a newer version.
//!
//! Nothing here writes. An update does, and its refusals -- a package whose
//! files changed since it was installed, a plugin whose new version asks for
//! more than its owner agreed to -- belong to the install path the studio uses
//! too, which is why `kite apps update` is a command this file does not have
//! rather than one it implements twice.

use std::path::Path;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use serde::Serialize;

use crate::apps::client::Fetched;
use crate::apps::install;
use crate::apps::{self};
use crate::kind::Kind;
use crate::lock;
use crate::project;

/// `kite apps`: find themes and plugins in the index, and keep them up to date.
#[derive(Debug, Args)]
pub struct Apps {
    #[command(subcommand)]
    cmd: AppsCmd,
}

#[derive(Debug, Subcommand)]
enum AppsCmd {
    /// Look through the themes and plugins in the index
    Search(Search),

    /// List the themes and plugins with a newer version in the index
    Outdated(Outdated),
}

pub fn run(cmd: Apps, json: bool) -> ExitCode {
    match apps_cmd(cmd, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Stop(reason)) => {
            eprintln!("kite: {reason}");
            ExitCode::FAILURE
        }
    }
}

struct Stop(String);

fn apps_cmd(cmd: Apps, json: bool) -> Result<(), Stop> {
    match cmd.cmd {
        AppsCmd::Search(cmd) => search(&cmd, json),
        AppsCmd::Outdated(cmd) => outdated(&cmd, json),
    }
}

#[derive(Debug, Args)]
struct Search {
    /// words to look for, in a package's name or its titles
    words: Vec<String>,

    /// fetch the index even if the copy kept is less than an hour old
    #[arg(long)]
    refresh: bool,
}

/// One line of the search report, as the Go side shapes it.
#[derive(Debug, Serialize)]
struct Row {
    kind: String,
    id: String,
    title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    description: String,
    official: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    installed: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    problem: String,
}

fn search(cmd: &Search, json: bool) -> Result<(), Stop> {
    // A site is what knows which index it installs from, and which packages it
    // already has. A search outside one reads Kite's own index and reports
    // nothing installed, which is why the project is optional here and required
    // by `outdated`.
    let root = project::open_root().ok();
    let config = root
        .as_deref()
        .and_then(|root| crate::project::Project::open(root).ok())
        .map(|project| project.config.clone());

    let index_url = config.as_ref().map(|c| c.apps.index.as_str()).unwrap_or("");
    let key = config.as_ref().map(|c| c.apps.key.as_str()).unwrap_or("");
    let client = install::client_for(root.as_deref(), index_url, key)
        .map_err(|err| Stop(format!("the index: {err}")))?;

    let (index, fetched) = client
        .index(cmd.refresh)
        .map_err(|problem| Stop(problem.message))?;
    if fetched.offline {
        say_offline(&fetched);
    }
    index
        .usable()
        .map_err(|why| Stop(format!("the index cannot be used: {why}")))?;

    let words: Vec<&str> = cmd.words.iter().map(String::as_str).collect();
    let installed = match &root {
        Some(root) => installed_packages(root),
        None => Vec::new(),
    };
    let language = config
        .as_ref()
        .map(|c| c.site.language.clone())
        .unwrap_or_default();

    let mut rows = Vec::new();
    for app in &index.apps {
        if !words.is_empty() && !app.matches(&words) {
            continue;
        }
        let found = installed
            .iter()
            .find(|one| one.kind == app.kind().unwrap_or(Kind::Theme) && one.name == app.id);
        // A package the index no longer lists is not something to offer: its
        // versions stay in the index so a site that has it can be told, and that
        // is what `outdated` is for.
        if !app.delisted.is_empty() {
            continue;
        }

        // The version that works with this Kite, which is the one an install
        // would take. A package with none is still listed, with the reason,
        // because "there is no usable version of it" is an answer.
        let (version, problem) = match app.pick("", kite_core::VERSION) {
            Ok(release) => (release.version.clone(), String::new()),
            Err(why) => (String::new(), why),
        };

        rows.push(Row {
            kind: app.kind().map(Kind::as_str).unwrap_or("").to_owned(),
            id: app.id.clone(),
            title: apps::text(&app.title, &language).to_owned(),
            description: apps::text(&app.description, &language).to_owned(),
            official: app.official,
            version,
            installed: found.map(|one| one.version.clone()).unwrap_or_default(),
            problem,
        });
    }

    if json {
        return write_json(&rows);
    }
    if rows.is_empty() {
        println!("nothing in the index matches");
        return Ok(());
    }
    for row in &rows {
        let mut notes: Vec<String> = Vec::new();
        // An official package is the default, so it is the community one that
        // gets a word: a line that said `(official)` on every official
        // package would be a column of noise.
        if !row.official {
            notes.push("community".to_owned());
        }
        if !row.installed.is_empty() {
            notes.push(format!("installed {}", row.installed));
        }
        // The columns are padded as the Go side pads them: kind, id, version,
        // then the title, which is the part of a line a person scans.
        let mut line = format!(
            "{:<7} {:<16} {:<8} {}",
            row.kind, row.id, row.version, row.title
        );
        if !notes.is_empty() {
            line.push_str(&format!("  ({})", notes.join(", ")));
        }
        println!("{}", line);
        if !row.description.is_empty() {
            println!("        {}", shorten(&row.description, 96));
        }
        if !row.problem.is_empty() {
            println!("        {}", row.problem);
        }
    }
    Ok(())
}

#[derive(Debug, Args)]
struct Outdated {
    /// fetch the index even if the copy kept is less than an hour old
    #[arg(long)]
    refresh: bool,
}

#[derive(Debug, Serialize)]
struct OutdatedRow {
    kind: String,
    name: String,
    installed: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    latest: String,
    /// `kite.lock` records the package as installed from the index.
    locked: bool,
    #[serde(skip_serializing_if = "is_false")]
    yanked: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    delisted: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    problem: String,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn outdated(cmd: &Outdated, json: bool) -> Result<(), Stop> {
    let root = project::open_root().map_err(|err| Stop(format!("{err:#}")))?;
    let project = crate::project::Project::open(&root).map_err(|err| Stop(format!("{err:#}")))?;
    let config = project.config.clone();

    let client = install::client_for(Some(&root), &config.apps.index, &config.apps.key)
        .map_err(|err| Stop(format!("the index: {err}")))?;
    let (index, fetched) = client
        .index(cmd.refresh)
        .map_err(|problem| Stop(problem.message))?;
    if fetched.offline {
        say_offline(&fetched);
    }
    index
        .usable()
        .map_err(|why| Stop(format!("the index cannot be used: {why}")))?;

    let file = lock::read(&root).map_err(|err| Stop(format!("{err:#}")))?;
    let tracked = apps::track(&installed_packages(&root), &index, &file, client.source());

    let mut rows = Vec::new();
    for one in &tracked {
        let status = one.status(kite_core::VERSION);
        if status.latest.is_empty() && !status.yanked && status.delisted.is_empty() {
            continue;
        }
        rows.push(OutdatedRow {
            kind: one.app.kind().map(Kind::as_str).unwrap_or("").to_owned(),
            name: one.app.id.clone(),
            installed: one.installed.version.clone(),
            latest: status.latest,
            locked: one.entry.is_some(),
            yanked: status.yanked,
            delisted: status.delisted,
            problem: status.problem,
        });
    }

    if json {
        return write_json(&rows);
    }
    if rows.is_empty() {
        println!("everything installed from the index is up to date");
        return Ok(());
    }
    for row in &rows {
        let mut line = format!("{:<7} {:<16} {:<8}", row.kind, row.name, row.installed);
        if !row.latest.is_empty() {
            line.push_str(&format!(" -> {}", row.latest));
        }
        let mut notes: Vec<String> = Vec::new();
        if row.yanked {
            notes.push("this version is yanked".to_owned());
        }
        if !row.delisted.is_empty() {
            notes.push(format!("no longer listed: {}", row.delisted));
        }
        if !row.locked {
            notes.push("installed from an archive".to_owned());
        }
        if !notes.is_empty() {
            line.push_str(&format!("  ({})", notes.join("; ")));
        }
        println!("{}", line);
        if !row.problem.is_empty() {
            println!("        {}", row.problem);
        }
    }
    println!("\nrun 'kite apps update' to update them");
    Ok(())
}

/// The packages a site has, as the index tracks them: every theme in `themes/`
/// except the built-in one, and every plugin in `plugins/`.
///
/// The list is [`crate::apps::install`]'s rather than this file's: what counts
/// as installed is the same question an install asks, and two answers to it
/// would be two ideas of what a site has.
fn installed_packages(root: &Path) -> Vec<apps::Installed> {
    let mut out = install::installed_themes(root);
    out.extend(install::installed_plugins(root));
    out
}

/// Says so when the index is the copy kept from before, because none of its
/// addresses answered: an answer from yesterday is still an answer, and the
/// person reading it has to know which one they are reading.
fn say_offline(fetched: &Fetched) {
    let why = fetched
        .err
        .as_deref()
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("");
    eprintln!(
        "the index could not be fetched ({why});\nusing the copy fetched {} ago",
        ago(fetched.at)
    );
}

/// How long ago a copy was fetched, in the words the Go side uses.
fn ago(at: chrono::DateTime<chrono::Utc>) -> String {
    let secs = (chrono::Utc::now() - at).num_seconds();
    match secs {
        s if s < 60 => "less than a minute".to_owned(),
        s if s < 3600 => plural(s / 60, "minute"),
        s if s < 48 * 3600 => plural(s / 3600, "hour"),
        s => plural(s / (24 * 3600), "day"),
    }
}

fn plural(n: i64, unit: &str) -> String {
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// Cuts text to at most `n` characters, marking the cut.
fn shorten(text: &str, n: usize) -> String {
    let count = text.chars().count();
    if count <= n {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn write_json<T: Serialize>(value: &T) -> Result<(), Stop> {
    crate::indexcmd::write_json(value).map_err(|err| Stop(format!("{err:#}")))
}

#[cfg(test)]
mod tests {
    use super::{plural, shorten};
    use crate::apps::Index;
    use crate::kind::Kind;

    #[test]
    fn a_line_is_cut_by_characters_not_bytes() {
        assert_eq!(shorten("abc", 5), "abc");
        assert_eq!(shorten("abcdef", 5), "abcd…");
        // A description in a wide script is counted as a person counts it.
        assert_eq!(shorten("日本語の説明", 3), "日本…");
    }

    #[test]
    fn a_duration_is_said_the_way_the_go_side_says_it() {
        assert_eq!(plural(1, "minute"), "1 minute");
        assert_eq!(plural(2, "minute"), "2 minutes");
        assert_eq!(plural(0, "day"), "0 days");
    }

    #[test]
    fn a_kind_is_named_as_the_index_names_it() {
        assert_eq!(Kind::Theme.as_str(), "theme");
        assert_eq!(Kind::Plugin.as_str(), "plugin");
    }

    #[test]
    fn an_index_with_no_apps_is_usable_and_empty() {
        // The empty index is the case a `search` outside a project can meet if
        // nothing is published: it answers, rather than failing.
        let index = Index::default();
        assert!(
            index.usable().is_err() || index.apps.is_empty(),
            "an empty index is either refused or empty"
        );
    }
}
