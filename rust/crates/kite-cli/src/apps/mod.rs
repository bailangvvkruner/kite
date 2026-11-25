//! The index of themes and plugins, and how a site stands with it.
//!
//! The index is one signed JSON file listing every theme and plugin Kite can
//! install, each with the versions it has and, per version, the archive and its
//! sha256. Nothing in it is trusted for its own sake: the file carries a
//! minisign signature (see [`sign`]), and an archive is checked against the
//! sha256 the index names, so an address that serves the bytes need not be
//! trusted either.
//!
//! What lives here is the reading of it: which version to install, whether it
//! can run on the running Kite, and — given what a site has on disk — which
//! installed packages came from this index and whether a newer one exists.
//! Fetching is [`client`]'s, and the answers a browser sees are the API's.

pub mod client;
pub mod handlers;
pub mod install;
pub mod sign;

use std::cmp::Ordering;

use serde::Deserialize;

use crate::kind::Kind;
use crate::lock;
use crate::requires;

/// The format of the index this Kite reads.
pub const FORMAT: i64 = 1;

/// Where Kite reads the index from, in order, unless a site names one of its
/// own. The first of them is what `kite.lock` records as the source.
pub const INDEXES: [&str; 2] = [
    "https://cdn.jsdelivr.net/gh/kite-plus/apps@main/index.json",
    "https://raw.githubusercontent.com/kite-plus/apps/main/index.json",
];

/// The list of themes and plugins.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Index {
    pub format: i64,
    pub generated: String,
    pub apps: Vec<App>,
}

/// A theme or a plugin the index lists.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct App {
    pub kind: String,
    pub id: String,
    pub official: bool,
    pub repo: String,
    /// The package's name, per language.
    pub title: std::collections::BTreeMap<String, String>,
    pub description: std::collections::BTreeMap<String, String>,
    pub author: Option<Author>,
    pub license: String,
    pub homepage: String,
    pub tags: Vec<String>,
    pub screenshot: String,
    /// The address of a square picture of the package.
    pub icon: String,
    /// Why the package is no longer listed. Its versions stay, so that a site
    /// that has it can be told.
    pub delisted: String,
    /// Newest first.
    pub versions: Vec<Release>,
}

/// Who made a package.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Author {
    pub name: String,
    pub url: String,
}

/// One version of a package.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Release {
    pub version: String,
    pub published: String,
    pub notes: String,
    /// The contract the package is written to.
    pub api: String,
    pub requires: String,
    pub archive: Archive,
    /// The other sites the package has a reader's browser load from.
    pub loads: Vec<String>,
    /// How many pieces of code a plugin puts on pages.
    pub inject: i64,
    /// The hooks a plugin runs while a site is built.
    pub hooks: Vec<String>,
    pub yanked: bool,
}

/// Where a release's zip archive is served, and what it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Archive {
    pub urls: Vec<String>,
    pub sha256: String,
    pub size: i64,
}

impl Index {
    /// Reads an index's bytes.
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let index: Index = serde_json::from_slice(data)
            .map_err(|err| format!("not an index of themes and plugins: {err}"))?;
        if index.format == 0 {
            return Err("not an index of themes and plugins: it names no format".to_owned());
        }
        Ok(index)
    }

    /// Why this Kite cannot install from the index, if it cannot. An index of a
    /// later format can still be read for what it lists.
    pub fn usable(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!(
                "the index is format {}, and this Kite reads format {FORMAT}; upgrade Kite to install from it",
                self.format
            ));
        }
        Ok(())
    }

    /// Finds a theme or a plugin by kind and name.
    pub fn find(&self, kind: Kind, id: &str) -> Option<&App> {
        self.apps
            .iter()
            .find(|app| app.kind == kind.as_str() && app.id == id)
    }
}

impl App {
    /// The kind of package this is, when the index names one this Kite knows.
    pub fn kind(&self) -> Option<Kind> {
        Kind::of(&self.kind)
    }

    /// Finds a version, as the index writes it or as a release tag does.
    pub fn release(&self, version: &str) -> Option<&Release> {
        let version = version.strip_prefix('v').unwrap_or(version);
        self.versions.iter().find(|rel| rel.version == version)
    }

    /// Says why a release cannot run on Kite version `kite`, or nothing.
    ///
    /// A build from source has no release to place in a range, which
    /// [`requires`] handles.
    pub fn fits(&self, rel: &Release, kite: &str) -> Result<(), String> {
        if let Some(kind) = self.kind()
            && rel.api != kind.api_version()
        {
            return Err(format!(
                "{} {} {} is written to {}, and this Kite reads {}",
                self.kind,
                self.id,
                rel.version,
                rel.api,
                kind.api_version()
            ));
        }
        requires::requires(&self.kind, &self.id, &rel.requires, kite)
    }

    /// The release to install on Kite version `kite`: the version asked for, or
    /// else the newest that is not yanked and fits.
    pub fn pick(&self, want: &str, kite: &str) -> Result<&Release, String> {
        if !self.delisted.is_empty() {
            return Err(format!(
                "{} {} is no longer listed: {}",
                self.kind, self.id, self.delisted
            ));
        }
        if !want.is_empty() {
            let Some(rel) = self.release(want) else {
                return Err(format!(
                    "{} {} has no version {want}; the index lists {}",
                    self.kind,
                    self.id,
                    self.version_list()
                ));
            };
            if rel.yanked {
                return Err(format!(
                    "{} {} {} is yanked and is not installed any more",
                    self.kind, self.id, rel.version
                ));
            }
            self.fits(rel, kite)?;
            return Ok(rel);
        }
        let mut unfit = None;
        for rel in &self.versions {
            if rel.yanked {
                continue;
            }
            match self.fits(rel, kite) {
                Ok(()) => return Ok(rel),
                Err(said) => {
                    if unfit.is_none() {
                        unfit = Some(said);
                    }
                }
            }
        }
        match unfit {
            Some(said) => Err(format!(
                "no version of {} {} works with this Kite: {said}",
                self.kind, self.id
            )),
            None => Err(format!(
                "{} {} has no version to install",
                self.kind, self.id
            )),
        }
    }

    fn version_list(&self) -> String {
        if self.versions.is_empty() {
            return "none".to_owned();
        }
        self.versions
            .iter()
            .map(|rel| rel.version.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Reports whether every word is found in what the index says of the
    /// package, in any language, ignoring case.
    pub fn matches(&self, words: &[&str]) -> bool {
        let mut hay = vec![self.id.clone(), self.kind.clone()];
        hay.extend(self.title.values().cloned());
        hay.extend(self.description.values().cloned());
        hay.extend(self.tags.iter().cloned());
        let text = hay.join("\n").to_lowercase();
        words.iter().all(|word| text.contains(&word.to_lowercase()))
    }

    /// Reports whether a homepage is this package's repository, so that a
    /// package installed from somewhere else is offered an update only when it
    /// is the same project, never because another one shares its name.
    pub fn project_of(&self, homepage: &str) -> bool {
        let home = homepage.trim().trim_end_matches('/').to_lowercase();
        let home = home.strip_suffix(".git").unwrap_or(&home);
        !self.repo.is_empty() && home == format!("https://github.com/{}", self.repo.to_lowercase())
    }
}

/// A title or a description in a language, or in English where the package
/// says nothing in that one.
pub fn text<'a>(words: &'a std::collections::BTreeMap<String, String>, lang: &str) -> &'a str {
    match words.get(lang) {
        Some(text) if !text.is_empty() => text,
        _ => words.get("en").map(String::as_str).unwrap_or(""),
    }
}

/// A theme or a plugin a site has in `themes/` or `plugins/`.
#[derive(Debug, Clone, Default)]
pub struct Installed {
    pub kind: Kind,
    pub name: String,
    pub version: String,
    pub homepage: String,
    /// What an installed plugin does to the site.
    pub grant: Option<lock::Grant>,
}

/// An installed package whose updates come from the index: `kite.lock` records
/// it as installed from there, or it was installed some other way and its
/// homepage is the repository the index names.
#[derive(Debug, Clone)]
pub struct Tracked {
    pub installed: Installed,
    pub app: App,
    /// Its record in `kite.lock`, `None` for one installed some other way.
    pub entry: Option<lock::Entry>,
}

/// Finds, among a site's packages, those the index at `source` is where their
/// updates come from. A package of a listed name that came from another index,
/// or is another project, is not one of them.
pub fn track(
    packages: &[Installed],
    index: &Index,
    file: &lock::File,
    source: &str,
) -> Vec<Tracked> {
    let mut out = Vec::new();
    for package in packages {
        let Some(app) = index.find(package.kind, &package.name) else {
            continue;
        };
        let entry = match file.get(package.kind, &package.name) {
            Some(entry) => {
                if entry.source != source {
                    continue;
                }
                Some(entry.clone())
            }
            None => {
                if !app.project_of(&package.homepage) {
                    continue;
                }
                None
            }
        };
        out.push(Tracked {
            installed: package.clone(),
            app: app.clone(),
            entry,
        });
    }
    out
}

/// How an installed package stands against the index.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// A newer version that works with this Kite.
    pub latest: String,
    /// The installed version is not to be installed any more.
    pub yanked: bool,
    /// Why the package is no longer listed.
    pub delisted: String,
    /// Why no version works with this Kite.
    pub problem: String,
}

impl Tracked {
    /// Compares the installed version with the index, for Kite version `kite`.
    pub fn status(&self, kite: &str) -> Status {
        let mut status = Status {
            delisted: self.app.delisted.clone(),
            ..Status::default()
        };
        if let Some(rel) = self.app.release(&self.installed.version) {
            status.yanked = rel.yanked;
        }
        if !status.delisted.is_empty() {
            return status;
        }
        match self.app.pick("", kite) {
            Err(said) => status.problem = said,
            Ok(rel) => {
                if requires::compare(&rel.version, &self.installed.version) == Ordering::Greater {
                    status.latest = rel.version.clone();
                }
            }
        }
        status
    }

    /// What an installed plugin was agreed to do: its record in `kite.lock`, or
    /// what it does now when it has none.
    pub fn granted(&self) -> lock::Grant {
        if let Some(grant) = self.entry.as_ref().and_then(|entry| entry.granted.clone()) {
            return grant;
        }
        self.installed.grant.clone().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        Index::parse(
            r#"{
                "format": 1,
                "generated": "2026-01-01T00:00:00Z",
                "apps": [
                    {
                        "kind": "theme",
                        "id": "paper",
                        "repo": "me/paper",
                        "homepage": "https://github.com/me/paper",
                        "title": {"en": "Paper", "zh": "纸张"},
                        "description": {"en": "A theme on paper"},
                        "tags": ["blog"],
                        "versions": [
                            {"version": "0.2.0", "api": "kite/v1", "requires": ">=0.5",
                             "archive": {"urls": ["https://x.test/p-0.2.0.zip"], "sha256": "ab", "size": 1}},
                            {"version": "0.1.0", "api": "kite/v1", "requires": ">=0.5",
                             "archive": {"urls": ["https://x.test/p-0.1.0.zip"], "sha256": "cd"}}
                        ]
                    },
                    {"kind": "plugin", "id": "gone", "delisted": "it archived itself",
                     "versions": []}
                ]
            }"#
            .as_bytes(),
        )
        .expect("reads")
    }

    #[test]
    fn an_index_that_names_no_format_is_not_one() {
        assert_eq!(
            Index::parse(br#"{"apps": []}"#).unwrap_err(),
            "not an index of themes and plugins: it names no format"
        );
        assert!(
            Index::parse(b"not json")
                .unwrap_err()
                .starts_with("not an index of themes and plugins: ")
        );
    }

    #[test]
    fn the_newest_version_that_fits_is_the_one_to_install() {
        let index = index();
        let paper = index.find(Kind::Theme, "paper").expect("it is listed");
        let rel = paper.pick("", "0.6.0").expect("a version fits");
        assert_eq!(rel.version, "0.2.0");
        assert_eq!(paper.pick("0.1.0", "0.6.0").unwrap().version, "0.1.0");
        assert_eq!(paper.pick("v0.1.0", "0.6.0").unwrap().version, "0.1.0");
        assert_eq!(
            paper.pick("0.3.0", "0.6.0").unwrap_err(),
            "theme paper has no version 0.3.0; the index lists 0.2.0, 0.1.0"
        );
        assert_eq!(
            paper.pick("", "0.4.0").unwrap_err(),
            "no version of theme paper works with this Kite: theme paper requires Kite >=0.5, \
             and this is Kite 0.4.0; install a Kite in that range, or a version of the theme made for this one"
        );
    }

    #[test]
    fn a_package_that_is_no_longer_listed_says_why() {
        let index = index();
        let gone = index.find(Kind::Plugin, "gone").expect("it is listed");
        assert_eq!(
            gone.pick("", "0.6.0").unwrap_err(),
            "plugin gone is no longer listed: it archived itself"
        );
    }

    #[test]
    fn a_package_written_to_another_contract_is_refused() {
        let mut index = index();
        index.apps[0].versions[0].api = "kite/v2".to_owned();
        let paper = &index.apps[0];
        assert_eq!(
            paper.pick("0.2.0", "0.6.0").unwrap_err(),
            "theme paper 0.2.0 is written to kite/v2, and this Kite reads kite/v1"
        );
    }

    #[test]
    fn what_the_index_says_of_a_package_is_searched_in_every_language() {
        let index = index();
        let paper = index.find(Kind::Theme, "paper").unwrap();
        assert!(paper.matches(&["paper"]));
        assert!(paper.matches(&["PAPER", "blog"]));
        assert!(
            paper.matches(&["纸张"]),
            "a title in another language counts"
        );
        assert!(!paper.matches(&["plugin"]));
    }

    #[test]
    fn a_title_is_the_language_asked_for_and_english_when_it_has_none() {
        let index = index();
        let paper = index.find(Kind::Theme, "paper").unwrap();
        assert_eq!(text(&paper.title, "zh"), "纸张");
        assert_eq!(text(&paper.title, "fr"), "Paper");
    }

    #[test]
    fn an_installed_package_is_tracked_when_the_index_is_where_it_came_from() {
        let index = index();
        let paper = index.find(Kind::Theme, "paper").unwrap().clone();
        let packages = vec![
            Installed {
                kind: Kind::Theme,
                name: "paper".to_owned(),
                version: "0.1.0".to_owned(),
                homepage: paper.homepage.clone(),
                grant: None,
            },
            Installed {
                kind: Kind::Theme,
                name: "mine".to_owned(),
                version: "1.0.0".to_owned(),
                ..Installed::default()
            },
        ];
        let mut file = lock::File::default();
        file.themes.insert(
            "paper".to_owned(),
            lock::Entry {
                version: "0.1.0".to_owned(),
                source: "https://x.test/index.json".to_owned(),
                ..lock::Entry::default()
            },
        );
        let tracked = track(&packages, &index, &file, "https://x.test/index.json");
        assert_eq!(tracked.len(), 1, "only the package this index lists");
        assert_eq!(tracked[0].status("0.6.0").latest, "0.2.0");
        assert!(tracked[0].status("0.6.0").problem.is_empty());

        assert!(
            track(&packages, &index, &file, "https://other.test/index.json").is_empty(),
            "a package from another index is not this index's to update"
        );

        // A package installed some other way is tracked only when its homepage
        // is the repository the index names.
        let foreign = vec![Installed {
            kind: Kind::Theme,
            name: "paper".to_owned(),
            version: "0.1.0".to_owned(),
            homepage: "https://github.com/someone/else".to_owned(),
            grant: None,
        }];
        assert!(
            track(
                &foreign,
                &index,
                &lock::File::default(),
                "https://x.test/index.json"
            )
            .is_empty(),
            "another project of the same name is not this package"
        );
        let tracked = track(
            &packages,
            &index,
            &lock::File::default(),
            "https://x.test/index.json",
        );
        assert!(
            tracked[0].entry.is_none(),
            "it came from somewhere else, so the lock records nothing about it"
        );
    }

    #[test]
    fn an_installed_version_is_yanked_when_the_index_says_so() {
        let mut index = index();
        index.apps[0].versions[1].yanked = true;
        let file = lock::File::default();
        let packages = vec![Installed {
            kind: Kind::Theme,
            name: "paper".to_owned(),
            version: "0.1.0".to_owned(),
            homepage: "https://github.com/me/paper".to_owned(),
            grant: None,
        }];
        let tracked = track(&packages, &index, &file, "https://x.test/index.json");
        let status = tracked[0].status("0.6.0");
        assert!(status.yanked);
        assert_eq!(status.latest, "0.2.0");
    }
}
