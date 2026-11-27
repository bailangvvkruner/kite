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

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

/// Where a site keeps the plugins it installed.
pub const DIR: &str = "plugins";

/// The descriptor's file name.
pub const MANIFEST: &str = "plugin.yaml";

/// The plugin contract this build implements.
pub const API_VERSION: &str = "kite/plugin/v1";

/// The kinds of page an injection can be limited to, in Go's order: the list
/// is printed in an error, so the order is part of the sentence.
pub const PAGE_KINDS: [&str; 6] = ["home", "single", "list", "taxonomy", "term", "notFound"];

/// One `inject` entry of a `plugin.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Injection {
    /// Where the code goes: `head`, before `</head>`, or `body`, before
    /// `</body>`.
    pub at: String,
    /// Limits it to kinds of page, such as `single`; empty is every page.
    pub pages: Vec<String>,
    /// Limits it to the pages of these content kinds, such as `post`.
    pub kinds: Vec<String>,
    /// Limits it to settings holding these values, as `{provider: giscus}`. A
    /// list stands for any of its values.
    pub when: BTreeMap<String, serde_json::Value>,
    /// Leaves out the pages whose front matter holds these values, as
    /// `{comments: false}` for a post that turns its comments off. A list
    /// stands for any of its values, and `false` is also written `no` or `off`.
    pub skip: BTreeMap<String, serde_json::Value>,
    /// The template, given the settings, the site and the page.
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
    let manifest = parse(text)?;
    validate(&manifest)?;
    Ok(manifest)
}

/// Reads the descriptor and checks nothing about it.
pub fn parse(text: &str) -> Result<Manifest, String> {
    serde_yaml::from_str(text).map_err(|err| err.to_string())
}

/// Reads a plugin the way a site finds one: by the name of its directory.
///
/// The manifest names the plugin as well, and a manifest naming another would be
/// installed under one name and configured under another, so the two have to
/// agree. The errors are the sentences Go's `plugin.Open` uses, because this is
/// what `plugin list` prints in its `problem` column.
pub fn open(root: &Path, id: &str) -> Result<Manifest, String> {
    if !crate::kind::valid_plugin_id(id) {
        return Err(format!("plugin: {id:?} is not a plugin id"));
    }
    let dir = root.join(DIR).join(id);
    if !dir.is_dir() {
        return Err(format!("plugin {id} is not installed in {DIR}"));
    }
    let text = std::fs::read_to_string(dir.join(MANIFEST))
        .map_err(|err| format!("plugin: read {MANIFEST}: {err}"))?;
    let manifest = parse(&text).map_err(|err| format!("plugin: parse {MANIFEST}: {err}"))?;
    validate(&manifest)?;
    if manifest.id != id {
        // The names are the other way round from how they read: Go names the
        // manifest's id first and the directory second, which is what a site
        // has to reconcile when the two disagree.
        return Err(format!(
            "plugin {}: its directory is called {id}; the two have to match",
            manifest.id
        ));
    }
    if !manifest.hooks.is_empty() {
        // Go compiles the module here. This build runs no hooks at all, so a
        // plugin that declares one cannot be run by it, and saying that now is
        // better than enabling it and having nothing happen at build time.
        return Err(format!(
            "plugin {id} declares hooks, which this build does not run"
        ));
    }
    Ok(manifest)
}

/// The rules a plugin's descriptor has to keep, in the words Go's
/// `Manifest.Validate` uses.
fn validate(manifest: &Manifest) -> Result<(), String> {
    let id = manifest.id.as_str();
    if id.is_empty() {
        return Err(format!("plugin: id is required in {MANIFEST}"));
    }
    if !crate::kind::valid_plugin_id(id) {
        return Err(format!(
            "plugin: id {id:?} is not lowercase words joined by -"
        ));
    }
    if manifest.name.is_empty() {
        return Err(format!("plugin {id}: name is required"));
    }
    if manifest.version.is_empty() {
        return Err(format!("plugin {id}: version is required"));
    }
    if manifest.api_version.is_empty() {
        return Err(format!("plugin {id}: apiVersion is required"));
    }
    if manifest.api_version != API_VERSION {
        return Err(format!(
            "plugin {id} declares apiVersion {:?}, this build implements {API_VERSION:?}",
            manifest.api_version
        ));
    }
    if manifest.inject.is_empty() && manifest.hooks.is_empty() {
        return Err(format!(
            "plugin {id} neither injects anything nor declares a hook"
        ));
    }
    for (at, injection) in manifest.inject.iter().enumerate() {
        // The ordinal is one-based, as Go counts it in the sentence.
        let where_ = format!("plugin {id}: inject {}", at + 1);
        if injection.at != "head" && injection.at != "body" {
            return Err(format!(
                "{where_}: at is {:?}, want head or body",
                injection.at
            ));
        }
        if injection.html.trim().is_empty() {
            return Err(format!("{where_}: html is empty"));
        }
        for kind in &injection.pages {
            if !PAGE_KINDS.contains(&kind.as_str()) {
                return Err(format!(
                    "{where_}: {kind:?} is not a kind of page (want {})",
                    PAGE_KINDS.join(", ")
                ));
            }
        }
        // A rule conditioned on a setting the plugin does not declare is one
        // that can never fire, which a person cannot see from the manifest.
        // Go checks it against the descriptor's settings form; this build has
        // no form for a plugin, so only the shape of the map is checked.
        for key in injection.when.keys() {
            if key.is_empty() {
                return Err(format!("{where_}: when names an empty setting"));
            }
        }
    }
    crate::requires::requires("plugin", id, &manifest.requires, kite_core::VERSION)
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
                at: "head".to_owned(),
                html: "<script src=\"https://giscus.app/client.js\"></script>".to_owned(),
                ..Injection::default()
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
    fn an_injection_that_does_not_say_where_it_goes_is_refused() {
        let mut manifest = Manifest {
            id: "probe".to_owned(),
            name: "Probe".to_owned(),
            version: "1.0.0".to_owned(),
            api_version: API_VERSION.to_owned(),
            ..Manifest::default()
        };
        manifest.inject = vec![Injection {
            html: "<meta>".to_owned(),
            ..Injection::default()
        }];
        // A missing `at` is the empty string, which is the sentence Go prints.
        assert_eq!(
            validate(&manifest),
            Err("plugin probe: inject 1: at is \"\", want head or body".to_owned())
        );
        manifest.inject[0].at = "middle".to_owned();
        assert_eq!(
            validate(&manifest),
            Err("plugin probe: inject 1: at is \"middle\", want head or body".to_owned())
        );
        manifest.inject[0].at = "body".to_owned();
        assert_eq!(validate(&manifest), Ok(()));
    }

    #[test]
    fn an_injection_naming_a_page_that_is_not_one_is_refused() {
        let manifest = Manifest {
            id: "probe".to_owned(),
            name: "Probe".to_owned(),
            version: "1.0.0".to_owned(),
            api_version: API_VERSION.to_owned(),
            inject: vec![Injection {
                at: "head".to_owned(),
                pages: vec!["single".to_owned(), "post".to_owned()],
                html: "<meta>".to_owned(),
                ..Injection::default()
            }],
            ..Manifest::default()
        };
        assert_eq!(
            validate(&manifest),
            Err(
                "plugin probe: inject 1: \"post\" is not a kind of page (want home, single, list, taxonomy, term, notFound)"
                    .to_owned()
            )
        );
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
