//! The wrapper scripts a project carries, and what reads them back.
//!
//! `kitew` and `kitew.ps1` run the Kite release a site pins in `kite.lock`, so
//! that every machine and the deploy build the site with the same Kite. They
//! are files in the repository rather than something Kite talks to over an API,
//! and they are the same bytes on both sides: `kite init` writes them, `kite
//! wrapper` refreshes them, and the deploy workflow calls one of them.
//!
//! Writing is conservative in one direction and pedantic in the other. A file
//! that already holds these bytes is not rewritten -- an author may have read
//! it, and keeping the mtime means nothing downstream notices -- *unless* its
//! mode is wrong, because `kitew` is run as `sh ./kitew` and a checkout that
//! lost the executable bit is a broken deploy. That is Go's rule exactly: same
//! bytes and the right mode change nothing, same bytes and the wrong mode is a
//! `chmod`, and on Windows there is no mode to compare.

use std::path::Path;

/// The files `Write` puts at the root of a project, in the order it reports.
pub const SCRIPTS: [&str; 2] = ["kitew", "kitew.ps1"];

/// The two scripts, byte for byte the ones the Go side embeds. They are
/// templates of the project rather than parts of this program: an author may
/// edit them, and the deploy workflow runs what is in the repository.
const KITEW: &str = include_str!("starter/kitew");
const KITEW_PS1: &str = include_str!("starter/kitew.ps1");

/// The deploy workflow, which is what [`deploy`] reads.
const WORKFLOW: [&str; 3] = [".github", "workflows", "deploy.yml"];

/// The body a name is, and the mode it should have.
fn script(name: &str) -> Option<(&'static str, u32)> {
    match name {
        "kitew" => Some((KITEW, 0o755)),
        "kitew.ps1" => Some((KITEW_PS1, 0o644)),
        _ => None,
    }
}

/// Puts the scripts at the root of a project and returns those it changed.
pub fn write(root: &Path) -> anyhow::Result<Vec<String>> {
    let mut changed = Vec::new();
    for name in SCRIPTS {
        let Some((body, mode)) = script(name) else {
            continue;
        };
        let target = root.join(name);
        let same = std::fs::read(&target).is_ok_and(|old| old == body.as_bytes());
        if !same {
            std::fs::write(&target, body)
                .map_err(|err| anyhow::anyhow!("write {}: {err}", target.display()))?;
            set_mode(&target, mode)?;
            changed.push(name.to_owned());
            continue;
        }
        // The bytes are already right, so only the mode can still be wrong.
        if mode_moved(&target, mode)? {
            changed.push(name.to_owned());
        }
    }
    Ok(changed)
}

/// Whether a project has both scripts.
pub fn installed(root: &Path) -> bool {
    // A name that exists is enough, as `os.Stat` is on the Go side: the point
    // is that the project has the wrapper, not that it is a regular file.
    SCRIPTS.iter().all(|name| root.join(name).exists())
}

/// How a project's deploy workflow gets Kite: `"kitew"`, `"self"` when it
/// installs a Kite of its own as those written before `kitew` did, or `""`
/// when there is no deploy workflow.
pub fn deploy(root: &Path) -> String {
    let workflow = WORKFLOW
        .iter()
        .fold(root.to_path_buf(), |at, part| at.join(part));
    let Ok(data) = std::fs::read(workflow) else {
        return String::new();
    };
    if data.windows(5).any(|window| window == b"kitew") {
        "kitew".to_owned()
    } else {
        "self".to_owned()
    }
}

/// Gives a file a mode.
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

/// Sets the mode if it is not already that, and says whether it had to.
///
/// A platform without modes answers `false` without touching anything: there is
/// nothing to be wrong with, so a file whose bytes are right is left alone.
fn mode_moved(path: &Path, mode: u32) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let now = std::fs::metadata(path)?.permissions().mode() & 0o777;
        if now == mode {
            return Ok(false);
        }
        set_mode(path, mode)?;
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("kite-kitew-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn the_scripts_are_the_bytes_the_go_side_embeds() {
        // Lengths measured on the Go side's `internal/kitew` files; a byte of
        // drift here is a wrapper that runs a different program than the one
        // the other implementation writes.
        assert_eq!(KITEW.len(), 3279);
        assert_eq!(KITEW_PS1.len(), 6074);
        assert!(KITEW.starts_with("#!/bin/sh"));
        assert!(KITEW.contains("kite.lock"));
    }

    #[test]
    fn a_project_gets_both_scripts_and_kitew_is_executable() {
        let root = scratch("write");
        let changed = write(&root).unwrap();
        assert_eq!(changed, vec!["kitew".to_owned(), "kitew.ps1".to_owned()]);
        assert_eq!(std::fs::read_to_string(root.join("kitew")).unwrap(), KITEW);
        assert!(installed(&root));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(root.join("kitew"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755, "kitew is run as sh ./kitew");
            let mode = std::fs::metadata(root.join("kitew.ps1"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o644);
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_wrapper_that_is_already_right_is_not_rewritten() {
        let root = scratch("unchanged");
        write(&root).unwrap();
        // The bytes are right and the mode is right, so a second write has
        // nothing to report: a file the author may have read keeps its mtime.
        assert!(write(&root).unwrap().is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_wrapper_whose_mode_is_wrong_is_reported_despite_the_same_bytes() {
        let root = scratch("mode");
        write(&root).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(root.join("kitew"), std::fs::Permissions::from_mode(0o644))
                .unwrap();
            assert_eq!(
                write(&root).unwrap(),
                vec!["kitew".to_owned()],
                "the mode is the only change, and it is still a change"
            );
        }
        #[cfg(not(unix))]
        assert!(
            write(&root).unwrap().is_empty(),
            "there are no modes to fix here"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_workflow_is_read_for_how_it_gets_kite() {
        let root = scratch("deploy");
        let workflow = root.join(".github").join("workflows");
        std::fs::create_dir_all(&workflow).unwrap();
        // No workflow at all is neither of the two ways.
        assert_eq!(deploy(&root), "");
        std::fs::write(workflow.join("deploy.yml"), "run: curl -L kite | tar xz\n").unwrap();
        assert_eq!(deploy(&root), "self");
        std::fs::write(workflow.join("deploy.yml"), "run: sh ./kitew build\n").unwrap();
        assert_eq!(deploy(&root), "kitew");
        std::fs::remove_dir_all(&root).ok();
    }
}
