//! Writing a theme or a plugin into the project, and recording where it came
//! from: the store half of an install and of a removal.
//!
//! The Go side sends both through its file store as a change set, so that the
//! git publisher stages a theme the way it stages a post. There is no change
//! set here yet -- the publisher stages whole trees rather than named files
//! (see `publish`) -- but the rules the store enforces are the same ones, and
//! they live here rather than in the two handlers that install a package:
//!
//! * a package's name is one directory, never a path;
//! * it may not overwrite a file outside its own folder;
//! * it takes no for an answer when one of its name is already installed and it
//!   was not asked to replace it;
//! * a folder that is a symbolic link, or a file, is refused rather than
//!   written through, since its contents belong to wherever they are;
//! * `kite.lock` follows what was written, and goes when nothing is left in it.
//!
//! The sentences are the Go store's, because they reach a client through the
//! API, where both implementations answer one request. [`Refusal`] therefore
//! carries the Go side's `content: ` prefixes and the three statuses the API
//! gives them.

use std::collections::BTreeMap;
use std::path::Path;

use crate::archive;
use crate::kind::Kind;
use crate::lock;

/// The prefix an invalid package is answered with, which is a 400.
const INVALID: &str = "content: invalid: ";

/// The prefix a package that is not there is answered with, which is a 404.
const NOT_FOUND: &str = "content: not found: ";

/// The change that installs a package: its files, over an installed one of its
/// name when `replace`.
pub struct Put<'a> {
    pub kind: Kind,
    pub name: &'a str,
    /// Every file, named by its path inside the package's directory.
    pub files: &'a BTreeMap<String, Vec<u8>>,
    /// Whether an installed one of the same name may be taken over. A file the
    /// old one had and the new one lacks is removed.
    pub replace: bool,
    /// Where it came from, when that was an index. `None` is a package from an
    /// uploaded archive or a folder: it came from nowhere Kite can look for its
    /// updates, and what an earlier copy recorded is dropped.
    pub origin: Option<lock::Entry>,
}

/// Why the store refused a package, in the three shapes the API answers
/// differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// What the request asked for is not a package this store can hold: a 400.
    Invalid(String),
    /// The package the request names is not there: a 404.
    NotFound(String),
    /// The store itself failed: a 500, whose detail goes to the log rather than
    /// to the client, because it may name paths on this machine.
    Other(String),
}

impl Refusal {
    /// The message without the store's `content:` prefix, for the callers that
    /// speak for a command rather than for the API.
    #[allow(dead_code)] // the commands that remove a package are the next port
    pub fn plain(&self) -> &str {
        match self {
            Refusal::Invalid(said) => said.strip_prefix(INVALID).unwrap_or(said),
            Refusal::NotFound(said) => said.strip_prefix(NOT_FOUND).unwrap_or(said),
            Refusal::Other(said) => said,
        }
    }
}

/// Writes a package's files and records where it came from.
pub fn put(root: &Path, op: &Put<'_>) -> Result<(), Refusal> {
    named(op.kind, op.name)?;
    let kind = op.kind.as_str();
    if op.files.is_empty() {
        return Err(invalid(&format!("{kind} {} has no files", op.name)));
    }
    for name in op.files.keys() {
        // A name is one path inside the package, never one that steps out of it.
        if !archive::valid_path(name) {
            return Err(invalid(&format!("{kind} file {name:?}")));
        }
    }

    let slash = slash_of(op.kind, op.name);
    let old = files_in(root, op.kind, op.name)?;
    if !old.is_empty() && !op.replace {
        return Err(invalid(&format!("{kind} {} is already installed", op.name)));
    }

    for (name, data) in op.files {
        let rel = format!("{slash}/{name}");
        crate::settings::write_atomically(root, &rel, data)
            .map_err(|err| Refusal::Other(format!("file store: write {rel}: {err}")))?;
    }
    // The files of the version being replaced that the new one does not have
    // are the only way an update leaves a template nothing loads.
    for name in &old {
        if op.files.contains_key(name) {
            continue;
        }
        let rel = format!("{slash}/{name}");
        match std::fs::remove_file(root.join(&rel)) {
            Ok(()) => {}
            // The store's removal forgives a file that is already gone: a
            // package taken away twice is the same package taken away.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(Refusal::Other(format!("file store: remove {rel}: {err}"))),
        }
    }
    prune_empty(&root.join(&slash));
    record(root, op.kind, op.name, op.origin.clone())
}

/// Removes a package and the record of where it came from.
///
/// A theme that is in use is not refused here: that is the API's judgement,
/// made against the configuration, and the command that removes a theme makes
/// the same one before it asks the store. The store removes what it is asked
/// to remove.
pub fn remove(root: &Path, kind: Kind, name: &str) -> Result<(), Refusal> {
    named(kind, name)?;
    let slash = slash_of(kind, name);
    let target = root.join(&slash);
    let info = match std::fs::symlink_metadata(&target) {
        Ok(info) => info,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(Refusal::NotFound(format!(
                "{NOT_FOUND}{} {name}",
                kind.as_str()
            )));
        }
        Err(err) => return Err(Refusal::Other(err.to_string())),
    };
    // A link to a package kept elsewhere is removed itself, leaving what it
    // pointed at alone: its files belong to wherever that is.
    if info.file_type().is_symlink() || !info.is_dir() {
        std::fs::remove_file(&target)
            .map_err(|err| Refusal::Other(format!("file store: remove {slash}: {err}")))?;
    } else {
        std::fs::remove_dir_all(&target)
            .map_err(|err| Refusal::Other(format!("file store: remove {slash}: {err}")))?;
    }
    record(root, kind, name, None)
}

/// Checks the name a package is installed under, which is the directory it
/// lives in and so may not be a path.
fn named(kind: Kind, name: &str) -> Result<(), Refusal> {
    let fine = match kind {
        Kind::Theme => crate::kind::valid_theme_name(name),
        Kind::Plugin => crate::kind::valid_plugin_id(name),
    };
    if fine {
        return Ok(());
    }
    Err(invalid(&match kind {
        Kind::Theme => format!("theme name {name:?}"),
        Kind::Plugin => format!("plugin id {name:?}"),
    }))
}

/// A package's directory, written with the slashes the API spells it with.
fn slash_of(kind: Kind, name: &str) -> String {
    format!("{}/{name}", kind.dir())
}

/// Refuses a package in the store's words, which the API answers with a 400.
fn invalid(said: &str) -> Refusal {
    Refusal::Invalid(format!("{INVALID}{said}"))
}

/// The files of an installed package, by their names inside it.
///
/// A package's directory that is a link, or that is not a directory at all, is
/// refused rather than written through.
fn files_in(root: &Path, kind: Kind, name: &str) -> Result<Vec<String>, Refusal> {
    let slash = slash_of(kind, name);
    let target = root.join(&slash);
    match std::fs::symlink_metadata(&target) {
        Ok(info) if info.file_type().is_symlink() => Err(invalid(&format!(
            "{slash} links to a {} kept elsewhere; change it there",
            kind.as_str()
        ))),
        Ok(info) if !info.is_dir() => Err(invalid(&format!(
            "{slash} is a file, not a {}",
            kind.as_str()
        ))),
        Ok(_) => {
            let mut out = Vec::new();
            collect(&target, &target, &mut out);
            out.sort();
            Ok(out)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(Refusal::Other(err.to_string())),
    }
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

/// Removes the folders a replacement left empty, so that a package with no
/// files left is not still there.
fn prune_empty(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            prune_empty(&path);
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Keeps `kite.lock` in step with an installed package: an install from an
/// index is recorded, and any other install, or a removal, drops the package's
/// record.
///
/// A lock nothing was recorded in is not written, and one that ends up with
/// nothing in it is removed: an upload that replaces nothing leaves the file
/// exactly as it was, down to not existing.
fn record(root: &Path, kind: Kind, name: &str, origin: Option<lock::Entry>) -> Result<(), Refusal> {
    let mut file = lock::read(root).map_err(|err| {
        Refusal::Other(format!(
            "file store: {err}; fix the file, or delete it to forget where packages came from"
        ))
    })?;
    match origin {
        None => {
            if !file.delete(kind, name) {
                return Ok(());
            }
        }
        Some(entry) => file.set(kind, name, entry),
    }
    write_lock(root, &file)
}

/// Writes `kite.lock`, or removes it when nothing is left in it.
fn write_lock(root: &Path, file: &lock::File) -> Result<(), Refusal> {
    if file.is_empty() {
        match std::fs::remove_file(root.join(lock::NAME)) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(Refusal::Other(format!(
                    "file store: remove {}: {err}",
                    lock::NAME
                )));
            }
        }
        return Ok(());
    }
    crate::settings::write_atomically(root, lock::NAME, &file.bytes())
        .map_err(|err| Refusal::Other(format!("file store: write {}: {err}", lock::NAME)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kite-package-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes the directory");
        dir
    }

    fn files(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
        pairs
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (*text).as_bytes().to_vec()))
            .collect()
    }

    /// The change that installs a theme made of these files.
    fn put_theme<'a>(
        name: &'a str,
        files: &'a BTreeMap<String, Vec<u8>>,
        replace: bool,
        origin: Option<lock::Entry>,
    ) -> Put<'a> {
        Put {
            kind: Kind::Theme,
            name,
            files,
            replace,
            origin,
        }
    }

    #[test]
    fn a_package_is_written_under_its_kind_and_is_recorded_only_with_an_origin() {
        let root = scratch("write");
        let body = files(&[("theme.yaml", "name: paper\n"), ("base.html", "one")]);
        put(&root, &put_theme("paper", &body, false, None)).expect("installs");
        assert_eq!(
            std::fs::read_to_string(root.join("themes/paper/base.html")).unwrap(),
            "one"
        );
        assert!(
            !root.join(lock::NAME).exists(),
            "an upload came from nowhere Kite can look, so there is nothing to record: \
             a lock that says nothing is not kept"
        );

        // The same package, from an index: now there is a record.
        let entry = lock::Entry {
            version: "0.1.0".to_owned(),
            source: "https://example.test/index.json".to_owned(),
            resolved: "https://example.test/paper.zip".to_owned(),
            checksum: "sha256:ab".to_owned(),
            tree: lock::tree(&body),
            granted: None,
        };
        put(&root, &put_theme("paper", &body, true, Some(entry))).expect("replaces");
        let written = std::fs::read_to_string(root.join(lock::NAME)).unwrap();
        assert!(written.contains("themes:\n  paper:\n"), "{written}");
        assert!(written.contains("    version: 0.1.0\n"), "{written}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn replacing_takes_away_the_files_the_new_version_does_not_have() {
        let root = scratch("replace");
        let first = files(&[("theme.yaml", "name: paper\n"), ("layouts/a.html", "one")]);
        put(&root, &put_theme("paper", &first, false, None)).expect("installs");
        assert!(
            put(&root, &put_theme("paper", &first, false, None)).is_err(),
            "installing over one that is there needs replace"
        );

        let second = files(&[("theme.yaml", "name: paper\nversion: 0.2.0\n")]);
        put(&root, &put_theme("paper", &second, true, None)).expect("replaces");
        assert!(
            !root.join("themes/paper/layouts/a.html").exists(),
            "a file the new version does not have is taken away"
        );
        assert!(
            !root.join("themes/paper/layouts").exists(),
            "and the folder it was the only file of goes with it"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_removal_takes_the_directory_and_the_record_and_the_lock_both() {
        let root = scratch("remove");
        let body = files(&[("theme.yaml", "name: paper\n")]);
        let entry = lock::Entry {
            version: "0.1.0".to_owned(),
            tree: lock::tree(&body),
            ..lock::Entry::default()
        };
        put(&root, &put_theme("paper", &body, false, Some(entry))).expect("installs");
        assert!(root.join(lock::NAME).exists());

        remove(&root, Kind::Theme, "paper").expect("removes");
        assert!(!root.join("themes/paper").exists());
        assert!(
            !root.join(lock::NAME).exists(),
            "a lock with nothing left in it is not kept"
        );

        // Nothing left to remove is said in the store's own words, which is a
        // different sentence from the API's "no theme of that name is
        // installed": the API asks the list first.
        let said = remove(&root, Kind::Theme, "paper").expect_err("nothing is there");
        assert_eq!(
            said,
            Refusal::NotFound("content: not found: theme paper".to_owned())
        );
        assert_eq!(said.plain(), "theme paper");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn what_a_package_may_not_be_is_refused_with_the_stores_words() {
        let root = scratch("refuse");
        let body = files(&[("theme.yaml", "name: paper\n")]);

        // A name that is a path is not a name.
        let said = put(&root, &put_theme("../etc", &body, false, None)).expect_err("one directory");
        assert_eq!(
            said,
            Refusal::Invalid("content: invalid: theme name \"../etc\"".to_owned())
        );
        assert_eq!(said.plain(), "theme name \"../etc\"");

        // A package with no files is not an install of anything.
        let empty = BTreeMap::new();
        let said = put(&root, &put_theme("paper", &empty, false, None)).expect_err("nothing");
        assert_eq!(
            said,
            Refusal::Invalid("content: invalid: theme paper has no files".to_owned())
        );

        // And a file that steps out of the package is refused by name.
        let escaping = files(&[("../theme.yaml", "name: paper\n")]);
        let said = put(&root, &put_theme("paper", &escaping, false, None)).expect_err("one path");
        assert_eq!(
            said,
            Refusal::Invalid("content: invalid: theme file \"../theme.yaml\"".to_owned())
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_folder_of_the_packages_name_that_is_a_file_is_not_a_package() {
        let root = scratch("file");
        std::fs::create_dir_all(root.join("themes")).expect("makes themes/");
        std::fs::write(root.join("themes/paper"), "not a theme").expect("writes the file");
        let body = files(&[("theme.yaml", "name: paper\n")]);
        let said = put(&root, &put_theme("paper", &body, true, None)).expect_err("not a package");
        assert_eq!(
            said,
            Refusal::Invalid("content: invalid: themes/paper is a file, not a theme".to_owned())
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_link_is_refused_rather_than_written_through() {
        let root = scratch("link");
        std::fs::create_dir_all(root.join("elsewhere")).expect("makes it");
        std::fs::create_dir_all(root.join("themes")).expect("makes themes/");
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("themes/paper"))
            .expect("links them");
        let body = files(&[("theme.yaml", "name: paper\n")]);
        let said = put(&root, &put_theme("paper", &body, true, None)).expect_err("not written");
        assert_eq!(
            said,
            Refusal::Invalid(
                "content: invalid: themes/paper links to a theme kept elsewhere; change it there"
                    .to_owned()
            )
        );
        assert!(
            !root.join("elsewhere/theme.yaml").exists(),
            "nothing was written into what the link points at"
        );
        // Removing one takes the link and leaves its target alone.
        remove(&root, Kind::Theme, "paper").expect("removes the link");
        assert!(!root.join("themes/paper").exists());
        assert!(root.join("elsewhere").exists());
        std::fs::remove_dir_all(&root).ok();
    }
}
