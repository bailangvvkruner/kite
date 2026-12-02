//! `kite wrapper`: pin the release the site builds with, and write `kitew`.
//!
//! The pin is what makes a deploy reproducible: the workflow calls `./kitew`,
//! and `kitew` runs the release `kite.lock` names. This command moves that pin
//! to this binary's own release -- or to the one `--version` names -- and puts
//! the two scripts beside it.
//!
//! Three answers, and only two of them are refusals. A version that names no
//! release at all (`latest`, or `v0.1.6-3-gabc1234`) is refused before anything
//! is read or written. A version that names a release the project cannot be
//! pinned to because it was never published is refused with the store's own
//! sentence. But a release whose `checksums.txt` cannot be fetched *for any
//! other reason* is not refused at all: the version is pinned without its
//! digest, a note says which promise that leaves, and `kitew` checks a download
//! against the list the release serves instead. Both notes go to stderr, so a
//! script reading stdout still gets the plain answer.
//!
//! The pin is written by the store rather than by this module: `kite.lock` also
//! records the packages a site installed, so replacing it means reading it
//! first. That read is where a lock this binary cannot parse is caught, and the
//! sentence it fails with is the store's.

use anyhow::Result;
use clap::Args;

use crate::kitew;
use crate::lock;
use crate::pin;
use crate::project;
use crate::release;

/// The workflow `kite init` writes, spelled as the note names it.
const WORKFLOW_PATH: &str = ".github/workflows/deploy.yml";

#[derive(Debug, Args)]
pub struct Wrapper {
    /// the release to pin, such as 0.1.6; the running one by default
    #[arg(long)]
    version: Option<String>,
}

pub fn run(cmd: Wrapper, json: bool) -> std::process::ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("kite: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match runtime.block_on(wrapper(&cmd, json)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kite: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn wrapper(cmd: &Wrapper, json: bool) -> Result<()> {
    let root = project::open_root()?;
    // Two refusals before anything is written, and both are about the version
    // itself: one that names no release, and a build from source that names
    // none to pin.
    let version = release_to_pin(cmd.version.as_deref())?;
    let pin = match pin::pinned(&version).await {
        Ok(pin) => pin,
        Err(pin::Refusal::NeverReleased(version)) => {
            anyhow::bail!("no such release: Kite {version} was never released")
        }
    };
    // A release with no digest is still pinned. The note goes to stderr and
    // names what is weaker, rather than refusing a pin that would work. The
    // reason is the fetch's own error, as Go's `%v` prints it: a note that only
    // said "could not be fetched" would leave an author with nothing to fix.
    if pin.checksums.is_empty() {
        eprintln!(
            "the checksums of Kite {version} could not be fetched: {reason}\n\
             until 'kite wrapper' fetches them, kitew checks downloads against the list the release serves",
            reason = pin.failure.as_deref().unwrap_or("unknown"),
        );
    }
    let written = kitew::write(&root)?;
    pin::record(&root, &pin)?;

    if json {
        let report = Report {
            checksums: pin.checksums,
            version: pin.version,
            written,
        };
        return crate::indexcmd::write_json(&report);
    }
    println!("pinned Kite {} in {}", pin.version, lock::NAME);
    for name in &written {
        println!("wrote {name}");
    }
    // A workflow that installs a Kite of its own will not run this pin, and
    // that is the author's file: the note says what to change instead.
    if kitew::deploy(&root) == "self" {
        println!(
            "\n{WORKFLOW_PATH} installs Kite on its own. To build with the pinned release,\n\
             run 'sh ./kitew build' in its build step in place of 'kite build'."
        );
    }
    Ok(())
}

/// What `--json` reports, which is what the pin recorded and what it wrote.
///
/// The keys are the answer's, not this struct's: Go encodes a map, and
/// `encoding/json` sorts map keys, so the document reads `checksums`,
/// `version`, `written` whichever order the fields were written in. A struct
/// would answer in declaration order, which is a different document.
#[derive(Debug, serde::Serialize)]
struct Report {
    checksums: String,
    version: String,
    written: Vec<String>,
}

/// The release a `--version` names, or else the running one.
///
/// The two refusals are different answers. A flag that names no release is a
/// mistyped flag, and the sentence repeats what it said. A binary from source
/// names no release of its own, so it cannot pin itself, and the sentence says
/// how to pin anyway.
fn release_to_pin(flag: Option<&str>) -> Result<String> {
    match flag {
        Some(flag) => match release::names_release(flag) {
            Some(version) => Ok(version),
            None => anyhow::bail!("--version {flag:?} names no release; give one such as 0.1.6"),
        },
        None => match release::names_release(kite_core::VERSION) {
            Some(version) => Ok(version),
            None => anyhow::bail!(
                "this Kite, {version}, is a build from source, which no release stands for; \
                 name the release to pin with --version",
                version = kite_core::VERSION
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_named_by_its_tag() {
        assert_eq!(release_to_pin(Some("0.1.6")).unwrap(), "0.1.6");
        assert_eq!(release_to_pin(Some("v0.1.6")).unwrap(), "0.1.6");
        assert_eq!(release_to_pin(Some("v0.2.0-rc.1")).unwrap(), "0.2.0-rc.1");
    }

    #[test]
    fn a_flag_that_names_no_release_says_so_with_the_flag_it_was_given() {
        let err = release_to_pin(Some("latest")).unwrap_err().to_string();
        assert_eq!(
            err,
            r#"--version "latest" names no release; give one such as 0.1.6"#
        );
    }
}
