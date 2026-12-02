//! `POST /api/v1/site/pin`: the release this site builds with.
//!
//! The studio's answer to "which Kite builds this site when it is deployed".
//! The pin is what `kitew` runs, so pinning this server's own release is how an
//! author makes the deploy build the site with the Kite they previewed it with.
//!
//! Two things are asked before anything is written, and their order is the
//! route's whole behaviour: first whether this binary names a release at all
//! (a build from source names none, and a pin that named one would be a promise
//! nobody can keep), then whether the release has a `checksums.txt` to record
//! the digest of. The second question reaches the network, and it is the only
//! one here that can.
//!
//! A list that cannot be fetched for any other reason is not a refusal: the
//! version is pinned without its digest, and `kitew` checks a download against
//! the list the release serves, which is a weaker promise rather than a broken
//! one. That is the Go side's rule, and the answer says so by carrying
//! `checksums: false`.
//!
//! The answer is not the pin: it is the whole release description that
//! `GET /api/v1/site` carries, read back from the file just written, so that a
//! studio needs no second request to redraw the panel.

use std::time::Duration;

use axum::http::StatusCode;
use axum::response::Response;
use sha2::{Digest, Sha256};

use crate::api;
use crate::contents::{State, internal};
use crate::lock;
use crate::release::{self, KiteRelease};
use crate::settings::write_atomically;

/// How long the checksums are waited for, which is the Go side's 20 seconds:
/// the fetch is one small file, and a server answering a person should not sit
/// on a request much longer than the person would.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Where releases are downloaded from, unless `KITE_DOWNLOAD_URL` names a
/// mirror. The scripts the site carries read the same variable, which is what
/// lets a mirror be named once.
const RELEASES: &str = "https://github.com/kite-plus/kite/releases/download";

/// What the pin records: the release, and the sha256 of its `checksums.txt`.
#[derive(Debug, Default, PartialEq)]
pub struct Pin {
    pub version: String,
    pub checksums: String,
    /// Why the digest could not be fetched, when it could not be. Empty when a
    /// digest is recorded, or when the attempt never said why.
    ///
    /// This is not part of the file: `kite.lock` records a version and a
    /// digest, and nothing else. It is here because the note an author reads
    /// says *why* the promise is weaker, which is the difference between a
    /// message that can be acted on and one that cannot.
    pub failure: Option<String>,
}

/// Why the release a request names is not one the site can be pinned to.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No release of that version was ever published.
    NeverReleased(String),
}

/// `POST /api/v1/site/pin`.
pub async fn post(state: &State) -> Response {
    if !state.writable {
        return api::fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "read_only",
            "this server is read only",
        );
    }
    let project = state.project().await;
    let running = kite_core::VERSION;
    // The first question is about this binary, and it is answered before the
    // network is told anything.
    let Some(version) = release::names_release(running) else {
        return api::fail(
            StatusCode::CONFLICT,
            "conflict",
            &format!("this Kite, {running}, is a build from source, which no release stands for"),
        );
    };
    let pin = match pinned(&version).await {
        Ok(pin) => pin,
        // Go's message is the wrapped error's own text, so it carries both
        // halves: the sentinel's name and the release it could not find.
        Err(Refusal::NeverReleased(version)) => {
            return api::fail(
                StatusCode::CONFLICT,
                "no_release",
                &format!("no such release: Kite {version} was never released"),
            );
        }
    };
    // The second question answered something, and whatever it answered is what
    // is recorded: a digest, or nothing.
    if let Err(err) = record(&project.root, &pin) {
        return internal(err);
    }
    let info = KiteRelease::of(&project.root, running);
    match api::succeed(&info) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}

/// The pin of a release: its version, and the digest of the list it is
/// downloaded against when that could be fetched.
/// The address a release's `checksums.txt` is served at, and the digest of it.
///
/// This is the whole of [`pinned`] without the runtime: a caller that is already
/// inside one awaits the version above, and one that is not (a command line that
/// writes a pin before it ever starts a server) asks here.
pub fn pinned_now(version: &str, timeout: Duration) -> Result<Pin, Refusal> {
    let base = match std::env::var("KITE_DOWNLOAD_URL") {
        Ok(base) if !base.is_empty() => base.trim_end_matches('/').to_owned(),
        _ => RELEASES.to_owned(),
    };
    let addr = format!("{base}/v{version}/checksums.txt");
    match checksums(&addr, version, timeout) {
        Answer::List(list) => Ok(Pin {
            version: version.to_owned(),
            checksums: list,
            failure: None,
        }),
        Answer::Missing => Err(Refusal::NeverReleased(version.to_owned())),
        Answer::Other(why) => Ok(Pin {
            version: version.to_owned(),
            checksums: String::new(),
            failure: Some(why),
        }),
    }
}

pub async fn pinned(version: &str) -> Result<Pin, Refusal> {
    let base = match std::env::var("KITE_DOWNLOAD_URL") {
        Ok(base) if !base.is_empty() => base.trim_end_matches('/').to_owned(),
        _ => RELEASES.to_owned(),
    };
    let addr = format!("{base}/v{version}/checksums.txt");
    let named = version.to_owned();
    // The fetch runs on a blocking thread: `ureq` owns its own stack, and a
    // server that is answering a person is not the place to hold one of an
    // async runtime's threads for the length of a round trip.
    let asked = tokio::task::spawn_blocking(move || checksums(&addr, &named, TIMEOUT)).await;
    let Ok(outcome) = asked else {
        // The thread went away, which is no answer at all: the pin is recorded
        // without a digest rather than the request failing.
        return Ok(Pin {
            version: version.to_owned(),
            checksums: String::new(),
            failure: None,
        });
    };
    match outcome {
        Answer::List(list) => Ok(Pin {
            version: version.to_owned(),
            checksums: list,
            failure: None,
        }),
        Answer::Missing => Err(Refusal::NeverReleased(version.to_owned())),
        // Any other failure -- a mirror that answers 500, a network that is
        // down, a body that is not the list -- leaves the version pinned
        // alone, which is what `kitew` can still run with.
        Answer::Other(why) => Ok(Pin {
            version: version.to_owned(),
            checksums: String::new(),
            failure: Some(why),
        }),
    }
}

/// What asking for a release's `checksums.txt` came to.
enum Answer {
    /// The list, and its digest as `sha256:<hex>`.
    List(String),
    /// A 404: the release was never published.
    Missing,
    /// Anything else, with what went wrong. The version is pinned without a
    /// digest, and the note that says so repeats this reason.
    Other(String),
}

/// `kitew` checks the list against the pin's digest before it trusts it, and
/// the digest is over the bytes as they are served.
fn checksums(addr: &str, version: &str, timeout: Duration) -> Answer {
    let agent = format!("kite/{}", kite_core::VERSION);
    let asked = match ureq::get(addr)
        .set("User-Agent", &agent)
        .timeout(timeout)
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => return Answer::Missing,
        // Go's `%v` prints the URL request error's own text, which begins with
        // the method and the address; `ureq` says the same kind of thing in
        // its own words. The note is read by a person, not parsed.
        Err(err) => return Answer::Other(err.to_string()),
    };
    let mut data = Vec::new();
    // One megabyte, which is the Go side's bound: the list is a line per
    // platform, not a document. Go reads up to that many bytes and stops, so a
    // longer body is truncated rather than refused -- the digest is over what
    // was read, as it is on the Go side.
    {
        use std::io::Read;
        if asked
            .into_reader()
            .take(1 << 20)
            .read_to_end(&mut data)
            .is_err()
        {
            return Answer::Other("the list could not be read".to_owned());
        }
    }
    // A list that does not mention an archive of this release is not its list,
    // however it was answered.
    match digest_of_list(&data, version) {
        Some(digest) => Answer::List(digest),
        None => Answer::Other(format!("{addr} lists no archive of Kite {version}")),
    }
}

/// The digest a fetched list is recorded as, or nothing when it is not a list
/// of that release's archives at all.
///
/// The digest is over the bytes as they arrived, which is what `kitew` re-checks
/// the download against; and the search for an archive of the release is over
/// those bytes too, as `bytes.Contains` is on the Go side, rather than over a
/// re-decoded body.
fn digest_of_list(data: &[u8], version: &str) -> Option<String> {
    let needle = format!("  kite_{version}_");
    if !data
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
    {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(data);
    Some(format!("sha256:{}", hex(&hash.finalize())))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Records the pin in `kite.lock`, which is written by the same rule an install
/// uses: read it, replace the pin, write it atomically.
///
/// A lock this Kite cannot read is refused rather than replaced, because a file
/// it wrote would lose whatever a later Kite recorded; the same sentence the
/// store uses says so. Either failure is this server's rather than the
/// caller's, and its detail goes to the log rather than to the client.
pub(crate) fn record(root: &std::path::Path, pin: &Pin) -> anyhow::Result<()> {
    let mut file = lock::read(root).map_err(|err| {
        anyhow::anyhow!(
            "file store: {err}; fix the file, or delete it to forget where packages came from"
        )
    })?;
    file.kite = Some(lock::Pin {
        version: pin.version.clone(),
        checksums: pin.checksums.clone(),
    });
    write_atomically(root, lock::NAME, &file.bytes())
        .map_err(|err| anyhow::anyhow!("file store: write {}: {err}", lock::NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_named_by_its_tag() {
        assert_eq!(
            release::names_release("v0.1.6").as_deref(),
            Some("0.1.6"),
            "a v comes off, and the numbers stay"
        );
    }

    #[test]
    fn a_checksums_list_is_digested_as_it_was_served() {
        let list = "a1dc95fa474df85f0e920211e6fd75177ebd81473d055e4088e4b6d96854d7fc  \
             kite_0.1.6_linux_amd64.tar.gz\n";
        assert_eq!(
            digest_of_list(list.as_bytes(), "0.1.6").as_deref(),
            Some("sha256:aa7b3730d4b1750e47880d7a2e3ddb508f1c05050a18153bfef0090d4c3749b0"),
            "the digest is over the bytes as served, and names the release's archive"
        );
        // A list of another release is not this one's, so no digest is recorded
        // and the version is pinned without one.
        assert_eq!(
            digest_of_list(list.as_bytes(), "0.1.7"),
            None,
            "a list that names no archive of this release is not its list"
        );
        assert_eq!(
            digest_of_list(b"", "0.1.6"),
            None,
            "an empty list is no list"
        );
    }

    #[test]
    fn a_pin_is_written_into_the_lock_as_a_release_and_a_digest() {
        let root = std::env::temp_dir().join(format!("kite-pin-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let pin = Pin {
            version: "0.1.6".to_owned(),
            checksums: "sha256:ab".to_owned(),
            failure: None,
        };
        record(&root, &pin).expect("the pin is recorded");
        let text = std::fs::read_to_string(root.join(lock::NAME)).unwrap();
        assert!(
            text.contains("kite:\n  version: 0.1.6\n  checksums: sha256:ab\n"),
            "the lock holds the release and its digest:\n{text}"
        );
        // Read back, it is the same pin -- the file is what `kitew` reads.
        let file = lock::read(&root).expect("the lock reads");
        let read = file.kite.expect("it pins a release");
        assert_eq!(read.version, "0.1.6");
        assert_eq!(read.checksums, "sha256:ab");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_pin_without_a_digest_writes_no_checksum_line() {
        let root = std::env::temp_dir().join(format!("kite-pin-none-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let pin = Pin {
            version: "0.1.6".to_owned(),
            checksums: String::new(),
            failure: None,
        };
        record(&root, &pin).expect("the pin is recorded");
        let text = std::fs::read_to_string(root.join(lock::NAME)).unwrap();
        assert!(
            !text.contains("checksums"),
            "a pin made without a list carries no digest:\n{text}"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
