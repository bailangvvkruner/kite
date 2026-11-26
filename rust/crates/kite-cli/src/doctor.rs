//! `kite doctor`: what the project says is wrong with it.
//!
//! A doctor does not repair anything it was not asked to repair, and the one
//! thing it can repair is the one thing only it knows how: an item a hand wrote
//! has no identity yet, and `--fix-ids` mints one per file. Everything else is
//! reported -- a file that will not parse, two files claiming one identity, a
//! `kite.lock` that no longer describes what is installed, and a pinned release
//! that is not the one that will build the site -- because each of those is a
//! question about what the author meant.
//!
//! The list of things to look at is the Go side's, in the same order, because a
//! report is read by a person and by a script: the sections print in the order
//! the report object lists them, and `--json` carries the same keys.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use clap::Args;
use kite_site::item::Item;
use kite_site::scan;
use serde::Serialize;

use crate::create;
use crate::lock;
use crate::project;
use crate::release;

/// `kite doctor`.
#[derive(Debug, Args)]
pub struct Doctor {
    /// assign an id to every item that lacks one
    #[arg(long = "fix-ids")]
    fix_ids: bool,
}

/// What a doctor found.
///
/// Every list but the first two is left out of the JSON when it is empty, which
/// is what makes a healthy project answer two keys rather than eight.
#[derive(Debug, Default, Serialize)]
struct Report {
    root: String,
    items: usize,
    #[serde(rename = "missingIds", skip_serializing_if = "Vec::is_empty")]
    missing_ids: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<String>,
    /// What `kite.lock` says that the installed themes and plugins do not bear
    /// out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    packages: Vec<String>,
    /// What keeps the release `kite.lock` pins from being the one every build
    /// runs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    kite: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fixed: Vec<String>,
}

pub fn run(cmd: Doctor, json: bool) -> ExitCode {
    match check(&cmd, json) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("kite: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn check(cmd: &Doctor, json: bool) -> anyhow::Result<ExitCode> {
    let root = project::open_root()?;
    let project = project::Project::open(&root)?;

    let (entries, found) = scan::scan(&root, &project.kinds);
    // Two files claiming one identity is reported, never repaired: only the
    // author knows which copy should keep it. The scanner finds it and the
    // index refuses it, so the doctor stops here rather than printing a list
    // that cannot be indexed.
    if let Some(message) = duplicate_ids(&entries) {
        anyhow::bail!("{message}");
    }

    let items: Vec<Item> = entries.into_iter().map(|entry| entry.item).collect();
    let mut report = Report {
        root: root.display().to_string(),
        items: items.len(),
        problems: found
            .into_iter()
            .map(|problem| format!("{}: {}", problem.path, problem.reason))
            .collect(),
        packages: lock_problems(&root),
        kite: pin_problems(&root),
        ..Report::default()
    };
    let missing: Vec<&Item> = items.iter().filter(|item| item.id.is_empty()).collect();
    report.missing_ids = missing.iter().map(|item| item.path.clone()).collect();

    if cmd.fix_ids && !missing.is_empty() {
        report.fixed = assign(&root, &project.kinds, &missing)?;
        report.missing_ids.clear();
    }

    if json {
        let mut out = serde_json::to_string_pretty(&report)?;
        out.push('\n');
        print!(
            "{}",
            out.replace('&', "\\u0026")
                .replace('<', "\\u003c")
                .replace('>', "\\u003e")
        );
        return Ok(ExitCode::SUCCESS);
    }
    print(&report, cmd.fix_ids);
    Ok(ExitCode::SUCCESS)
}

/// The identity a file claimed twice, or nothing when every identity is its own.
///
/// The message is the scanner's, which the index repeats: it names the identity
/// and the files, sorted, because the order a walk found them in is not the order
/// a person wants to read.
fn duplicate_ids(entries: &[scan::Entry]) -> Option<String> {
    let mut holders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in entries {
        if entry.item.id.is_empty() {
            continue;
        }
        holders
            .entry(entry.item.id.as_str())
            .or_default()
            .push(entry.item.path.as_str());
    }
    let mut messages: Vec<String> = Vec::new();
    for (id, mut paths) in holders {
        if paths.len() < 2 {
            continue;
        }
        paths.sort_unstable();
        messages.push(format!(
            "content: duplicate id: {id} is claimed by {}",
            paths.join(", ")
        ));
    }
    if messages.is_empty() {
        return None;
    }
    messages.sort_unstable();
    Some(messages.join("\n"))
}

/// Mints an identity for every file that has none, and returns what it wrote.
///
/// The bytes are the codec's, so the only line that changes is the one the
/// identity lands on -- and a file that already declares `updated_at` has that
/// line moved too, because a save is a save.
fn assign(
    root: &Path,
    kinds: &[kite_site::types::Kind],
    missing: &[&Item],
) -> anyhow::Result<Vec<String>> {
    let mut written = Vec::new();
    for item in missing {
        let Some(kind) = kinds.iter().find(|kind| kind.kind == item.kind) else {
            continue;
        };
        let source = kite_site::paths::source_path(kind, &item.locator);
        let path = root.join(source.replace('/', std::path::MAIN_SEPARATOR_STR));
        let current = std::fs::read(&path)?;
        let mut fixed = (*item).clone();
        fixed.id = create::new_id(millis_now());
        // A file Kite edits keeps the update time it already declared; one that
        // declared none is not given a line it never had.
        if fixed.updated_at != 0 {
            fixed.updated_at = (millis_now() / 1000) as i64;
        }
        let data = kite_site::codec::encode(&fixed, &kind.taxonomies, &current)
            .map_err(|reason| anyhow::anyhow!("{}: {reason}", item.path))?;
        crate::settings::write_atomically(root, &source, &data)?;
        written.push(source);
    }
    Ok(written)
}

/// Milliseconds since the epoch, which is what an identity is stamped from.
fn millis_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

/// What `kite.lock` records that the installed packages do not bear out.
///
/// A lock file that cannot be read is reported once, here, rather than as one
/// line per package it might have described.
fn lock_problems(root: &Path) -> Vec<String> {
    let file = match lock::read(root) {
        Ok(file) => file,
        Err(err) => return vec![format!("{err:#}")],
    };
    let mut out = Vec::new();
    for (kind, section) in [("theme", &file.themes), ("plugin", &file.plugins)] {
        for (name, entry) in section {
            let at = crate::apps::install::dir(kind_of(kind), name);
            let at = at.display().to_string().replace('\\', "/");
            if !root.join(&at).exists() {
                out.push(format!(
                    "{} records {kind} {name}, which is not installed",
                    lock::NAME
                ));
                continue;
            }
            let tree = match lock::tree_of(&root.join(&at)) {
                Ok(tree) => tree,
                Err(err) => {
                    out.push(format!("{at}: {err}"));
                    continue;
                }
            };
            if tree != entry.tree {
                out.push(format!(
                    "{at} has changed since {kind} {name} was installed from the index; \
                     'kite apps update' leaves it alone unless --force"
                ));
            }
        }
    }
    out
}

fn kind_of(name: &str) -> crate::kind::Kind {
    if name == "plugin" {
        crate::kind::Kind::Plugin
    } else {
        crate::kind::Kind::Theme
    }
}

/// What keeps the pinned release from being the one every build runs.
///
/// A project with no pin and no wrapper is fine -- it builds with whatever Kite
/// is in hand -- so the list is empty rather than naming what is not there.
fn pin_problems(root: &Path) -> Vec<String> {
    let Ok(file) = lock::read(root) else {
        // A lock that cannot be read is the other list's problem.
        return Vec::new();
    };
    let scripts = release::wrapper_installed(root);
    let Some(pin) = &file.kite else {
        if scripts {
            return vec![format!(
                "kitew is here, but {} pins no release for it to run; run 'kite wrapper'",
                lock::NAME
            )];
        }
        return Vec::new();
    };
    let mut out = Vec::new();
    if !scripts {
        out.push(format!(
            "{} pins Kite {}, but kitew or kitew.ps1 is missing; run 'kite wrapper'",
            lock::NAME,
            pin.version
        ));
    }
    if pin.checksums.is_empty() {
        out.push(format!(
            "{} pins Kite {} without the checksums it was released with; \
             run 'kite wrapper' where GitHub can be reached",
            lock::NAME,
            pin.version
        ));
    }
    if let Some(running) = release::names_release(kite_core::VERSION)
        && running != pin.version
    {
        out.push(format!(
            "{} pins Kite {} and this is {running}; run 'kite wrapper' to build with {running}",
            lock::NAME,
            pin.version
        ));
    }
    if release::deploy_of(root).as_deref() == Some("self") {
        out.push(
            ".github/workflows/deploy.yml installs Kite on its own rather than running kitew"
                .to_owned(),
        );
    }
    out
}

/// The report as a person reads it.
///
/// The sections are the report's own order: what could not be read, what the
/// lock file disagrees with, what keeps the pinned release from running, what
/// was repaired, and finally what was never repaired and needs a command.
fn print(report: &Report, fixed: bool) {
    println!("project  {}", report.root);
    println!("items    {}", report.items);

    if !report.problems.is_empty() {
        println!("\nunreadable files:");
        for problem in &report.problems {
            println!("  {problem}");
        }
    }
    if !report.packages.is_empty() {
        println!("\nthemes and plugins:");
        for problem in &report.packages {
            println!("  {problem}");
        }
    }
    if !report.kite.is_empty() {
        println!("\nKite release:");
        for problem in &report.kite {
            println!("  {problem}");
        }
    }
    if !report.fixed.is_empty() {
        println!("\nassigned ids to {} file(s):", report.fixed.len());
        for path in &report.fixed {
            println!("  {path}");
        }
    }
    if !report.missing_ids.is_empty() {
        println!("\n{} file(s) have no id:", report.missing_ids.len());
        for path in &report.missing_ids {
            println!("  {path}");
        }
        println!("\nrun 'kite doctor --fix-ids' to assign them");
    }
    if report.problems.is_empty()
        && report.missing_ids.is_empty()
        && report.packages.is_empty()
        && report.kite.is_empty()
        && !fixed
    {
        println!("\nno problems found");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, path: &str) -> scan::Entry {
        use kite_site::item::Item;
        let item = Item {
            path: path.to_owned(),
            locator: path.to_owned(),
            kind: "post".to_owned(),
            id: id.to_owned(),
            slug: String::new(),
            title: String::new(),
            status: "published".to_owned(),
            locale: String::new(),
            aliases: Vec::new(),
            taxonomies: Vec::new(),
            meta: Vec::new(),
            created_at: 0,
            updated_at: 0,
            published_at: None,
            published_at_nanos: 0,
            deleted_at: None,
            body: String::new(),
            revision: String::new(),
        };
        scan::Entry { item }
    }

    // The one thing a doctor refuses instead of reporting: two files claiming
    // one identity is a question only the author can answer.
    #[test]
    fn two_files_claiming_one_id_are_named_sorted() {
        let entries = [
            entry("01ARZ3NDEKTSV4RRFFQ69G5FAV", "content/posts/b/index.md"),
            entry("01ARZ3NDEKTSV4RRFFQ69G5FAV", "content/posts/a/index.md"),
        ];
        let message = duplicate_ids(&entries).expect("the identity is claimed twice");
        assert_eq!(
            message,
            "content: duplicate id: 01ARZ3NDEKTSV4RRFFQ69G5FAV is claimed by \
             content/posts/a/index.md, content/posts/b/index.md"
        );
    }

    // A file a hand wrote has no identity, and a file with no identity is not
    // a duplicate of anything -- two of them are not claiming one name.
    #[test]
    fn files_without_ids_do_not_collide() {
        let entries = [
            entry("", "content/posts/a/index.md"),
            entry("", "content/posts/b/index.md"),
        ];
        assert!(duplicate_ids(&entries).is_none());
    }

    // Two different identities claimed twice each are two lines, sorted by the
    // identity, because a person reads them one at a time.
    #[test]
    fn each_duplicated_id_is_a_line_of_its_own() {
        let entries = [
            entry("01ARZ3NDEKTSV4RRFFQ69G5FB", "content/posts/c/index.md"),
            entry("01ARZ3NDEKTSV4RRFFQ69G5FB", "content/posts/d/index.md"),
            entry("01ARZ3NDEKTSV4RRFFQ69G5FA", "content/posts/a/index.md"),
            entry("01ARZ3NDEKTSV4RRFFQ69G5FA", "content/posts/b/index.md"),
        ];
        let message = duplicate_ids(&entries).expect("two identities are claimed twice");
        assert_eq!(message.lines().count(), 2);
        assert!(message.starts_with("content: duplicate id: 01ARZ3NDEKTSV4RRFFQ69G5FA"));
    }

    // A project that has neither a wrapper nor a pin builds with whatever Kite
    // is in hand, which is not a problem to report.
    #[test]
    fn a_project_with_no_wrapper_and_no_pin_has_nothing_to_say() {
        let dir = std::env::temp_dir().join(format!("kite-doctor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(pin_problems(&dir).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
