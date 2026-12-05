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
//! What is not here: the module a plugin's hooks run in. A plugin is refused
//! for one when it is *loaded*, which is when its code is about to run.

use std::collections::BTreeMap;
use std::path::Path;

use kite_site::schema::{Schema, Values};
use serde::Deserialize;

use crate::packs;

/// Where a site keeps the plugins it installed.
pub const DIR: &str = "plugins";

/// The descriptor's file name.
pub const MANIFEST: &str = "plugin.yaml";

/// The WebAssembly module whose exports run as build hooks.
pub const WASM: &str = "plugin.wasm";

/// The directory holding static files a plugin publishes under `plugins/<id>/`.
pub const ASSETS: &str = "assets";

/// The plugin contract this build implements.
pub const API_VERSION: &str = "kite/plugin/v1";

/// The kinds of page an injection can be limited to, in Go's order: the list
/// is printed in an error, so the order is part of the sentence.
pub const PAGE_KINDS: [&str; 6] = ["home", "single", "list", "taxonomy", "term", "notFound"];

/// The hooks a module may export, in Go's order, for the same reason.
const HOOKS: [&str; 3] = ["transform_markdown", "transform_html", "build_complete"];

/// Who made a plugin.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Author {
    pub name: String,
    pub url: String,
}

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
    pub author: Author,
    pub license: String,
    pub homepage: String,
    pub inject: Vec<Injection>,
    /// The settings form the studio draws, and what an injection may be
    /// conditioned on.
    pub settings: Schema,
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

    /// The descriptor in one language, from the plugin's pack for it: the name,
    /// the description, and the label, help, placeholder and option labels of
    /// each setting.
    ///
    /// A string the pack does not have stays as the manifest wrote it, which is
    /// what makes a half-translated plugin readable rather than blank.
    pub fn localized(&self, words: Option<&crate::packs::Words>) -> Manifest {
        if words.is_none_or(crate::packs::Words::is_empty) {
            return self.clone();
        }
        let mut one = self.clone();
        one.name = crate::packs::say(words, "plugin.title", &self.name).to_owned();
        one.description =
            crate::packs::say(words, "plugin.description", &self.description).to_owned();
        one.settings = crate::packs::schema(&self.settings, "plugin.settings.", words);
        one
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

/// A plugin's files as the site will hold them, checked the way installing one
/// checks what it installs.
///
/// The order is the Go side's: the descriptor has to be readable, it has to be
/// a descriptor this build runs, its word pack has to be readable, and the id
/// it gives itself is the directory it will be installed in. Its injections are
/// compiled only when it is loaded from a site, which is why that is not done
/// here.
#[allow(dead_code)] // installing a plugin from an archive is the next port
pub fn installable(files: &BTreeMap<String, Vec<u8>>) -> Result<Manifest, String> {
    let data = files
        .get(MANIFEST)
        .ok_or_else(|| format!("plugin: read {MANIFEST}: open {MANIFEST}: file does not exist"))?;
    let text =
        std::str::from_utf8(data).map_err(|err| format!("plugin: parse {MANIFEST}: {err}"))?;
    let manifest = parse(text).map_err(|err| format!("plugin: parse {MANIFEST}: {err}"))?;
    validate(&manifest)?;
    // The words a plugin speaks are read before it is written: Go reads them
    // as it loads the plugin, and a pack that does not parse is a plugin the
    // studio cannot describe.
    packs::check(files, &format!("plugin {}", manifest.id))?;
    if !crate::kind::valid_plugin_id(&manifest.id) {
        return Err(format!(
            "plugin: id {:?} is not lowercase words joined by -",
            manifest.id
        ));
    }
    if !manifest.hooks.is_empty() {
        let Some(wasm) = files.get(WASM) else {
            return Err(format!(
                "plugin {} declares hooks but has no {WASM}",
                manifest.id
            ));
        };
        let compiled = crate::wasm::compile(wasm)
            .map_err(|err| format!("plugin {}: {WASM}: {err}", manifest.id))?;
        compiled
            .check_exports(&manifest.hooks)
            .map_err(|err| format!("plugin {}: {err}", manifest.id))?;
    }
    Ok(manifest)
}

/// Reads the descriptor and checks nothing about it.
pub fn parse(text: &str) -> Result<Manifest, String> {
    serde_yaml::from_str(kite_site::yaml::strip_bom(text)).map_err(|err| err.to_string())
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
    // A plugin whose word pack cannot be read is one the studio cannot
    // describe, which Go treats as a plugin that does not load: the same file is
    // read here as there, in the same words.
    packs::load(&dir, &format!("plugin {id}"))?;
    if !manifest.hooks.is_empty() {
        let wasm = std::fs::read(dir.join(WASM))
            .map_err(|err| format!("plugin {id} declares hooks but has no {WASM}: {err}"))?;
        let compiled =
            crate::wasm::compile(&wasm).map_err(|err| format!("plugin {id}: {WASM}: {err}"))?;
        compiled
            .check_exports(&manifest.hooks)
            .map_err(|err| format!("plugin {id}: {err}"))?;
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
    if let Err(err) = kite_site::schema::validate(&manifest.settings) {
        return Err(format!("plugin {id}: {err}"));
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
        //
        // A setting is looked up the way the form looks one up: a section is a
        // heading rather than a field, so what is inside it is found as if it
        // were not there, and the section itself is not a setting.
        for key in injection.when.keys() {
            if manifest.settings.field(key).is_some() {
                continue;
            }
            return Err(format!(
                "{where_}: when names {key:?}, which is not a setting"
            ));
        }
    }
    for host in &manifest.hosts {
        if !valid_host(host) {
            return Err(format!(
                "plugin {id}: {host:?} in hosts is not a host name such as cdn.example.com"
            ));
        }
    }
    let mut seen: Vec<&str> = Vec::new();
    for name in &manifest.hooks {
        if !HOOKS.contains(&name.as_str()) {
            return Err(format!(
                "plugin {id}: {name:?} is not a hook (want {})",
                HOOKS.join(", ")
            ));
        }
        if seen.contains(&name.as_str()) {
            return Err(format!("plugin {id}: hook {name:?} is declared twice"));
        }
        seen.push(name);
    }
    crate::requires::requires("plugin", id, &manifest.requires, kite_core::VERSION)
}

/// A host is dot-joined labels, each starting and ending with a letter or a
/// digit: `cdn.example.com`, not `localhost` and not `https://example.com`.
fn valid_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            let bytes = label.as_bytes();
            !bytes.is_empty()
                && bytes
                    .iter()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || *b == b'-')
                && bytes[0] != b'-'
                && bytes[bytes.len() - 1] != b'-'
        })
}

/// Reads a plugin's descriptor from its directory, without checking it.
pub fn manifest(dir: &Path) -> Result<Manifest, String> {
    let file = dir.join(MANIFEST);
    let text = std::fs::read_to_string(&file).map_err(|err| format!("{MANIFEST}: {err}"))?;
    serde_yaml::from_str(kite_site::yaml::strip_bom(&text))
        .map_err(|err| format!("{MANIFEST}: {err}"))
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
    fn a_rule_may_name_a_setting_inside_a_section_and_a_section_is_not_one() {
        // A section is a heading, not a field: what it holds is found as if the
        // section were not there, and the heading itself cannot be conditioned
        // on, because nothing is stored under it.
        let manifest = Manifest {
            id: "probe".to_owned(),
            name: "Probe".to_owned(),
            version: "1.0.0".to_owned(),
            api_version: API_VERSION.to_owned(),
            settings: serde_yaml::from_str(
                "- key: look\n  type: section\n  label: Look\n  fields:\n    - key: weight\n      type: string\n      label: Weight\n",
            )
            .unwrap(),
            inject: vec![Injection {
                at: "head".to_owned(),
                when: BTreeMap::from([("weight".to_owned(), serde_json::Value::from("bold"))]),
                html: "<meta>".to_owned(),
                ..Injection::default()
            }],
            ..Manifest::default()
        };
        assert_eq!(validate(&manifest), Ok(()));

        let mut inside_out = manifest.clone();
        inside_out.inject[0].when =
            BTreeMap::from([("look".to_owned(), serde_json::Value::from("bold"))]);
        assert_eq!(
            validate(&inside_out),
            Err("plugin probe: inject 1: when names \"look\", which is not a setting".to_owned())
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

    #[test]
    fn a_manifest_with_a_byte_order_mark_is_read() {
        // A mark ends the document for `serde_yaml` and is a signature for Go's
        // reader, so the same manifest has to read on both sides.
        let root = std::env::temp_dir().join(format!("kite-plugin-bom-{}", std::process::id()));
        let dir = root.join(DIR).join("search");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST),
            "\u{feff}name: search\nversion: 1.2.0\napiVersion: kite/plugin/v1\n",
        )
        .unwrap();
        let one = manifest(&dir).expect("reads");
        assert_eq!(one.version, "1.2.0");
        std::fs::remove_dir_all(&root).ok();
    }
}
