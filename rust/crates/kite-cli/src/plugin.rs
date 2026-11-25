//! A plugin's descriptor, as much of it as the studio reads before it runs one.
//!
//! A plugin is a directory under `plugins/` with a `plugin.yaml` in it, the
//! code it injects into pages, and a WebAssembly module for the hooks it runs
//! while a site is built. Only the descriptor is read here, and only the parts
//! the studio asks about: what the plugin is, which version it is, what it says
//! it loads from, and what it asks to do.
//!
//! The reading is deliberately forgiving. A plugin that will not load still has
//! a name and a version, and the studio says so rather than pretending the site
//! has no such plugin: a package the site has that the index cannot be compared
//! against is exactly what an owner needs to be told.
//!
//! What is not here: the contract the descriptor declares, its settings form,
//! and its module. A plugin is refused for those when it is *loaded*, which is
//! when its code is about to run.

use std::path::Path;

use serde::Deserialize;

/// Where a site keeps the plugins it installed.
pub const DIR: &str = "plugins";

/// The descriptor's file name.
pub const MANIFEST: &str = "plugin.yaml";

/// The plugin contract this build implements.
pub const API_VERSION: &str = "kite/plugin/v1";

/// One piece of code a plugin puts on pages.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Injection {
    /// The template, given the settings and the page.
    pub html: String,
}

/// The parsed `plugin.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Manifest {
    /// The plugin's id: the name of its directory under `plugins/`, and the key
    /// of its settings.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(rename = "apiVersion")]
    pub api_version: String,
    /// The range of Kite releases the plugin is written for.
    pub requires: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub homepage: String,
    pub inject: Vec<Injection>,
    /// The sites its code loads from that cannot be found in what it injects.
    pub hosts: Vec<String>,
    /// The functions its module exports to run during a build.
    pub hooks: Vec<String>,
}

impl Manifest {
    /// The other sites the plugin's code loads from: the ones it declares and
    /// the ones written into what it injects.
    ///
    /// This is what a site's owner is told before turning a plugin on, so it is
    /// gathered from the code rather than trusted to the manifest: a script tag
    /// nobody declared still means a reader's browser goes there.
    pub fn hosts(&self) -> Vec<String> {
        let mut hosts = self.hosts.clone();
        for injection in &self.inject {
            for host in hosts_in(&injection.html) {
                if !hosts.contains(&host) {
                    hosts.push(host);
                }
            }
        }
        hosts.sort();
        hosts.dedup();
        hosts
    }

    /// What the plugin does to a site, as a grant records it.
    pub fn grant(&self) -> crate::lock::Grant {
        crate::lock::Grant {
            inject: self.inject.len() as i64,
            loads: self.hosts(),
            hooks: self.hooks.clone(),
        }
    }
}

/// Reads a plugin's descriptor from its bytes, and checks it the way a site
/// checks a plugin it loads: it has to say what it is, be written to this
/// build's contract, and do something.
pub fn check(text: &str) -> Result<Manifest, String> {
    let manifest: Manifest = serde_yaml::from_str(text).map_err(|err| err.to_string())?;
    let id = manifest.id.as_str();
    if id.is_empty() {
        return Err(format!("plugin: id is required in {MANIFEST}"));
    }
    if !crate::kind::valid_plugin_id(id) {
        return Err(format!(
            "plugin: {MANIFEST}: id {id:?} is not lowercase words joined by -"
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err(format!("plugin {id}: name is required in {MANIFEST}"));
    }
    if manifest.version.trim().is_empty() {
        return Err(format!("plugin {id}: version is required in {MANIFEST}"));
    }
    if manifest.api_version.is_empty() {
        return Err(format!("plugin {id}: apiVersion is required in {MANIFEST}"));
    }
    if manifest.api_version != API_VERSION {
        return Err(format!(
            "plugin {id} declares apiVersion {:?}, this build implements {API_VERSION:?}",
            manifest.api_version
        ));
    }
    if manifest.inject.is_empty() && manifest.hooks.is_empty() {
        return Err(format!(
            "plugin {id} does nothing: it injects no code and runs no hooks"
        ));
    }
    if manifest.inject.iter().any(|one| one.html.trim().is_empty()) {
        return Err(format!(
            "plugin {id} injects a piece of code with nothing in it"
        ));
    }
    crate::requires::requires("plugin", id, &manifest.requires, kite_core::VERSION)?;
    Ok(manifest)
}

/// Reads a plugin's descriptor from its directory, without checking it.
pub fn manifest(dir: &Path) -> Result<Manifest, String> {
    let file = dir.join(MANIFEST);
    let text = std::fs::read_to_string(&file).map_err(|err| format!("{MANIFEST}: {err}"))?;
    serde_yaml::from_str(&text).map_err(|err| format!("{MANIFEST}: {err}"))
}

/// Lists the plugins in a project by id, whether or not they load, in the order
/// of their names.
pub fn installed(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join(DIR)) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if entry.path().is_dir() {
            ids.push(name);
        }
    }
    ids.sort();
    ids
}

/// The sites an injection loads from, by name: addresses written into its `src`
/// and `href` attributes.
///
/// It is read from bytes rather than from a `&str` because an injection is
/// template text with any language in it: a byte offset into a lowercased copy
/// of a page's worth of HTML is not a character boundary, and slicing there
/// would be a panic inside a request.
fn hosts_in(html: &str) -> Vec<String> {
    let lower = html.to_lowercase().into_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < lower.len() {
        // `src=` or `href=`, with room for whitespace around the `=`.
        let mut found = None;
        for name in [&b"src"[..], &b"href"[..]] {
            if lower[at..].starts_with(name) {
                let mut j = at + name.len();
                while j < lower.len() && lower[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < lower.len() && lower[j] == b'=' {
                    j += 1;
                    while j < lower.len() && lower[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < lower.len() && (lower[j] == b'"' || lower[j] == b'\'') {
                        j += 1;
                    }
                    found = Some(j);
                    break;
                }
            }
        }
        let Some(mut j) = found else {
            at += 1;
            continue;
        };
        for scheme in [&b"https://"[..], &b"http://"[..], &b"//"[..]] {
            if lower[j..].starts_with(scheme) {
                j += scheme.len();
                break;
            }
        }
        let start = j;
        while j < lower.len()
            && (lower[j].is_ascii_alphanumeric() || lower[j] == b'.' || lower[j] == b'-')
        {
            j += 1;
        }
        let host = String::from_utf8_lossy(&lower[start..j]).into_owned();
        // A host has a dot in it and a name after the last one.
        if let Some(dot) = host.rfind('.') {
            let tld = &host[dot + 1..];
            if !host[..dot].is_empty()
                && tld.len() >= 2
                && tld.bytes().all(|b| b.is_ascii_alphabetic())
            {
                out.push(host);
            }
        }
        at = j.max(at + 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sites_a_plugin_loads_from_are_read_from_its_own_code() {
        let manifest = Manifest {
            inject: vec![Injection {
                html: "<script src=\"https://giscus.app/client.js\"></script>".to_owned(),
            }],
            ..Manifest::default()
        };
        assert_eq!(manifest.hosts(), vec!["giscus.app"]);

        let mut declared = manifest.clone();
        declared.hosts = vec!["unpkg.com".to_owned(), "giscus.app".to_owned()];
        assert_eq!(declared.hosts(), vec!["giscus.app", "unpkg.com"]);
        assert_eq!(declared.grant().inject, 1);
    }

    #[test]
    fn an_address_without_a_scheme_or_a_name_is_not_a_host() {
        assert_eq!(hosts_in("<img src=/local.png>"), Vec::<String>::new());
        assert_eq!(
            hosts_in("<script src=\"//cdn.example.com/x.js\">"),
            vec!["cdn.example.com"]
        );
        assert_eq!(
            hosts_in("<a href='HTTP://Example.COM/a'>"),
            vec!["example.com"],
            "the comparison is case blind, as the Go side's is"
        );
        assert!(hosts_in("<script src=\"//localhost:8080/x\">").is_empty());
        assert_eq!(
            hosts_in("<p>中文 &mdash; src=\"//例え.jp/x\"></p>"),
            Vec::<String>::new(),
            "text that is not ASCII is not a host, and not a panic"
        );
    }

    #[test]
    fn a_plugin_directory_is_read_by_its_id() {
        let root = std::env::temp_dir().join(format!("kite-plugin-{}", std::process::id()));
        let dir = root.join(DIR).join("search");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST),
            "version: 1.2.0\nhomepage: https://github.com/me/search\nhooks: [onRender]\n",
        )
        .unwrap();
        let one = manifest(&dir).expect("reads");
        assert_eq!(one.version, "1.2.0");
        assert_eq!(one.homepage, "https://github.com/me/search");
        assert_eq!(one.grant().hooks, vec!["onRender"]);
        assert_eq!(installed(&root), vec!["search".to_owned()]);
        assert!(
            manifest(&root.join(DIR).join("missing")).is_err(),
            "a plugin that is not there is an error, not an empty plugin"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
