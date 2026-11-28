//! What a site has installed from an index, and where it came from.
//!
//! `kite.lock` sits at the root of a project and records two things: the Kite
//! release the project builds with, and one entry per theme and plugin that came
//! from an index. The files themselves stay under `themes/` and `plugins/`, so a
//! build never needs the network; the lock only says enough to offer an update,
//! to notice that an installed package was changed by hand, and to ask again
//! before a plugin's update does more than its owner agreed to.
//!
//! Reading it is forgiving on purpose: a key this Kite does not know is kept, so
//! that a lock written by a later Kite is not silently emptied by an older one
//! that installs a theme beside it.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::archive;
use crate::kind::Kind;

/// The lock file, at the root of a project.
pub const NAME: &str = "kite.lock";

/// The format of the lock file this Kite reads.
pub const VERSION: i64 = 1;

/// A project's lock file.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct File {
    #[serde(rename = "lockfileVersion", default)]
    pub lockfile_version: i64,
    /// The release the project builds with, which `kitew` runs.
    #[serde(default)]
    pub kite: Option<Pin>,
    #[serde(default)]
    pub themes: BTreeMap<String, Entry>,
    #[serde(default)]
    pub plugins: BTreeMap<String, Entry>,
    /// The keys this Kite does not know, kept so that writing the file never
    /// drops what a later one records.
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_yaml::Value>,
}

/// The Kite release a project builds with.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Pin {
    #[serde(default)]
    pub version: String,
    /// The sha256 of the release's `checksums.txt`, as `sha256:<hex>`, which
    /// `kitew` checks the list against before it trusts it.
    #[serde(default)]
    pub checksums: String,
}

/// One package installed from an index.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub version: String,
    /// The index it was installed from.
    #[serde(default)]
    pub source: String,
    /// The address of its archive in that index, and the archive's sha256, as
    /// `sha256:<hex>`.
    #[serde(default)]
    pub resolved: String,
    #[serde(default)]
    pub checksum: String,
    /// The digest of the files it installed.
    #[serde(default)]
    pub tree: String,
    /// What a plugin's site owner agreed it may do.
    #[serde(default)]
    pub granted: Option<Grant>,
}

/// What a plugin does to a site: the pieces of code it puts on pages, the other
/// sites those have a reader's browser load from, and the hooks it runs while
/// the site is built.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Grant {
    #[serde(default)]
    pub inject: i64,
    #[serde(default)]
    pub loads: Vec<String>,
    #[serde(default)]
    pub hooks: Vec<String>,
}

impl File {
    /// The entry for a theme or a plugin, by its name.
    pub fn get(&self, kind: Kind, name: &str) -> Option<&Entry> {
        self.section(kind).get(name)
    }

    /// Records a package.
    pub fn set(&mut self, kind: Kind, name: &str, entry: Entry) {
        let section = match kind {
            Kind::Plugin => &mut self.plugins,
            Kind::Theme => &mut self.themes,
        };
        section.insert(name.to_owned(), entry);
    }

    /// Forgets a package, and reports whether there was one to forget.
    /// What was recorded for it, or nothing for a package installed some other
    /// way: the studio takes a package away by forgetting it here.
    #[allow(dead_code)] // removing a package is the next half of this file
    pub fn delete(&mut self, kind: Kind, name: &str) -> bool {
        let section = match kind {
            Kind::Plugin => &mut self.plugins,
            Kind::Theme => &mut self.themes,
        };
        section.remove(name).is_some()
    }

    fn section(&self, kind: Kind) -> &BTreeMap<String, Entry> {
        match kind {
            Kind::Plugin => &self.plugins,
            Kind::Theme => &self.themes,
        }
    }

    /// Reports whether the file records nothing, so that it need not be kept.
    /// Whether the file records nothing at all, which is when it is not kept.
    #[allow(dead_code)] // written by the removal that is not ported yet
    pub fn is_empty(&self) -> bool {
        self.kite.is_none()
            && self.themes.is_empty()
            && self.plugins.is_empty()
            && self.other.is_empty()
    }

    /// The file as it is written: the same records always make the same bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = String::from(HEADER);
        out.push_str(&format!("lockfileVersion: {}\n", self.lockfile_version));
        if let Some(pin) = &self.kite {
            out.push_str("kite:\n");
            out.push_str(&format!("  version: {}\n", scalar(&pin.version)));
            if !pin.checksums.is_empty() {
                out.push_str(&format!("  checksums: {}\n", scalar(&pin.checksums)));
            }
        }
        for (key, entries) in [("themes", &self.themes), ("plugins", &self.plugins)] {
            if entries.is_empty() {
                continue;
            }
            out.push_str(&format!("{key}:\n"));
            for (name, entry) in entries {
                out.push_str(&format!("  {}:\n", scalar(name)));
                write_entry(&mut out, entry, 4);
            }
        }
        for (key, value) in &self.other {
            // Another Kite's record, written back as it came.
            out.push_str(&format!("{}:\n", scalar(key)));
            if let Ok(text) = serde_yaml::to_string(value) {
                for line in text.lines() {
                    out.push_str("  ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
        out.into_bytes()
    }
}

/// What the file is, to whoever opens it.
const HEADER: &str = "# Written by Kite: the Kite release this site builds with, which kitew\n\
# runs, and where each theme and plugin installed from an index came from.\n\
# Their files are in themes/ and plugins/.\n";

/// One package's record, at an indent of `pad` spaces.
fn write_entry(out: &mut String, entry: &Entry, pad: usize) {
    let spaces = " ".repeat(pad);
    for (key, value) in [
        ("version", &entry.version),
        ("source", &entry.source),
        ("resolved", &entry.resolved),
        ("checksum", &entry.checksum),
        ("tree", &entry.tree),
    ] {
        out.push_str(&format!("{spaces}{key}: {}\n", scalar(value)));
    }
    let Some(grant) = &entry.granted else {
        return;
    };
    out.push_str(&format!("{spaces}granted:\n"));
    let inner = " ".repeat(pad + 2);
    out.push_str(&format!("{inner}inject: {}\n", grant.inject));
    write_list(out, "loads", &grant.loads, pad + 2);
    write_list(out, "hooks", &grant.hooks, pad + 2);
}

fn write_list(out: &mut String, key: &str, items: &[String], pad: usize) {
    let spaces = " ".repeat(pad);
    if items.is_empty() {
        out.push_str(&format!("{spaces}{key}: []\n"));
        return;
    }
    out.push_str(&format!("{spaces}{key}:\n"));
    let bullet = " ".repeat(pad + 2);
    for item in items {
        out.push_str(&format!("{bullet}- {}\n", scalar(item)));
    }
}

/// A value as YAML writes it: plain when it can be, quoted when it would be
/// read as something else.
fn scalar(value: &str) -> String {
    let looks_like_a_value = matches!(
        value.to_ascii_lowercase().as_str(),
        "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
    ) || value.parse::<f64>().is_ok()
        || value.parse::<i64>().is_ok();
    let needs_quotes = value.is_empty()
        || looks_like_a_value
        || value.starts_with([
            '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%',
            '@', '`',
        ])
        || value.ends_with(' ')
        || value.contains(": ")
        || value.contains(" #")
        || value.contains('\n')
        || value.contains('\t');
    if !needs_quotes {
        return value.to_owned();
    }
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The digest of a package's files: each file's sha256 and path, in path order,
/// as `sha256sum` prints them, hashed again, as `sha256:<hex>`.
///
/// Line endings are read as `\n`, so a checkout that turned them into `\r\n`, as
/// Git does on Windows, still matches the files that were installed.
pub fn tree(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut digest = Sha256::new();
    for (name, data) in files {
        if archive::ignored(name) {
            continue;
        }
        let data = without_carriage_returns(data);
        let sum = Sha256::digest(&data);
        digest.update(format!("{sum:x}  {name}\n").as_bytes());
    }
    format!("sha256:{:x}", digest.finalize())
}

/// A file's bytes with `\r\n` read as `\n`, so that a checkout on Windows
/// matches the files that were installed.
fn without_carriage_returns(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut at = 0;
    while at < data.len() {
        if data[at] == b'\r' && data.get(at + 1) == Some(&b'\n') {
            out.push(b'\n');
            at += 2;
            continue;
        }
        out.push(data[at]);
        at += 1;
    }
    out
}

/// The [`tree`] of the files in an installed package's directory.
pub fn tree_of(dir: &Path) -> std::io::Result<String> {
    let mut files = BTreeMap::new();
    walk(dir, dir, &mut files)?;
    Ok(tree(&files))
}

fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            walk(root, &path, files)?;
            continue;
        }
        if !entry.file_type()?.is_file() {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        files.insert(rel, std::fs::read(&path)?);
    }
    Ok(())
}

/// How the lock writes an archive's sha256, given in hex.
pub fn checksum(hex: &str) -> String {
    format!("sha256:{hex}")
}

impl Grant {
    /// What this grant does that the one already given did not: each new site
    /// and hook, and more code injected. Empty when it asks for nothing more.
    pub fn exceeds(&self, granted: &Grant) -> Vec<String> {
        let mut more = Vec::new();
        for host in &self.loads {
            if !granted.loads.contains(host) {
                more.push(format!("loads from {host}"));
            }
        }
        for hook in &self.hooks {
            if !granted.hooks.contains(hook) {
                more.push(format!("runs {hook}"));
            }
        }
        if self.inject > granted.inject {
            more.push(format!(
                "injects {} pieces of code, not {}",
                self.inject, granted.inject
            ));
        }
        more
    }
}

/// Reads a project's lock file. A project without one has an empty one.
pub fn read(root: &Path) -> anyhow::Result<File> {
    match std::fs::read(root.join(NAME)) {
        Ok(data) => parse(&data).map_err(|err| anyhow::anyhow!("{err}")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(File {
            lockfile_version: VERSION,
            ..File::default()
        }),
        Err(err) => Err(anyhow::anyhow!("{NAME}: {err}")),
    }
}

/// Reads a lock file's bytes.
pub fn parse(data: &[u8]) -> Result<File, String> {
    // A lock file is YAML, and one written by an editor on Windows may start
    // with a byte order mark; see [`kite_site::yaml::strip_bom`].
    let text = String::from_utf8_lossy(data);
    let mut file: File = serde_yaml::from_str(kite_site::yaml::strip_bom(&text))
        .map_err(|err| format!("{NAME}: {err}"))?;
    match file.lockfile_version {
        version if version > VERSION => {
            return Err(format!(
                "{NAME} is format {version}, and this Kite reads format {VERSION}; upgrade Kite"
            ));
        }
        0 => file.lockfile_version = VERSION,
        _ => {}
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_without_a_lock_has_an_empty_one() {
        let root = std::env::temp_dir().join(format!("kite-lock-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = read(&root).expect("a project without a lock reads");
        assert_eq!(file.lockfile_version, VERSION);
        assert!(file.is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_entry_says_where_a_package_came_from() {
        let file = parse(
            b"lockfileVersion: 1\n\
              themes:\n\
              \x20\x20paper:\n\
              \x20\x20\x20\x20version: 0.2.0\n\
              \x20\x20\x20\x20source: https://example.test/index.json\n\
              \x20\x20\x20\x20resolved: https://example.test/paper-0.2.0.zip\n\
              \x20\x20\x20\x20checksum: sha256:ab\n\
              \x20\x20\x20\x20tree: sha256:cd\n",
        )
        .expect("reads");
        let entry = file.get(Kind::Theme, "paper").expect("it is recorded");
        assert_eq!(entry.version, "0.2.0");
        assert_eq!(entry.source, "https://example.test/index.json");
        assert!(file.get(Kind::Plugin, "paper").is_none());
    }

    #[test]
    fn a_key_this_kite_does_not_know_is_kept() {
        let file = parse(b"lockfileVersion: 1\nfuture:\n  kept: true\n").expect("reads");
        assert!(file.other.contains_key("future"));
    }

    #[test]
    fn a_lock_of_a_later_format_is_refused_rather_than_emptied() {
        let said = parse(b"lockfileVersion: 2\n").unwrap_err();
        assert_eq!(
            said,
            "kite.lock is format 2, and this Kite reads format 1; upgrade Kite"
        );
        assert_eq!(
            parse(b"").unwrap().lockfile_version,
            VERSION,
            "a file that names no format is this one"
        );
    }

    #[test]
    fn a_lock_with_a_byte_order_mark_is_read() {
        // A mark ends the document for `serde_yaml` and is a signature for Go's
        // reader; a lock written by an editor on Windows has to be either.
        let file = parse(
            b"\xEF\xBB\xBFlockfileVersion: 1\nthemes:\n  paper:\n    version: 1.0.0\n    source: https://example.com/paper\n",
        )
        .unwrap();
        assert_eq!(file.lockfile_version, VERSION);
        assert_eq!(file.themes.len(), 1);
    }
}
