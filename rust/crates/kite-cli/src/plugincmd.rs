//! Saying which plugins a site has, and turning them on and off.
//!
//! `plugins.enabled` is a list in `kite.yaml`, and its order is the order the
//! build runs the plugins in: enabling one puts it at the end, so turning a
//! plugin off and on again moves it behind the ones that stayed on. That is
//! visible in what a page comes out as when two plugins inject into the same
//! place, which is why this command says "after the ones already enabled"
//! rather than sorting.
//!
//! A plugin that is enabled but not installed is not a state either side can
//! build, and listing it costs a line. Leaving it out would mean a site whose
//! next build refuses has a list saying nothing is wrong.

use std::path::Path;

use kite_site::yaml::{Doc, Value};
use serde::Serialize;

use crate::plugin;

/// One plugin, as `plugin list` reports it.
///
/// The field names are the Go side's, because this is the shape its `--json`
/// prints and a script that reads one build's list should read the other's.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// What `plugin list` prints: the plugins in `plugins/`, then the ones the
/// configuration enables but that are not there.
pub fn rows(root: &Path, enabled: &[String]) -> Vec<Row> {
    let ids = plugin::installed(root);
    let mut out = Vec::with_capacity(ids.len());
    for id in &ids {
        let mut row = Row {
            id: id.clone(),
            name: String::new(),
            version: String::new(),
            enabled: enabled.contains(id),
            problem: String::new(),
        };
        match plugin::open(root, id) {
            Ok(manifest) => {
                row.name = manifest.name;
                row.version = manifest.version;
            }
            Err(err) => row.problem = err,
        }
        out.push(row);
    }
    // Enabled but not installed is worth a line of its own: the next build will
    // refuse it.
    for id in enabled {
        if !ids.contains(id) {
            out.push(Row {
                id: id.clone(),
                name: String::new(),
                version: String::new(),
                enabled: true,
                problem: format!("enabled, but not installed in {}", plugin::DIR),
            });
        }
    }
    out
}

pub fn list(root: &Path, enabled: &[String], json: bool) -> std::process::ExitCode {
    let rows = rows(root, enabled);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rows).expect("a list of rows is a JSON document")
        );
        return std::process::ExitCode::SUCCESS;
    }
    if rows.is_empty() {
        println!("no plugins installed");
        return std::process::ExitCode::SUCCESS;
    }
    for row in &rows {
        let state = match row.enabled {
            true => "on ",
            false => "off",
        };
        println!(
            "{state}  {:<20} {:<10} {}",
            row.id,
            row.version,
            row.name.trim()
        );
        if !row.problem.is_empty() {
            println!("     {}", row.problem);
        }
    }
    std::process::ExitCode::SUCCESS
}

pub fn run_list(json: bool) -> anyhow::Result<std::process::ExitCode> {
    let root = crate::project::open_root()?;
    let config = kite_site::config::load(&root)?;
    Ok(list(&root, &config.plugins.enabled, json))
}

/// Adds a plugin to `plugins.enabled`, or takes it out.
///
/// Enabling asks the plugin's descriptor what it is first: a plugin this build
/// cannot run is refused here rather than left for the next build to find.
pub fn run_switch(id: &str, on: bool) -> anyhow::Result<std::process::ExitCode> {
    let root = crate::project::open_root()?;
    let config = kite_site::config::load(&root)?;
    let was = &config.plugins.enabled;
    let mut enabled: Vec<String> = was
        .iter()
        .filter(|one| one.as_str() != id)
        .cloned()
        .collect();
    if on {
        plugin::open(&root, id).map_err(|err| anyhow::anyhow!("{err}"))?;
        if was.iter().any(|one| one == id) {
            // Already on: leave it where it was rather than moving it to the
            // end, because the order is what the build runs them in.
            enabled = was.clone();
        } else {
            enabled.push(id.to_owned());
        }
    }
    let word = match on {
        true => "enabled",
        false => "disabled",
    };
    if enabled == *was {
        println!("{id} is {word} already");
        return Ok(std::process::ExitCode::SUCCESS);
    }
    set_enabled(&root, &enabled)?;
    println!("{word} {id}");
    Ok(std::process::ExitCode::SUCCESS)
}

/// Adds a plugin to `plugins.enabled`, or takes it out.
///
/// This is the one place the list is written: the command line asks it, and so
/// does the API's switch, so a site turned on from the studio and one turned on
/// from a terminal write the same bytes.
pub(crate) fn set_enabled(root: &Path, enabled: &[String]) -> anyhow::Result<()> {
    let file = root.join(kite_site::config::NAME);
    let current = std::fs::read(&file)
        .map_err(|err| anyhow::anyhow!("file store: read {}: {err}", kite_site::config::NAME))?;
    let mut doc = Doc::parse(&current)
        .map_err(|err| anyhow::anyhow!("file store: {}: {err}", kite_site::config::NAME))?;
    let list = enabled
        .iter()
        .map(|one| Value::Text(one.clone()))
        .collect::<Vec<_>>();
    doc.set_nested(&["plugins"], "enabled", &Value::List(list));
    if !doc.dirty() {
        return Ok(());
    }
    crate::settings::write_atomically(root, kite_site::config::NAME, &doc.bytes())
        .map_err(|err| anyhow::anyhow!("file store: write {}: {err}", kite_site::config::NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kite-plugincmd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes the directory");
        dir
    }

    fn write_plugin(root: &Path, id: &str, manifest: &str) {
        let dir = root.join(plugin::DIR).join(id);
        std::fs::create_dir_all(&dir).expect("makes the plugin directory");
        std::fs::write(dir.join(plugin::MANIFEST), manifest).expect("writes the manifest");
    }

    fn manifest(id: &str) -> String {
        format!(
            "id: {id}\nname: A Plugin\nversion: 1.0.0\napiVersion: {}\ninject:\n  - at: head\n    html: <meta>\n",
            plugin::API_VERSION
        )
    }

    #[test]
    fn a_plugin_that_loads_has_no_problem() {
        let root = scratch("loads");
        write_plugin(&root, "one", &manifest("one"));
        let rows = rows(&root, &["one".to_owned()]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "A Plugin");
        assert_eq!(rows[0].version, "1.0.0");
        assert_eq!(rows[0].problem, "");
        assert!(rows[0].enabled);
    }

    #[test]
    fn a_directory_named_another_than_the_manifest_says_is_a_problem() {
        // It would be installed under one name and configured under the other.
        let root = scratch("mismatch");
        write_plugin(&root, "one", &manifest("two"));
        let rows = rows(&root, &[]);
        assert_eq!(
            rows[0].problem,
            "plugin two: its directory is called one; the two have to match"
        );
        assert!(!rows[0].enabled);
    }

    #[test]
    fn a_plugin_that_declares_a_hook_says_so_instead_of_being_offered() {
        // This build runs no hooks, so enabling one would be a switch that does
        // nothing.
        let root = scratch("hooks");
        write_plugin(
            &root,
            "one",
            &format!(
                "id: one\nname: A Plugin\nversion: 1.0.0\napiVersion: {}\nhooks: [transform_html]\n",
                plugin::API_VERSION
            ),
        );
        let rows = rows(&root, &[]);
        assert_eq!(
            rows[0].problem,
            "plugin one declares hooks, which this build does not run"
        );
    }

    #[test]
    fn an_enabled_plugin_that_is_not_installed_is_a_row_of_its_own() {
        // The next build refuses it, so a list that left it out would look
        // healthy while the site is not.
        let root = scratch("missing");
        let rows = rows(&root, &["gone".to_owned()]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "gone");
        assert_eq!(rows[0].problem, "enabled, but not installed in plugins");
        assert!(rows[0].enabled);
    }

    #[test]
    fn nothing_installed_and_nothing_enabled_says_so_without_a_table() {
        let root = scratch("empty");
        assert!(rows(&root, &[]).is_empty());
    }

    #[test]
    fn enabling_writes_the_list_and_leaves_the_rest_alone() {
        let root = scratch("write");
        let before = "site:\n  title: A Site\nplugins:\n  enabled:\n    - one\n";
        std::fs::write(root.join(kite_site::config::NAME), before).expect("writes it");
        set_enabled(&root, &["one".to_owned(), "two".to_owned()]).expect("writes the list");
        let after = std::fs::read_to_string(root.join(kite_site::config::NAME)).expect("reads it");
        assert_eq!(
            after,
            "site:\n  title: A Site\nplugins:\n  enabled:\n    - one\n    - two\n"
        );
    }
}
