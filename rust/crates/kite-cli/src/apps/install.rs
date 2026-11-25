//! Installing a package: checking it is what the index says it is, and putting
//! it where a site loads it from.
//!
//! A package arrives as bytes somebody else chose, so it is checked before it is
//! written: its archive has to be the one the index names by sha256, its
//! manifest has to be one this Kite can read, and the name and version inside it
//! have to be the ones that were asked for. Only then are its files written, and
//! its origin recorded in `kite.lock`, which is what makes an update possible
//! without asking the index what is installed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::apps::client::{Client, Fault, Problem};
use crate::apps::{App, Release, sign};
use crate::archive;
use crate::kind::Kind;
use crate::lock;
use crate::plugin;
use crate::requires;
use crate::theme;

/// The most a package may take unpacked, and the most files it may hold. A
/// theme and a plugin are held to the same bounds, as on the Go side: both are
/// a folder of templates and assets a site cannot work without.
pub const MAX_SIZE: u64 = 128 << 20;
pub const MAX_FILES: usize = 5000;

/// Where a package the index lists installs to, relative to the project root.
pub fn dir(kind: Kind, name: &str) -> PathBuf {
    Path::new(kind.dir()).join(name)
}

/// The client a project installs with: the index it names, or the one
/// `KITE_APPS_URL` names, or else Kite's own; signed with the key it names, or
/// `KITE_APPS_KEY`, or else Kite's own, since a mirror of Kite's index needs no
/// key of its own.
pub fn client_for(root: Option<&Path>, index: &str, key: &str) -> Result<Client, String> {
    let urls = if !index.is_empty() {
        vec![index.to_owned()]
    } else if let Some(url) = std::env::var("KITE_APPS_URL")
        .ok()
        .filter(|url| !url.is_empty())
    {
        vec![url]
    } else {
        crate::apps::INDEXES
            .iter()
            .map(|url| (*url).to_owned())
            .collect()
    };
    let key = if key.is_empty() {
        std::env::var("KITE_APPS_KEY").unwrap_or_default()
    } else {
        key.to_owned()
    };
    let key = if key.is_empty() {
        sign::KEY.to_owned()
    } else {
        key
    };
    let key = sign::PublicKey::parse(&key).map_err(|err| format!("the key of the index: {err}"))?;
    let cache = match root {
        Some(root) => Some(root.join(".kite").join("cache").join("apps")),
        None => user_cache().map(|dir| dir.join("kite").join("apps")),
    };
    Ok(Client::new(urls, cache, key))
}

/// Where a fetch for no project in particular is kept.
fn user_cache() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
}

/// A theme's name is a directory under `themes/`, and a plugin's id is lowercase
/// words joined by `-`: both are names this module installs under.
pub use crate::kind::valid_theme_name;

/// Checks a theme's files the way a site checks a theme it loads, and that it
/// can be installed under the name it gives itself.
pub fn check_theme(files: &BTreeMap<String, Vec<u8>>) -> Result<theme::Manifest, String> {
    let text = std::str::from_utf8(
        files
            .get(theme::MANIFEST)
            .ok_or_else(|| format!("theme: {} is missing", theme::MANIFEST))?,
    )
    .map_err(|err| format!("theme: {}: {err}", theme::MANIFEST))?;
    let manifest =
        theme::parse(text).map_err(|err| format!("theme: {}: {err}", theme::MANIFEST))?;
    if manifest.name.is_empty() {
        return Err(format!("theme: name is required in {}", theme::MANIFEST));
    }
    if !manifest.supports_static() {
        return Err("the theme says it cannot be built into a static site".to_owned());
    }
    let name = manifest.name.as_str();
    if name == theme::BUILTIN {
        return Err(format!(
            "the name {name} belongs to the theme built into Kite; the theme needs a name of its own"
        ));
    }
    if !valid_theme_name(name) {
        return Err(format!(
            "the theme is named {name:?}, and a name has to be usable as a directory: letters, digits, dots, - and _"
        ));
    }
    requires::requires("theme", name, &manifest.requires, kite_core::VERSION)?;
    Ok(manifest)
}

/// Checks a plugin's files the way a site checks a plugin it loads.
pub fn check_plugin(files: &BTreeMap<String, Vec<u8>>) -> Result<plugin::Manifest, String> {
    let text = std::str::from_utf8(
        files
            .get(plugin::MANIFEST)
            .ok_or_else(|| format!("plugin: {} is missing", plugin::MANIFEST))?,
    )
    .map_err(|err| format!("plugin: {}: {err}", plugin::MANIFEST))?;
    plugin::check(text)
}

/// A release fetched from the index and checked the way installing it checks
/// what it installs, with the origin `kite.lock` records.
pub struct Package {
    pub kind: Kind,
    pub id: String,
    pub version: String,
    pub files: BTreeMap<String, Vec<u8>>,
    /// What a plugin does to a site, which its owner is told before it runs.
    pub grant: Option<lock::Grant>,
}

/// Downloads a release and checks that it is the package the index says it is.
pub fn fetch(client: &Client, app: &App, release: &Release) -> Result<Package, Problem> {
    let kind = app.kind().ok_or_else(|| {
        Problem::from(
            Fault::Other,
            format!("{} is not a theme or a plugin", app.kind),
        )
    })?;
    let data = client.archive(release)?;
    let files = archive::unpack(
        data.as_slice(),
        kind.as_str(),
        kind.manifest(),
        MAX_SIZE,
        MAX_FILES,
    )
    .map_err(|said| {
        Problem::from(
            Fault::Other,
            format!("{} {} {}: {said}", app.kind, app.id, release.version),
        )
    })?;
    let (name, version, grant) = match kind {
        Kind::Plugin => {
            let manifest =
                check_plugin(&files).map_err(|said| Problem::from(Fault::Other, said))?;
            let grant = manifest.grant();
            (manifest.id, manifest.version, Some(grant))
        }
        Kind::Theme => {
            let manifest = check_theme(&files).map_err(|said| Problem::from(Fault::Other, said))?;
            (manifest.name, manifest.version, None)
        }
    };
    if name != app.id || version != release.version {
        return Err(Problem::from(
            Fault::Other,
            format!(
                "the archive of {} {} {} holds {name} {version} instead",
                app.kind, app.id, release.version
            ),
        ));
    }
    Ok(Package {
        kind,
        id: app.id.clone(),
        version: release.version.clone(),
        files,
        grant,
    })
}

impl Package {
    /// The record `kite.lock` keeps of where this package came from.
    pub fn entry(&self, client: &Client, release: &Release) -> lock::Entry {
        lock::Entry {
            version: self.version.clone(),
            source: client.source().to_owned(),
            resolved: release.archive.urls.first().cloned().unwrap_or_default(),
            checksum: lock::checksum(&release.archive.sha256),
            tree: lock::tree(&self.files),
            granted: self.grant.clone(),
        }
    }
}

/// Writes a package's files and records where they came from: the change that
/// installs it, over an installed one of its name when `replace`.
///
/// A package may not overwrite a file outside its own folder, and takes no for an
/// answer when one of its name is already installed and it was not asked to
/// replace it.
pub fn put(
    root: &Path,
    pkg: &Package,
    replace: bool,
    client: &Client,
    release: &Release,
) -> Result<(), String> {
    let dir = dir(pkg.kind, &pkg.id);
    let target = root.join(&dir);
    if pkg.files.is_empty() {
        return Err(format!("{} {} has no files", pkg.kind.as_str(), pkg.id));
    }
    for name in pkg.files.keys() {
        if !archive::valid_path(name) || name == "." {
            return Err(format!("{} {} file {name:?}", pkg.kind.as_str(), pkg.id));
        }
    }
    let old = files_of(&target);
    if !old.is_empty() && !replace {
        return Err(format!(
            "{} {} is already installed",
            pkg.kind.as_str(),
            pkg.id
        ));
    }
    for (name, data) in &pkg.files {
        let file = target.join(name);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::write(&file, data).map_err(|err| format!("{}/{name}: {err}", dir.display()))?;
    }
    // The files of the version being replaced that the new one does not have are
    // the only way an update leaves a template nothing loads.
    for name in &old {
        if pkg.files.contains_key(name) {
            continue;
        }
        let _ = std::fs::remove_file(target.join(name));
    }
    remove_empty_dirs(&target);

    let mut file = lock::read(root).map_err(|err| err.to_string())?;
    file.set(pkg.kind, &pkg.id, pkg.entry(client, release));
    crate::apps::client::write_file(&root.join(lock::NAME), &file.bytes())
        .map_err(|err| format!("{}: {err}", lock::NAME))
}

/// The files under a package's folder, by their names inside it.
fn files_of(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect(dir, dir, &mut out);
    out.sort();
    out
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, out);
        } else if let Ok(name) = path.strip_prefix(root) {
            out.push(name.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Removes the folders an update left empty, so that a package with no files
/// left is not still there.
fn remove_empty_dirs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_empty_dirs(&path);
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// The themes a site has installed, by name, with what their manifests say.
///
/// A theme whose manifest cannot be read is still one the site has: it is
/// listed with no version rather than left out, since the studio's job is to say
/// what the site has, warts and all.
pub fn installed_themes(root: &Path) -> Vec<crate::apps::Installed> {
    let Ok(entries) = std::fs::read_dir(root.join(theme::DIR)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == theme::BUILTIN || !entry.path().is_dir() {
            continue;
        }
        let mut installed = crate::apps::Installed {
            kind: Kind::Theme,
            name: name.clone(),
            ..crate::apps::Installed::default()
        };
        if let Ok(text) = std::fs::read_to_string(entry.path().join(theme::MANIFEST))
            && let Ok(manifest) = theme::parse(&text)
        {
            installed.version = manifest.version;
            installed.homepage = manifest.homepage;
        }
        out.push(installed);
    }
    out.sort_by(|one, other| one.name.cmp(&other.name));
    out
}

/// The plugins a site has installed, by id, with what their manifests say and
/// what they ask to do.
pub fn installed_plugins(root: &Path) -> Vec<crate::apps::Installed> {
    let mut out = Vec::new();
    for id in plugin::installed(root) {
        let mut installed = crate::apps::Installed {
            kind: Kind::Plugin,
            name: id.clone(),
            ..crate::apps::Installed::default()
        };
        if let Ok(manifest) = plugin::manifest(&root.join(plugin::DIR).join(&id)) {
            installed.version = manifest.version.clone();
            installed.homepage = manifest.homepage.clone();
            installed.grant = Some(manifest.grant());
        }
        out.push(installed);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_written_where_its_kind_says() {
        assert_eq!(
            dir(Kind::Theme, "paper")
                .to_string_lossy()
                .replace('\\', "/"),
            "themes/paper"
        );
        assert_eq!(
            dir(Kind::Plugin, "search")
                .to_string_lossy()
                .replace('\\', "/"),
            "plugins/search"
        );
    }

    #[test]
    fn installing_writes_the_files_and_the_lock_and_replacing_takes_the_old_ones_away() {
        let root = std::env::temp_dir().join(format!("kite-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let client = client_for(Some(&root), "https://example.test/index.json", "").unwrap();
        let release = Release {
            version: "0.1.0".to_owned(),
            archive: crate::apps::Archive {
                urls: vec!["https://example.test/paper.zip".to_owned()],
                sha256: "a".repeat(64),
                size: 1,
            },
            ..Release::default()
        };
        let first = Package {
            kind: Kind::Theme,
            id: "paper".to_owned(),
            version: "0.1.0".to_owned(),
            files: BTreeMap::from([
                (
                    "theme.yaml".to_owned(),
                    b"name: paper\nversion: 0.1.0\n".to_vec(),
                ),
                ("layouts/post.html".to_owned(), b"one".to_vec()),
            ]),
            grant: None,
        };
        put(&root, &first, false, &client, &release).expect("installs");
        assert_eq!(
            std::fs::read_to_string(root.join("themes/paper/layouts/post.html")).unwrap(),
            "one"
        );
        let lock = std::fs::read_to_string(root.join("kite.lock")).unwrap();
        assert!(lock.contains("themes:\n  paper:\n"), "{lock}");
        assert!(lock.contains("    version: 0.1.0\n"), "{lock}");
        assert!(
            put(&root, &first, false, &client, &release).is_err(),
            "installing over one that is there needs replace"
        );

        let second = Package {
            kind: Kind::Theme,
            id: "paper".to_owned(),
            version: "0.2.0".to_owned(),
            files: BTreeMap::from([(
                "theme.yaml".to_owned(),
                b"name: paper\nversion: 0.2.0\n".to_vec(),
            )]),
            grant: None,
        };
        let next = Release {
            version: "0.2.0".to_owned(),
            ..release.clone()
        };
        put(&root, &second, true, &client, &next).expect("replaces");
        assert!(
            !root.join("themes/paper/layouts/post.html").exists(),
            "a file the new version does not have is taken away"
        );
        assert!(
            root.join("themes/paper/theme.yaml").exists(),
            "and one it has is written"
        );
        let lock = std::fs::read_to_string(root.join("kite.lock")).unwrap();
        assert!(lock.contains("    version: 0.2.0\n"), "{lock}");
        std::fs::remove_dir_all(&root).ok();
    }
}
