//! Which Kite builds this site, as `GET /api/v1/site` reports it.
//!
//! Three separate questions, and the studio shows them together because they
//! are the three ways a build can silently use a Kite other than the one that
//! previewed the site: this binary's own release, the pin in `kite.lock` that
//! `kitew` runs, and whether the deploy workflow goes through `kitew` at all.
//!
//! Everything here is read from the project, so it says what the repository
//! says rather than what this server hopes: a pin this binary could not parse
//! is treated as no pin, because the Go side reports a lock it could not read
//! the same way rather than failing an answer about the site.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The files `kite init` puts at the root, and `kitew.Installed` looks for.
const SCRIPTS: [&str; 2] = ["kitew", "kitew.ps1"];

/// The deploy workflow `kite init` writes.
const WORKFLOW: [&str; 3] = [".github", "workflows", "deploy.yml"];

/// The lock file, at the root of a project.
const LOCK: &str = "kite.lock";

/// The release information of an answer about the site.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct KiteRelease {
    /// The release `kite.lock` pins, empty when it pins none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pinned: String,
    /// Whether the pin records the sha256 of the release's checksums, which
    /// `kitew` checks its download against first.
    pub checksums: bool,
    /// This server's release, empty for a build from source.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub running: String,
    /// Whether `kitew` and `kitew.ps1` are in the project.
    pub wrapper: bool,
    /// How the deploy workflow gets Kite: "kitew", "self" when it installs a
    /// Kite of its own, or "" when there is no deploy workflow.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub deploy: String,
    /// A release newer than `running`, once one is out, and its page with the
    /// notes.
    ///
    /// Always empty here: this server is handed the release of the process it
    /// belongs to and does not check for newer ones, so it has nothing to
    /// report. Go fills it from a background check, which only ever has
    /// something to say for a release build with network access.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub latest: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub latest_url: String,
    /// Whether this server runs in a container, which a newer Kite replaces as
    /// a new image. Reported only with `latest`, as Go does.
    #[serde(skip_serializing_if = "is_false")]
    pub container: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl KiteRelease {
    /// Reads what `root` says about its Kite, for a binary reporting `version`.
    pub fn of(root: &Path, version: &str) -> Self {
        let pin = pin(root).unwrap_or_default();
        Self {
            pinned: pin.version,
            checksums: !pin.checksums.is_empty(),
            running: names_release(version).unwrap_or_default(),
            wrapper: wrapper_installed(root),
            deploy: deploy_of(root).unwrap_or_default(),
            ..Self::default()
        }
    }
}

/// The release a version names, without its `v`, or nothing for a build from
/// source, which no release stands for.
///
/// The rule is the Go side's `kitew.Release`: three numbers, optionally a
/// pre-release suffix, and a `-dirty` build is not a release even when the
/// version it was made from was one.
pub(crate) fn names_release(version: &str) -> Option<String> {
    if version.ends_with("-dirty") {
        return None;
    }
    let rest = version.strip_prefix('v').unwrap_or(version);
    let (numbers, suffix) = match rest.split_once('-') {
        Some((numbers, suffix)) => (numbers, Some(suffix)),
        None => (rest, None),
    };

    let mut parts = numbers.split('.');
    for _ in 0..3 {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    if let Some(suffix) = suffix
        && (suffix.is_empty()
            || !suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.'))
    {
        return None;
    }
    Some(rest.to_owned())
}

/// Whether both wrapper scripts are at the root of the project.
pub(crate) fn wrapper_installed(root: &Path) -> bool {
    // A name that exists is enough, as `os.Stat` is on the Go side: the point
    // is that the project has the wrapper, not that it is a regular file.
    SCRIPTS.iter().all(|name| root.join(name).exists())
}

/// How the project's deploy workflow gets Kite.
pub(crate) fn deploy_of(root: &Path) -> Option<String> {
    let workflow = WORKFLOW
        .iter()
        .fold(root.to_path_buf(), |at, part| at.join(part));
    let data = std::fs::read(workflow).ok()?;
    // A workflow that mentions kitew calls it; one that does not installs a
    // Kite of its own, as those written before kitew did.
    let wrapper = data.windows(5).any(|window| window == b"kitew");
    Some(if wrapper { "kitew" } else { "self" }.to_owned())
}

/// The pin `kite.lock` records, if it records one this binary can read.
#[derive(Debug, Default, Deserialize)]
struct Pin {
    #[serde(default, rename = "lockfileVersion")]
    version: i64,
    #[serde(default, rename = "kite")]
    kite: Option<LockPin>,
}

/// The newest lock format this binary reads, which is the one Go writes.
const LOCK_VERSION: i64 = 1;

#[derive(Debug, Default, Deserialize)]
struct LockPin {
    #[serde(default)]
    version: String,
    #[serde(default)]
    checksums: String,
}

fn pin(root: &Path) -> Option<Pinned> {
    let data = std::fs::read(root.join(LOCK)).ok()?;
    // A lock file this binary cannot read pins nothing, which is what the Go
    // side reports for one `lock.Read` refuses: the answer about a site is not
    // the place to fail over a file the site could do without. A byte order
    // mark is not part of the document; see [`kite_site::yaml::strip_bom`].
    let text = String::from_utf8_lossy(&data);
    let file: Pin = serde_yaml::from_str(kite_site::yaml::strip_bom(&text)).ok()?;
    // A format newer than this binary reads is refused rather than guessed at,
    // as Go refuses it: a pin is a promise about which Kite runs, and reading
    // half of a newer one is worse than reporting none.
    if file.version > LOCK_VERSION {
        return None;
    }
    file.kite.map(|pin| Pinned {
        version: pin.version,
        checksums: pin.checksums,
    })
}

#[derive(Debug, Default)]
struct Pinned {
    version: String,
    checksums: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_named_by_its_tag() {
        assert_eq!(names_release("0.1.6").as_deref(), Some("0.1.6"));
        assert_eq!(names_release("v0.1.6").as_deref(), Some("0.1.6"));
        assert_eq!(names_release("v0.2.0-rc.1").as_deref(), Some("0.2.0-rc.1"));
    }

    #[test]
    fn a_build_from_source_is_not_a_release() {
        for version in [
            "dev",
            "v0.1.6-3-gabc1234",
            "v0.1.6-dirty",
            "26200b0",
            "577feeb-dirty",
            "0.1.1-snapshot-abc",
            "1.2",
            "1.2.3.4",
            "",
        ] {
            assert_eq!(names_release(version), None, "{version} names a release");
        }
    }

    #[test]
    fn a_pin_is_read_as_the_lock_writes_it() {
        let root = std::env::temp_dir().join("kite-release-test-pin");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join(LOCK),
            "lockfileVersion: 1\nkite:\n  version: 0.1.6\n  checksums: sha256:abc\n",
        )
        .unwrap();
        let release = KiteRelease::of(&root, "dev");
        assert_eq!(release.pinned, "0.1.6");
        assert!(release.checksums);
        assert!(!release.wrapper);
        assert_eq!(release.deploy, "");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lock_without_a_pin_pins_nothing() {
        let root = std::env::temp_dir().join("kite-release-test-nopin");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(LOCK), "lockfileVersion: 1\n").unwrap();
        assert_eq!(KiteRelease::of(&root, "dev").pinned, "");
        // And a project without a lock at all is the same answer.
        std::fs::remove_file(root.join(LOCK)).unwrap();
        assert_eq!(KiteRelease::of(&root, "dev").pinned, "");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_wrapper_and_a_workflow_are_read_from_the_project() {
        let root = std::env::temp_dir().join("kite-release-test-wrapper");
        let _ = std::fs::remove_dir_all(&root);
        for name in SCRIPTS {
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join(name), "#!/bin/sh\n").unwrap();
        }
        let workflow = root.join(".github").join("workflows");
        std::fs::create_dir_all(&workflow).unwrap();

        // A workflow that installs its own Kite.
        std::fs::write(workflow.join("deploy.yml"), "run: curl -L kite | tar xz\n").unwrap();
        let release = KiteRelease::of(&root, "dev");
        assert!(release.wrapper);
        assert_eq!(release.deploy, "self");

        // And one that calls the wrapper.
        std::fs::write(workflow.join("deploy.yml"), "run: ./kitew build\n").unwrap();
        assert_eq!(KiteRelease::of(&root, "dev").deploy, "kitew");
        let _ = std::fs::remove_dir_all(&root);
    }
}
