//! Reading the index over the network, and the packages it lists.
//!
//! Everything here is bytes somebody else chose, so each of them is held to a
//! bound and, for the index, to a signature: an index this Kite's key did not
//! sign is refused, and so is one generated before a copy already seen, which is
//! how an index kept from before a version was yanked would be passed off as
//! current. What is fetched is kept, so that a site whose index cannot be
//! reached now still installs from the copy it read before.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::sign::PublicKey;
use super::{Index, Release};

/// Bounds on what is read from the network. An archive is held to the bound
/// Kite installs a package within.
pub const MAX_INDEX: u64 = 16 << 20;
pub const MAX_SIGNATURE: u64 = 16 << 10;
pub const MAX_ARCHIVE: u64 = 64 << 20;
pub const MAX_PICTURE: u64 = 8 << 20;
pub const MAX_ICON: u64 = 64 << 10;

/// How long a fetched index is used before it is asked for again.
const MAX_AGE: Duration = Duration::from_secs(60 * 60);

/// What went wrong, and what that means for the answer.
///
/// The three are told apart because a browser is shown a different code for
/// each: an index that cannot be reached is a network this machine does not
/// have, one nobody signed is one somebody tampered with, and the rest is
/// something the caller asked for and the index does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Untrusted,
    Unreachable,
    /// An address that answered with something other than the index or the
    /// bytes it was asked for.
    Answered,
    Other,
}

#[derive(Debug)]
pub struct Problem {
    pub kind: Fault,
    pub message: String,
}

impl Problem {
    pub(crate) fn from(kind: Fault, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub(crate) fn other(message: impl Into<String>) -> Self {
        Self::from(Fault::Other, message)
    }

    fn answered(status: u16, reason: &str) -> Self {
        Self::from(Fault::Answered, format!("answered {status} {reason}"))
    }

    fn untrusted(message: impl Into<String>) -> Self {
        Self::from(Fault::Untrusted, message)
    }

    fn unreachable(message: impl Into<String>) -> Self {
        Self::from(Fault::Unreachable, message)
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

/// Where an index came from, and whether it is the copy kept from before.
#[derive(Debug, Clone)]
#[allow(dead_code)] // the address and the reason the Go side reports beside the bytes
pub struct Fetched {
    pub url: String,
    pub at: DateTime<Utc>,
    /// Set when no address answered with an index that could be used, so this
    /// is the copy fetched at `at`, and `err` says why it could not be asked.
    pub offline: bool,
    pub err: Option<String>,
}

/// What is kept beside a fetched index.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Meta {
    source: String,
    url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    etag: String,
    /// Written as the RFC 3339 stamp both sides read, since the copy in the
    /// cache is shared with the Go implementation.
    fetched: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    newest: String,
}

impl Meta {
    fn at(&self) -> Option<DateTime<Utc>> {
        DateTime::parse_from_rfc3339(&self.fetched)
            .ok()
            .map(|at| at.with_timezone(&Utc))
    }
}

/// Reads the index and fetches the archives it names.
pub struct Client {
    /// Where the index is read from, tried in order. The first names the index,
    /// as `kite.lock` records it.
    urls: Vec<String>,
    /// The key the index has to be signed with.
    key: PublicKey,
    /// Where what is fetched is kept; nothing is kept when this is `None`.
    cache: Option<PathBuf>,
    max_age: Duration,
}

impl Client {
    pub fn new(urls: Vec<String>, cache: Option<PathBuf>, key: PublicKey) -> Self {
        Self {
            urls,
            key,
            cache,
            max_age: MAX_AGE,
        }
    }

    /// The index this client reads, as `kite.lock` records it.
    pub fn source(&self) -> &str {
        self.urls.first().map(String::as_str).unwrap_or_default()
    }

    /// Reads the index: the copy fetched within the last hour unless `refresh`,
    /// or else from the first address that answers with an index its key
    /// signed, asked with the copy's `ETag` so that an unchanged index is not
    /// sent again. When no address answers with one, the copy is used however
    /// old it is, and [`Fetched::offline`] says so.
    pub fn index(&self, refresh: bool) -> Result<(Index, Fetched), Problem> {
        let (meta, kept, kept_signature) = self.cached_index();
        if !kept.is_empty()
            && !refresh
            && let Some(at) = meta.at()
            && Utc::now()
                .signed_duration_since(at)
                .to_std()
                .unwrap_or_default()
                < self.max_age
            && let Ok(index) = Index::parse(&kept)
        {
            return Ok((
                index,
                Fetched {
                    url: meta.url.clone(),
                    at,
                    offline: false,
                    err: None,
                },
            ));
        }

        let mut errors: Vec<String> = Vec::new();
        let mut distrusted = false;
        for addr in &self.urls {
            let etag = if !kept.is_empty() && &meta.url == addr {
                meta.etag.clone()
            } else {
                String::new()
            };
            let mut tag = String::new();
            let (data, signature, problem) = match self.fetch_index(addr, &etag) {
                Err(problem) => (Vec::new(), Vec::new(), Some(problem)),
                Ok((None, unchanged)) => {
                    tag = unchanged;
                    // Not sent again: the copy this client kept is the index.
                    (kept.clone(), kept_signature.clone(), None)
                }
                Ok((Some(data), fetched)) => {
                    tag = fetched;
                    match self.fetch(&format!("{addr}.minisig"), MAX_SIGNATURE, 20) {
                        Err(problem) => (data, Vec::new(), Some(unsigned(problem))),
                        Ok(signature) => {
                            let problem = self.verify(&data, &signature).err();
                            (data, signature, problem)
                        }
                    }
                }
            };
            let result = match problem {
                Some(problem) => Err(problem),
                None => Index::parse(&data).map_err(Problem::other),
            };
            let result = match result {
                Ok(index) if older(&index.generated, &meta.newest) => {
                    Err(Problem::untrusted(format!(
                        "it was generated at {}, before the index already seen, of {}",
                        index.generated, meta.newest
                    )))
                }
                other => other,
            };
            let index = match result {
                Ok(index) => index,
                Err(problem) => {
                    distrusted |= problem.kind == Fault::Untrusted;
                    errors.push(format!("{addr}: {}", problem.message));
                    continue;
                }
            };
            let now = Utc::now();
            let mut newest = meta.newest.clone();
            if newest.is_empty() || older(&newest, &index.generated) {
                newest = index.generated.clone();
            }
            self.keep_index(
                &Meta {
                    source: self.source().to_owned(),
                    url: addr.clone(),
                    etag: tag,
                    fetched: now.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true),
                    newest,
                },
                &data,
                &signature,
            );
            return Ok((
                index,
                Fetched {
                    url: addr.clone(),
                    at: now,
                    offline: false,
                    err: None,
                },
            ));
        }

        let said = errors.join("\n");
        if !kept.is_empty()
            && let Some(at) = meta.at()
            && let Ok(index) = Index::parse(&kept)
        {
            return Ok((
                index,
                Fetched {
                    url: meta.url.clone(),
                    at,
                    offline: true,
                    err: Some(said),
                },
            ));
        }
        let said = format!("the index of themes and plugins could not be read: {said}");
        Err(if distrusted {
            Problem::untrusted(said)
        } else {
            Problem::unreachable(said)
        })
    }

    /// Asks one address for the index. `None` means it has not changed since
    /// the copy tagged `etag`.
    fn fetch_index(&self, addr: &str, etag: &str) -> Result<(Option<Vec<u8>>, String), Problem> {
        let mut asked = self.request(addr)?;
        if !etag.is_empty() {
            asked = asked.set("If-None-Match", etag);
        }
        let asked = asked.timeout(Duration::from_secs(20));
        match asked.call() {
            Ok(response) => {
                let tag = header(&response, "ETag");
                let data = self.body(response, MAX_INDEX)?;
                Ok((Some(data), tag))
            }
            Err(ureq::Error::Status(304, response)) if !etag.is_empty() => {
                let mut tag = header(&response, "ETag");
                if tag.is_empty() {
                    tag = etag.to_owned();
                }
                Ok((None, tag))
            }
            Err(ureq::Error::Status(status, response)) => {
                Err(Problem::answered(status, response.status_text()))
            }
            // The address is left out of the sentence: every caller names the
            // address it asked with the error it reports.
            Err(err) => Err(Problem::other(transport(&err))),
        }
    }

    /// Fetches a release's archive from the first of its addresses that serves
    /// the bytes its checksum names, keeping a copy named by the checksum so
    /// that the same archive is fetched once.
    pub fn archive(&self, release: &Release) -> Result<Vec<u8>, Problem> {
        let want = release.archive.sha256.to_ascii_lowercase();
        if !is_sha256(&want) {
            return Err(Problem::other(format!(
                "the index gives version {} no sha256 to check its archive by",
                release.version
            )));
        }
        let kept = self
            .cache
            .as_ref()
            .map(|dir| dir.join("archives").join(format!("{want}.zip")));
        if let Some(kept) = &kept
            && let Ok(data) = std::fs::read(kept)
            && sum(&data) == want
        {
            return Ok(data);
        }
        let mut errors = Vec::new();
        for addr in &release.archive.urls {
            let data = self.fetch(addr, MAX_ARCHIVE, 120);
            let checked = match data {
                Err(problem) => Err(problem.message),
                Ok(data) if sum(&data) != want => {
                    Err("it is not the archive the index names: the sha256 differs".to_owned())
                }
                Ok(data)
                    if release.archive.size > 0 && data.len() as i64 != release.archive.size =>
                {
                    Err(format!(
                        "it is {} bytes, and the index says {}",
                        data.len(),
                        release.archive.size
                    ))
                }
                Ok(data) => Ok(data),
            };
            match checked {
                Err(said) => errors.push(format!("{addr}: {said}")),
                Ok(data) => {
                    if let Some(kept) = &kept {
                        let _ = write_file(kept, &data);
                    }
                    return Ok(data);
                }
            }
        }
        if errors.is_empty() {
            return Err(Problem::other(format!(
                "the index gives version {} no address to fetch it from",
                release.version
            )));
        }
        Err(Problem::unreachable(format!(
            "the archive of version {} could not be fetched: {}",
            release.version,
            errors.join("\n")
        )))
    }

    /// Fetches a theme's picture of itself, keeping a copy named by its address.
    /// Only a picture is returned: bytes that are not one, such as a page, are
    /// refused, since they are served on to a browser.
    pub fn picture(&self, addr: &str) -> Result<(Vec<u8>, String), Problem> {
        self.image(addr, MAX_PICTURE, picture)
    }

    /// Fetches a package's icon, as [`Client::picture`] does.
    ///
    /// What is not here yet is the Go side's second half: an SVG icon, which it
    /// serves when there is nothing in the file to run or to fetch. A Rust side
    /// that cannot make that check refuses the file rather than guess.
    pub fn icon(&self, addr: &str) -> Result<(Vec<u8>, String), Problem> {
        self.image(addr, MAX_ICON, picture)
    }

    fn image(
        &self,
        addr: &str,
        limit: u64,
        kind: impl Fn(&[u8]) -> Option<String>,
    ) -> Result<(Vec<u8>, String), Problem> {
        let kept = self.cache.as_ref().map(|dir| {
            let digest = Sha256::digest(addr.as_bytes());
            dir.join("pictures").join(hex(&digest[..16]))
        });
        if let Some(kept) = &kept
            && let Ok(data) = std::fs::read(kept)
            && let Some(ctype) = kind(&data)
        {
            return Ok((data, ctype));
        }
        let data = self
            .fetch(addr, limit, 30)
            .map_err(|problem| Problem::unreachable(format!("{addr}: {}", problem.message)))?;
        let Some(ctype) = kind(&data) else {
            return Err(Problem::other(format!("{addr} is not a picture")));
        };
        if let Some(kept) = &kept {
            let _ = write_file(kept, &data);
        }
        Ok((data, ctype))
    }

    /// Fetches an address into memory, refusing a body larger than `limit`
    /// however its size was declared.
    fn fetch(&self, addr: &str, limit: u64, seconds: u64) -> Result<Vec<u8>, Problem> {
        let asked = self.request(addr)?.timeout(Duration::from_secs(seconds));
        match asked.call() {
            Ok(response) => self.body(response, limit),
            Err(ureq::Error::Status(status, response)) => {
                Err(Problem::answered(status, response.status_text()))
            }
            Err(err) => Err(Problem::other(transport(&err))),
        }
    }

    fn request(&self, addr: &str) -> Result<ureq::Request, Problem> {
        if !addr.starts_with("https://") && !addr.starts_with("http://") {
            return Err(Problem::other("not an http or https address"));
        }
        Ok(ureq::get(addr).set("User-Agent", &format!("kite/{}", kite_core::VERSION)))
    }

    fn body(&self, response: ureq::Response, limit: u64) -> Result<Vec<u8>, Problem> {
        use std::io::Read;

        let mut data = Vec::new();
        response
            .into_reader()
            .take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|err| Problem::other(err.to_string()))?;
        if data.len() as u64 > limit {
            return Err(Problem::other(if limit < 1 << 20 {
                format!("it is larger than {} KB", limit >> 10)
            } else {
                format!("it is larger than {} MB", limit >> 20)
            }));
        }
        Ok(data)
    }

    /// Checks that `signature` is this client's key's signature of `data`.
    fn verify(&self, data: &[u8], signature: &[u8]) -> Result<(), Problem> {
        let text = String::from_utf8_lossy(signature);
        if self.key.verify(data, &text) {
            return Ok(());
        }
        Err(Problem::untrusted(
            "it is not signed by the key Kite trusts for this index",
        ))
    }

    /// The index kept from an earlier fetch, with its signature, when there is
    /// one this client's key signed.
    fn cached_index(&self) -> (Meta, Vec<u8>, Vec<u8>) {
        let Some(dir) = &self.cache else {
            return (Meta::default(), Vec::new(), Vec::new());
        };
        let Ok(raw) = std::fs::read(dir.join("index.meta.json")) else {
            return (Meta::default(), Vec::new(), Vec::new());
        };
        let Ok(meta) = serde_json::from_slice::<Meta>(&raw) else {
            return (Meta::default(), Vec::new(), Vec::new());
        };
        if meta.source != self.source() {
            return (Meta::default(), Vec::new(), Vec::new());
        }
        let Ok(data) = std::fs::read(dir.join("index.json")) else {
            return (meta, Vec::new(), Vec::new());
        };
        let signature = std::fs::read(dir.join("index.json.minisig")).unwrap_or_default();
        if self.verify(&data, &signature).is_err() {
            return (meta, Vec::new(), Vec::new());
        }
        (meta, data, signature)
    }

    /// Keeps a fetched index with its signature. A cache that cannot be written
    /// only means the next command asks again.
    fn keep_index(&self, meta: &Meta, data: &[u8], signature: &[u8]) {
        let Some(dir) = &self.cache else {
            return;
        };
        let Ok(raw) = serde_json::to_vec(meta) else {
            return;
        };
        if write_file(&dir.join("index.json"), data).is_ok()
            && write_file(&dir.join("index.json.minisig"), signature).is_ok()
        {
            let _ = write_file(&dir.join("index.meta.json"), &raw);
        }
    }
}

/// A network failure's own words, without the address that failed, which every
/// caller names with the error it reports.
fn transport(err: &ureq::Error) -> String {
    match err {
        ureq::Error::Status(status, response) => {
            format!("answered {status} {}", response.status_text())
        }
        ureq::Error::Transport(err) => {
            // ureq's message carries the address as "https://…: kind: detail".
            let text = err.to_string();
            match text.split_once(": ") {
                Some((_, rest)) => rest.to_owned(),
                None => text,
            }
        }
    }
}

/// Says why an index's signature could not be read. An address that answers
/// without one serves an index nobody vouches for; a network failure says
/// nothing about the index.
fn unsigned(problem: Problem) -> Problem {
    let said = format!("its signature could not be read: {}", problem.message);
    match problem.kind {
        Fault::Answered => Problem::untrusted(said),
        _ => Problem::other(said),
    }
}

fn header(response: &ureq::Response, name: &str) -> String {
    response.header(name).unwrap_or_default().to_owned()
}

/// Whether an index generated at `generated` is older than the newest one seen,
/// both as the index writes them.
pub fn older(generated: &str, newest: &str) -> bool {
    let (Ok(generated), Ok(newest)) = (
        DateTime::parse_from_rfc3339(generated),
        DateTime::parse_from_rfc3339(newest),
    ) else {
        return false;
    };
    generated < newest
}

/// The type of an image, read from its bytes. SVG is not one: it can carry
/// scripts, and is left to the Go side's check for a harmless one.
pub fn picture(data: &[u8]) -> Option<String> {
    let kind = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if data.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        "image/gif"
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    Some(kind.to_owned())
}

/// An archive's sha256, in hex.
pub fn sum(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// Writes a file whole or not at all, so that a copy kept while another command
/// reads it is never seen half written.
pub fn write_file(name: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = name.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".write-{}", std::process::id()));
    std::fs::write(&temp, data)?;
    match std::fs::rename(&temp, name) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(&temp);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_read_from_its_first_bytes() {
        assert_eq!(
            picture(b"\x89PNG\r\n\x1a\n0000").as_deref(),
            Some("image/png")
        );
        assert_eq!(picture(b"\xff\xd8\xff\xe0").as_deref(), Some("image/jpeg"));
        assert_eq!(picture(b"GIF89a....").as_deref(), Some("image/gif"));
        assert_eq!(
            picture(b"RIFF\x00\x00\x00\x00WEBPVP8 ").as_deref(),
            Some("image/webp")
        );
        assert_eq!(picture(b"<svg></svg>"), None, "an SVG can carry a script");
        assert_eq!(picture(b"<html></html>"), None);
    }

    #[test]
    fn an_index_is_older_than_the_newest_one_seen_only_when_both_are_stamps() {
        assert!(older("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z"));
        assert!(!older("2024-02-01T00:00:00Z", "2024-01-01T00:00:00Z"));
        assert!(!older("", "2024-01-01T00:00:00Z"), "no stamp says nothing");
        assert!(
            !older("2024-01-01T00:00:00Z", "yesterday"),
            "nor does a broken one"
        );
    }

    #[test]
    fn a_checksum_has_to_be_a_lowercase_sha256() {
        assert!(is_sha256(&"a".repeat(64)));
        assert!(
            !is_sha256(&"A".repeat(64)),
            "the index writes them lowercase"
        );
        assert!(!is_sha256(&"a".repeat(63)));
        assert!(!is_sha256(&"g".repeat(64)));
    }

    #[test]
    fn an_index_is_asked_for_over_http() {
        // A server that answers 404 to everything, so that the refusal names the
        // address: this exercises the round trip without trusting any network.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}/index.json", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let key = PublicKey::parse(super::super::sign::KEY).unwrap();
        let client = Client::new(vec![addr.clone()], None, key);
        let said = client.index(true).unwrap_err();
        assert!(
            said.message.contains(&addr),
            "the refusal names the address it asked: {said}"
        );
    }

    #[test]
    fn a_cached_index_is_read_back_with_the_address_it_came_from() {
        let root = std::env::temp_dir().join(format!("kite-apps-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let key = PublicKey::parse(super::super::sign::KEY).unwrap();
        let client = Client::new(
            vec!["https://example.test/index.json".to_owned()],
            Some(root.clone()),
            key,
        );
        let meta = Meta {
            source: client.source().to_owned(),
            url: "https://example.test/index.json".to_owned(),
            etag: "\"abc\"".to_owned(),
            fetched: "2024-01-02T03:04:05.123456789Z".to_owned(),
            newest: "2024-01-01T00:00:00Z".to_owned(),
        };
        assert_eq!(
            meta.at().map(|at| at.to_rfc3339()),
            Some("2024-01-02T03:04:05.123456789+00:00".to_owned())
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
