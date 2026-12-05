//! `POST /api/v1/export`: the site as a deployment would get it, in a zip.
//!
//! The archive is what a build writes, wrapped: an author who cannot (or does
//! not want to) deploy from git downloads this and uploads it to any host that
//! serves static files. So the build happens here, into a directory of the
//! export's own, and the archive is read back off it -- the same bytes, not a
//! second renderer that might disagree with the first.
//!
//! It is a `POST` although it changes nothing, because it costs a whole build:
//! a page elsewhere must not be able to make a studio do one by linking here.
//! And it is the one write that does not ask whether the server is writable:
//! a server started to look at a project can still hand the project over.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use chrono::{DateTime, Local};

use crate::api;
use crate::contents::State;

/// The kinds of file that are compressed already, which the archive would only
/// spend time failing to shrink. Go's `storedAs`, whose list this is.
const STORED: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".woff", ".woff2", ".zip", ".gz", ".mp4",
    ".webm", ".mp3", ".m4a", ".ogg", ".pdf",
];

/// What stopped an export.
enum Stop {
    /// The site as it stands cannot be built, which is the author's to fix.
    Build(String),
    /// This machine could not make, write or read what an export needs.
    Machine(std::io::Error),
}

impl std::fmt::Debug for Stop {
    fn fmt(&self, into: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Build(message) => write!(into, "the build refused: {message}"),
            Self::Machine(err) => write!(into, "this machine: {err}"),
        }
    }
}

/// Builds the site (default `format=site`) or packages a portable Markdown +
/// configuration backup (`format=backup` / `format=markdown`) and answers with
/// it as a zip archive.
pub async fn post(state: &State, query: &str) -> Response {
    let format = query_format(query);
    let backup = match format.as_deref() {
        None | Some("") | Some("site") => false,
        Some("backup") | Some("markdown") => true,
        Some(other) => {
            return api::fail(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                &format!("unknown export format {other:?} (expected site or backup)"),
            );
        }
    };

    let root = state.live.root().to_path_buf();
    // The name comes from where the site says it lives, so the archive sits
    // beside the other exports in a downloads folder under a name its owner
    // recognizes.
    let base_url = state.project().await.config.site.base_url.clone();
    let at = Local::now();

    let packed = match tokio::task::spawn_blocking(move || {
        if backup {
            pack_backup(&root, at)
        } else {
            pack(&root, at)
        }
    })
    .await
    {
        Ok(Ok(packed)) => packed,
        Ok(Err(Stop::Build(message))) => {
            return api::fail(StatusCode::CONFLICT, "build_failed", &message);
        }
        Ok(Err(Stop::Machine(err))) => {
            // Where on this machine it failed is not the author's to fix, so
            // it goes to the terminal rather than into the answer.
            eprintln!("kite: export: {err}");
            return api::fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "internal error",
            );
        }
        Err(err) => {
            eprintln!("kite: export: {err}");
            return api::fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "internal error",
            );
        }
    };

    let name = if backup {
        backup_name(&base_url, at)
    } else {
        export_name(&base_url, at)
    };
    let mut response = send(packed);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    // The name is built rather than pasted: a site published under a name that
    // is not ASCII has to travel as RFC 2231, and a name with a space or a
    // quote has to be quoted, or the browser reads a different file name than
    // the one Kite meant.
    match HeaderValue::from_str(&format_attachment(&name)) {
        Ok(value) => {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        Err(_) => {
            headers.insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment"),
            );
        }
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// A directory of this export's own, removed when it is dropped.
///
/// It is beside the system's temporary directory rather than inside the
/// project, because a project's own directories are read back by the next
/// build, and an export is not part of the site.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let path = std::env::temp_dir().join(format!("kite-export-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// What a build's own error says instead of the scratch path.
    ///
    /// A refusal is the author's to act on, so the reason is said; where on
    /// this machine the file was being written is not.
    fn hidden(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An archive written to a directory of its own, waiting to be sent.
struct Packed {
    file: PathBuf,
    scratch: Scratch,
}

/// Builds the site at `root` as a deployment gets it and writes it as an
/// archive: no drafts, and what is scheduled only once its time has come.
fn pack(root: &Path, at: DateTime<Local>) -> Result<Packed, Stop> {
    let scratch = Scratch::new().map_err(Stop::Machine)?;
    let out = scratch.path().join("site");
    // No drafts: an export is what a deployment gets, whatever this server
    // shows an author while they are writing.
    crate::build::perform(root, Some(&out), false)
        .map_err(|err| Stop::Build(format!("{err:#}").replace(&scratch.hidden(), "export")))?;

    // A build that wrote its output is what is archived, so the files are read
    // back off the disk rather than held from the renderer: the archive is the
    // site, byte for byte, and nothing about the export can disagree with it.
    let files = files_under(&out).map_err(Stop::Machine)?;
    let file = scratch.path().join("export.zip");
    {
        let mut target = std::fs::File::create(&file).map_err(Stop::Machine)?;
        write_zip(&mut target, &out, &files, at).map_err(Stop::Machine)?;
        target.flush().map_err(Stop::Machine)?;
    }
    Ok(Packed { file, scratch })
}

/// Packages a portable backup of the site's Markdown source, assets,
/// configuration (`kite.yaml`, `kite.lock`), custom themes and plugins, while
/// strictly excluding server secrets (`.kite/`), git history (`.git/`), and
/// derived build output (`public/`).
fn pack_backup(root: &Path, at: DateTime<Local>) -> Result<Packed, Stop> {
    let scratch = Scratch::new().map_err(Stop::Machine)?;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();

    for top_file in ["kite.yaml", "kite.lock"] {
        let p = root.join(top_file);
        if p.is_file() {
            let bytes = std::fs::read(&p).map_err(Stop::Machine)?;
            entries.push((top_file.to_owned(), bytes));
        }
    }

    let mut content_files = 0usize;
    let mut static_files = 0usize;
    let mut theme_files = 0usize;
    let mut plugin_files = 0usize;

    for (dir, counter) in [
        ("content", &mut content_files),
        ("static", &mut static_files),
        ("themes", &mut theme_files),
        ("plugins", &mut plugin_files),
    ] {
        let base = root.join(dir);
        if !base.is_dir() {
            continue;
        }
        let rels = backup_files_under(&base).map_err(Stop::Machine)?;
        for rel in rels {
            let full = base.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            let bytes = std::fs::read(&full).map_err(Stop::Machine)?;
            entries.push((format!("{dir}/{rel}"), bytes));
            *counter += 1;
        }
    }

    let manifest = serde_json::json!({
        "format": "kite-backup/v1",
        "exported_at": at.to_rfc3339(),
        "kite_version": kite_core::VERSION,
        "counts": {
            "content_files": content_files,
            "static_files": static_files,
            "theme_files": theme_files,
            "plugin_files": plugin_files,
        }
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| Stop::Machine(std::io::Error::other(e)))?;
    entries.push(("kite-backup.json".to_owned(), manifest_bytes));
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let file = scratch.path().join("backup.zip");
    {
        let mut target = std::fs::File::create(&file).map_err(Stop::Machine)?;
        write_zip_entries(&mut target, &entries, at).map_err(Stop::Machine)?;
        target.flush().map_err(Stop::Machine)?;
    }
    Ok(Packed { file, scratch })
}

fn backup_files_under(root: &Path) -> std::io::Result<Vec<String>> {
    fn walk(at: &Path, under: &str, out: &mut Vec<String>) -> std::io::Result<()> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(at)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        entries.sort();
        for path in entries {
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.is_empty()
                || name == ".git"
                || name == ".kite"
                || name == ".DS_Store"
                || name == "Thumbs.db"
                || name == "node_modules"
            {
                continue;
            }
            let rel = if under.is_empty() {
                name
            } else {
                format!("{under}/{name}")
            };
            if meta.is_dir() {
                walk(&path, &rel, out)?;
            } else if meta.is_file() {
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, "", &mut out)?;
    out.sort();
    Ok(out)
}

fn write_zip_entries(
    to: &mut impl Write,
    entries: &[(String, Vec<u8>)],
    at: DateTime<Local>,
) -> std::io::Result<()> {
    use chrono::{Datelike as _, Timelike as _};

    let (date, time) = (
        (at.day() + at.month() * 32 + (at.year() as u32 - 1980) * 512) as u16,
        ((at.second() / 2) + at.minute() * 32 + at.hour() * 2048) as u16,
    );
    let mut extra = vec![0x55u8, 0x54];
    extra.extend_from_slice(&5u16.to_le_bytes());
    extra.push(0x01);
    extra.extend_from_slice(&(at.timestamp() as u32).to_le_bytes());

    struct Central {
        name: Vec<u8>,
        flags: u16,
        crc: u32,
        method: u16,
        compressed: u32,
        uncompressed: u32,
        offset: u32,
    }
    let mut central = Vec::with_capacity(entries.len());
    let mut offset = 0u32;

    for (name, data) in entries {
        let crc = crc32fast::hash(data);
        let (method, body) = match stored(name) {
            true => (0u16, data.clone()),
            false => (8u16, deflate(data)),
        };
        let name_bytes = name.as_bytes();
        // Bit 3: data descriptor follows; Bit 11 (0x0800): UTF-8 filename.
        let flags = if name.is_ascii() {
            0x0008u16
        } else {
            0x0808u16
        };

        put32(to, 0x0403_4b50)?;
        put16(to, 20)?;
        put16(to, flags)?;
        put16(to, method)?;
        put16(to, time)?;
        put16(to, date)?;
        put32(to, 0)?;
        put32(to, 0)?;
        put32(to, 0)?;
        put16(to, name_bytes.len() as u16)?;
        put16(to, extra.len() as u16)?;
        to.write_all(name_bytes)?;
        to.write_all(&extra)?;
        to.write_all(&body)?;

        put32(to, 0x0807_4b50)?;
        put32(to, crc)?;
        put32(to, body.len() as u32)?;
        put32(to, data.len() as u32)?;

        central.push(Central {
            name: name_bytes.to_vec(),
            flags,
            crc,
            method,
            compressed: body.len() as u32,
            uncompressed: data.len() as u32,
            offset,
        });
        offset += (30 + name_bytes.len() + extra.len() + body.len() + 16) as u32;
    }

    let start = offset;
    let mut cd_size = 0u32;
    for one in &central {
        put32(to, 0x0201_4b50)?;
        put16(to, 0x0314)?;
        put16(to, 20)?;
        put16(to, one.flags)?;
        put16(to, one.method)?;
        put16(to, time)?;
        put16(to, date)?;
        put32(to, one.crc)?;
        put32(to, one.compressed)?;
        put32(to, one.uncompressed)?;
        put16(to, one.name.len() as u16)?;
        put16(to, extra.len() as u16)?;
        put16(to, 0)?;
        put16(to, 0)?;
        put16(to, 0)?;
        put32(to, 0o100_644 << 16)?;
        put32(to, one.offset)?;
        to.write_all(&one.name)?;
        to.write_all(&extra)?;
        cd_size += (46 + one.name.len() + extra.len()) as u32;
    }

    put32(to, 0x0605_4b50)?;
    put16(to, 0)?;
    put16(to, 0)?;
    put16(to, central.len() as u16)?;
    put16(to, central.len() as u16)?;
    put32(to, cd_size)?;
    put32(to, start)?;
    put16(to, 0)?;
    Ok(())
}

fn query_format(query: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == "format"
        {
            return Some(v.to_ascii_lowercase());
        }
    }
    None
}

/// Every file below `root`, as sorted, slash separated paths.
///
/// The order is the order the archive lists them in, so two exports of one site
/// list their files the same way.
fn files_under(root: &Path) -> std::io::Result<Vec<String>> {
    fn walk(at: &Path, under: &str, out: &mut Vec<String>) -> std::io::Result<()> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(at)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let rel = match under.is_empty() {
                true => name,
                false => format!("{under}/{name}"),
            };
            if path.is_dir() {
                walk(&path, &rel, out)?;
            } else {
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, "", &mut out)?;
    out.sort();
    Ok(out)
}

/// Writes the site's files into an archive at its top level: unpacked, they are
/// the site, and uploading them is the whole of deploying it.
///
/// Every field the Go side's writer fills is filled the same way, so that an
/// archive of one site is one archive whichever implementation wrote it: the
/// same entries in the same order, with the same names, the same modes, the
/// same timestamps. The compressed bytes themselves are each implementation's
/// own deflater, which is why what is compared is what an archive holds rather
/// than the archive.
fn write_zip(
    to: &mut impl Write,
    root: &Path,
    files: &[String],
    at: DateTime<Local>,
) -> std::io::Result<()> {
    use chrono::{Datelike as _, Timelike as _};

    // The instant every entry carries, in the two forms a zip header holds it:
    // the 16-bit field, which is the clock on the wall (no zone), and the
    // extended field, which is the moment itself.
    let (date, time) = (
        (at.day() + at.month() * 32 + (at.year() as u32 - 1980) * 512) as u16,
        ((at.second() / 2) + at.minute() * 32 + at.hour() * 2048) as u16,
    );
    // The one extra field a Go-written entry carries: the modification time as
    // a Unix timestamp, which the archive's own 16-bit field cannot hold past
    // 2107 and does not carry a zone for. Its tag is 0x5455, and it holds one
    // flag byte and one 32-bit time.
    let mut extra = vec![0x55u8, 0x54];
    // The field's own length, then the flag byte and the moment: a `Vec` always
    // accepts a write, so these two use the byte form directly.
    extra.extend_from_slice(&5u16.to_le_bytes());
    extra.push(0x01);
    extra.extend_from_slice(&(at.timestamp() as u32).to_le_bytes());

    // What each entry's central record has to say, kept as it is written: the
    // central directory repeats the local header's fields, and writing them
    // twice from two places is how they come to disagree.
    struct Central {
        name: Vec<u8>,
        crc: u32,
        method: u16,
        compressed: u32,
        uncompressed: u32,
        offset: u32,
    }
    let mut central = Vec::with_capacity(files.len());
    let mut offset = 0u32;

    for name in files {
        let data = std::fs::read(root.join(name.replace('/', std::path::MAIN_SEPARATOR_STR)))?;
        let crc = crc32fast::hash(&data);
        // Go's writer is told deflate for everything and store for a kind that
        // is compressed already, and it does as it is told even when deflating
        // a small file would make it bigger -- so this does too, or the two
        // archives would differ in which entries are compressed at all.
        let (method, body) = match stored(name) {
            true => (0u16, data.clone()),
            false => (8u16, deflate(&data)),
        };
        let name_bytes = name.as_bytes();

        // The sizes and the checksum are not in the header but after the body,
        // which is what a streaming packer writes: it cannot know them until
        // the bytes have gone through the deflater. Bit 3 of the flags says so.
        put32(to, 0x0403_4b50)?; // local file header
        put16(to, 20)?; // version needed to extract: 2.0
        put16(to, 0x0008)?; // flags: the sizes follow the body
        put16(to, method)?;
        put16(to, time)?;
        put16(to, date)?;
        put32(to, 0)?; // crc, to come
        put32(to, 0)?; // compressed size, to come
        put32(to, 0)?; // uncompressed size, to come
        put16(to, name_bytes.len() as u16)?;
        put16(to, extra.len() as u16)?;
        to.write_all(name_bytes)?;
        to.write_all(&extra)?;
        to.write_all(&body)?;

        // The descriptor that carries what the header left out: its own
        // signature, then the same three fields.
        put32(to, 0x0807_4b50)?;
        put32(to, crc)?;
        put32(to, body.len() as u32)?;
        put32(to, data.len() as u32)?;

        central.push(Central {
            name: name_bytes.to_vec(),
            crc,
            method,
            compressed: body.len() as u32,
            uncompressed: data.len() as u32,
            offset,
        });
        offset += (30 + name_bytes.len() + extra.len() + body.len() + 16) as u32;
    }

    let start = offset;
    for one in &central {
        put32(to, 0x0201_4b50)?; // central directory header
        // Version made by: 2.0 by a Unix, which is what writing a mode says.
        put16(to, 0x0314)?;
        put16(to, 20)?; // version needed to extract
        put16(to, 0x0008)?; // flags: the sizes followed the body
        put16(to, one.method)?;
        put16(to, time)?;
        put16(to, date)?;
        put32(to, one.crc)?;
        put32(to, one.compressed)?;
        put32(to, one.uncompressed)?;
        put16(to, one.name.len() as u16)?;
        put16(to, extra.len() as u16)?;
        put16(to, 0)?; // comment length
        put16(to, 0)?; // disk number
        put16(to, 0)?; // internal attributes
        // A plain file, readable by anyone: the mode `SetMode(0o644)` writes.
        put32(to, 0o100_644 << 16)?;
        put32(to, one.offset)?;
        to.write_all(&one.name)?;
        to.write_all(&extra)?;
    }
    let size = offset - start;

    put32(to, 0x0605_4b50)?; // end of central directory
    put16(to, 0)?; // disk number
    put16(to, 0)?; // disk with the central directory
    put16(to, central.len() as u16)?;
    put16(to, central.len() as u16)?;
    put32(to, size)?;
    put32(to, start)?;
    put16(to, 0)?; // comment length
    Ok(())
}

fn put16(to: &mut impl Write, value: u16) -> std::io::Result<()> {
    to.write_all(&value.to_le_bytes())
}

fn put32(to: &mut impl Write, value: u32) -> std::io::Result<()> {
    to.write_all(&value.to_le_bytes())
}

/// Whether a file of this name is compressed already.
fn stored(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    STORED.iter().any(|ext| lower.ends_with(ext))
}

/// Deflates bytes the way a zip entry holds them: raw deflate, no wrapper.
///
/// The level is the one Go's archive writer asks for, because the archive is
/// the same archive: level 5 is what `archive/zip` uses when it registers its
/// deflater, and a level of Kite's own would make the two archives differ in
/// size for no reason a reader could use.
fn deflate(data: &[u8]) -> Vec<u8> {
    let mut writer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(5));
    match std::io::Write::write_all(&mut writer, data) {
        Ok(()) => writer.finish().unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Sends the archive as it is read off the disk.
///
/// The file is not read into memory first: a site may carry a video, and an
/// export that needed the whole of one in RAM would be an export that fails on
/// exactly the site most worth exporting.
fn send(packed: Packed) -> Response {
    let Packed { file, scratch } = packed;
    let reader = match std::fs::File::open(&file) {
        Ok(reader) => reader,
        Err(err) => {
            eprintln!("kite: export: {err}");
            return api::fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "internal error",
            );
        }
    };
    let (sender, receiver) = tokio::sync::mpsc::channel::<Vec<u8>>(4);
    tokio::task::spawn_blocking(move || {
        use std::io::Read as _;
        let mut reader = reader;
        let mut buffer = vec![0u8; 64 << 10];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    // A client that went away closes the channel, and there is
                    // nothing left to send to: stop reading, and let the
                    // scratch directory go.
                    if sender.blocking_send(buffer[..read].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        // `scratch` is held until the last chunk has been read, so the archive
        // is not removed from under a reader that is still reading it.
        drop(scratch);
    });
    Response::new(Body::from_stream(Chunks { receiver }))
}

/// The archive's bytes as they arrive from the reader above.
struct Chunks {
    receiver: tokio::sync::mpsc::Receiver<Vec<u8>>,
}

impl futures_core::Stream for Chunks {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.receiver
            .poll_recv(cx)
            .map(|one| one.map(|chunk| Ok(Bytes::from(chunk))))
    }
}

/// Names the archive after where the site lives and when it was taken, so that
/// two exports sit side by side in a downloads folder.
fn export_name(base_url: &str, at: DateTime<Local>) -> String {
    let name = match hostname(base_url) {
        Some(host) if host != "localhost" && host.parse::<std::net::IpAddr>().is_err() => host,
        // `localhost` says nothing about which site this is, and neither does
        // an address: the archive is named for the site, or for a site.
        _ => "site".to_owned(),
    };
    format!("{name}-{}.zip", at.format("%Y%m%d-%H%M"))
}

fn backup_name(base_url: &str, at: DateTime<Local>) -> String {
    let name = match hostname(base_url) {
        Some(host) if host != "localhost" && host.parse::<std::net::IpAddr>().is_err() => host,
        _ => "site".to_owned(),
    };
    format!("{name}-backup-{}.zip", at.format("%Y%m%d-%H%M"))
}

/// The host a base URL names, as Go's `url.URL.Hostname` reads one.
///
/// A base URL is written by an author, so this reads what a reader would: the
/// host is what follows `//` up to the path, a user and a password before it
/// are not part of it, and a port after it is not either. A URL without a
/// scheme has no authority at all, which is how Go parses one -- the whole of
/// it is a path -- so a base URL written as `example.com` names no host.
fn hostname(base_url: &str) -> Option<String> {
    let (scheme, rest) = base_url.split_once("://")?;
    // Go refuses a URL whose scheme is not a scheme, and an empty one is the
    // common mistake: `://example.com` was meant to be a host and a path.
    let mut bytes = scheme.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return None,
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // The last `@`, because a password may hold one. Go keeps the host alone.
    let authority = match authority.rfind('@') {
        Some(at) => &authority[at + 1..],
        None => authority,
    };
    if authority.is_empty() {
        return None;
    }
    // An IPv6 literal is bracketed, and the brackets are not part of it.
    if let Some(inner) = authority.strip_prefix('[') {
        let (host, _) = inner.split_once(']')?;
        return Some(host.to_owned());
    }
    // A port is a colon and digits, and nothing else: `example.com:x` keeps the
    // whole thing as a host, which is what Go's parser does with it too.
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            Some(host.to_owned())
        }
        _ => Some(authority.to_owned()),
    }
}

/// `Content-Disposition: attachment` with a file name, written the way Go's
/// `mime.FormatMediaType` writes one.
///
/// The name is the one thing in this answer that a site's own configuration
/// reaches, and a host may be written in any script. RFC 2231 is how a name
/// outside ASCII travels, and a quoted string is how one with a space or a
/// quote does; a browser that is told neither reads a truncated file name.
fn format_attachment(filename: &str) -> String {
    let mut out = String::from("attachment; filename");
    if needs_encoding(filename) {
        out.push_str("*=");
        out.push_str("utf-8''");
        // Byte by byte, because the bytes that are not encoded are the ones a
        // character is made of: every byte of a multi-byte character is 0x7f
        // or over, and so is exactly the ones that are.
        for byte in filename.bytes() {
            if byte <= b' '
                || byte >= 0x7f
                || matches!(byte, b'*' | b'\'' | b'%')
                || is_tspecial(byte)
            {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
                continue;
            }
            out.push(byte as char);
        }
        return out;
    }
    out.push('=');
    if is_token(filename) {
        out.push_str(filename);
        return out;
    }
    out.push('"');
    let mut offset = 0;
    for (index, byte) in filename.bytes().enumerate() {
        if byte == b'"' || byte == b'\\' {
            out.push_str(&filename[offset..index]);
            offset = index;
            out.push('\\');
        }
    }
    out.push_str(&filename[offset..]);
    out.push('"');
    out
}

/// Whether a value has to travel as RFC 2231 rather than as it is, which is
/// when it holds anything outside printable ASCII.
fn needs_encoding(value: &str) -> bool {
    value
        .bytes()
        .any(|byte| !(b' '..=b'~').contains(&byte) && byte != b'\t')
}

/// Whether every byte of a value is allowed in a token.
fn is_token(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(is_token_byte)
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'{'
                | b'|'
                | b'}'
                | b'~'
        )
}

/// The characters RFC 1521 calls special, which a token may not hold.
fn is_tspecial(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')'
            | b'<'
            | b'>'
            | b'@'
            | b','
            | b';'
            | b':'
            | b'\\'
            | b'"'
            | b'/'
            | b'['
            | b']'
            | b'?'
            | b'='
    )
}

/// An archive read back as the files it holds, for the tests that prove an
/// export is what a build writes.
///
/// `manifest` is a file the archive has: the package reader insists on one, so
/// that an archive from somewhere else is not mistaken for a package this
/// module wrote.
#[cfg(test)]
fn held(archive: &[u8], manifest: &str) -> std::collections::BTreeMap<String, Vec<u8>> {
    crate::archive::unpack(archive, "site", manifest, u64::MAX, usize::MAX)
        .expect("an archive this module wrote reads back")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Read as _;

    use super::*;
    use chrono::TimeZone as _;

    fn at() -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2024, 3, 7, 14, 5, 6)
            .single()
            .expect("a moment")
    }

    #[test]
    fn an_export_is_named_after_the_site_and_the_minute() {
        // Where the site says it lives, unless that says nothing: `localhost`
        // and an address are not a site's name, and neither is nothing at all.
        // The case is kept as written, because a host's name is.
        for (base_url, want) in [
            ("https://example.com", "example.com-20240307-1405.zip"),
            ("https://example.com/blog/", "example.com-20240307-1405.zip"),
            ("http://localhost:8080", "site-20240307-1405.zip"),
            ("http://LOCALHOST", "LOCALHOST-20240307-1405.zip"),
            ("http://127.0.0.1:1313", "site-20240307-1405.zip"),
            ("http://[::1]:1313", "site-20240307-1405.zip"),
            (
                "https://Sub.Example.COM/x",
                "Sub.Example.COM-20240307-1405.zip",
            ),
            (
                "https://user:pw@example.com:8443/x",
                "example.com-20240307-1405.zip",
            ),
            // Without a scheme there is no host to read.
            ("example.com", "site-20240307-1405.zip"),
            ("", "site-20240307-1405.zip"),
            ("://nope", "site-20240307-1405.zip"),
            ("https://例子.中国/", "例子.中国-20240307-1405.zip"),
        ] {
            assert_eq!(export_name(base_url, at()), want, "{base_url}");
        }
    }

    #[test]
    fn an_attachment_name_is_written_the_way_go_writes_one() {
        // A name that is all token characters stands as it is; anything else
        // has to be quoted, and a name outside ASCII has to be encoded.
        assert_eq!(
            format_attachment("example.com-20240307-1405.zip"),
            "attachment; filename=example.com-20240307-1405.zip"
        );
        assert_eq!(
            format_attachment("my site.zip"),
            "attachment; filename=\"my site.zip\""
        );
        assert_eq!(
            format_attachment("a\"b.zip"),
            "attachment; filename=\"a\\\"b.zip\""
        );
        assert_eq!(
            format_attachment("例子.中国-20240307-1405.zip"),
            "attachment; filename*=utf-8''%E4%BE%8B%E5%AD%90.%E4%B8%AD%E5%9B%BD-20240307-1405.zip"
        );
        // `%` is a token character and needs no encoding, so a name of one is
        // written as it stands -- encoding it would be a file name nobody
        // asked for. What does need encoding is anything outside ASCII.
        assert_eq!(
            format_attachment("100%.zip"),
            "attachment; filename=100%.zip"
        );
        // A `*` is a token character too, but RFC 2231 reserves it, so a name
        // that needs encoding and holds one has to escape it.
        assert_eq!(
            format_attachment("star*例子.zip"),
            "attachment; filename*=utf-8''star%2A%E4%BE%8B%E5%AD%90.zip"
        );
        // A space and a quote are neither: the name is quoted, and the quote
        // inside it is escaped.
    }

    #[test]
    fn what_an_export_holds_is_what_a_build_writes() {
        let root = project("holds");
        std::fs::create_dir_all(root.join("static")).expect("a static directory");
        std::fs::write(root.join("static/robots.txt"), "User-agent: *\n").expect("a static file");

        let packed = pack(&root, at()).expect("the site exports");
        let mut archive = Vec::new();
        {
            let mut file = std::fs::File::open(&packed.file).expect("the archive");
            file.read_to_end(&mut archive).expect("its bytes");
        }
        let got = held(&archive, "index.html");

        // What a build of the same project writes, into a directory of its own.
        let elsewhere =
            std::env::temp_dir().join(format!("kite-export-build-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&elsewhere);
        crate::build::perform(&root, Some(&elsewhere), false).expect("the site builds");
        let files = files_under(&elsewhere).expect("what it wrote");
        assert!(!files.is_empty());
        assert_eq!(got.len(), files.len(), "{files:?}");
        for name in &files {
            let want =
                std::fs::read(elsewhere.join(name.replace('/', std::path::MAIN_SEPARATOR_STR)))
                    .expect("a file the build wrote");
            assert_eq!(got.get(name), Some(&want), "{name}");
        }
        // A draft is a page the studio shows and a build never writes, so an
        // export of a server that serves drafts still leaves it out.
        assert!(
            !got.keys().any(|name| name.contains("hidden")),
            "the draft was exported: {:?}",
            got.keys().collect::<Vec<_>>()
        );

        let _ = std::fs::remove_dir_all(&elsewhere);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_site_the_index_refuses_is_refused_and_the_refusal_names_the_file() {
        let root = project("refused");
        let twin = root.join("content/posts/twin");
        std::fs::create_dir_all(&twin).expect("a second post");
        std::fs::write(
            twin.join("index.md"),
            "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ001\ntitle: Twin\nslug: twin\n\
             status: published\n---\n\nbody\n",
        )
        .expect("a post with the id of another");

        let Err(Stop::Build(message)) = pack(&root, at()) else {
            panic!("a site with a duplicate id was exported");
        };
        assert!(message.contains("content/posts/twin/index.md"), "{message}");
        assert!(
            message.contains("content: duplicate id: also claimed by content/posts/a/index.md"),
            "{message}"
        );
        // Where on this machine it was being written is not the author's to see.
        assert!(!message.contains("kite-export"), "{message}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compressed_files_are_stored_and_the_rest_are_deflated() {
        let mut files = BTreeMap::new();
        files.insert("a.png".to_owned(), vec![0x89u8; 4096]);
        files.insert("a.html".to_owned(), b"<html></html>".repeat(80));
        let root = std::env::temp_dir().join(format!("kite-export-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a directory");
        for (name, data) in &files {
            std::fs::write(root.join(name), data).expect("a file");
        }

        let names: Vec<String> = files.keys().cloned().collect();
        let mut archive = Vec::new();
        write_zip(&mut archive, &root, &names, at()).expect("an archive");
        // Both entries read back with the bytes they were written from,
        // whichever way each was stored.
        let back = held(&archive, "a.html");
        assert_eq!(back, files);

        // The picture is stored, by the method field of its own record, and the
        // page is deflated: an archive that compressed a PNG would be bigger
        // than the site.
        assert_eq!(method_of(&archive, "a.png"), 0);
        assert_eq!(method_of(&archive, "a.html"), 8);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The compression method an entry was written with, read out of the
    /// archive's central directory.
    fn method_of(archive: &[u8], name: &str) -> u16 {
        let mut at = 0;
        while at + 4 <= archive.len() {
            if archive[at..at + 4] == *b"PK\x01\x02" {
                let method = u16::from_le_bytes([archive[at + 10], archive[at + 11]]);
                let name_len = u16::from_le_bytes([archive[at + 28], archive[at + 29]]) as usize;
                let held = String::from_utf8_lossy(&archive[at + 46..at + 46 + name_len]);
                if held == name {
                    return method;
                }
            }
            at += 1;
        }
        panic!("{name} is not in the archive");
    }

    /// A project with one published post, one draft, and a page.
    ///
    /// `tag` is which test's project it is: two tests in one run build at the
    /// same time, and one of them leaving a duplicate id behind must not be
    /// the other one's duplicate id.
    fn project(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("kite-export-site-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["content/posts/a", "content/posts/hidden", "content/pages"] {
            std::fs::create_dir_all(root.join(dir)).expect("a project directory");
        }
        std::fs::write(
            root.join("kite.yaml"),
            "site:\n  title: Export\n  baseURL: https://example.com\n",
        )
        .expect("a config");
        std::fs::write(
            root.join("content/posts/a/index.md"),
            "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ001\ntitle: A post\nslug: a\n\
             status: published\npublished_at: 2026-01-01T00:00:00Z\n---\n\n# A post\n\nbody\n",
        )
        .expect("a post");
        // A draft the studio shows and a build never writes.
        std::fs::write(
            root.join("content/posts/hidden/index.md"),
            "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ950\ntitle: Hidden\nslug: hidden\n\
             status: draft\n---\n\nsecret\n",
        )
        .expect("a draft");
        std::fs::write(
            root.join("content/pages/about.md"),
            "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ900\ntitle: About\nslug: about\n\
             status: published\n---\n\nAbout this site.\n",
        )
        .expect("a page");
        root
    }

    #[test]
    fn backup_export_packs_markdown_config_and_excludes_secrets() {
        let root = project("backup");
        std::fs::create_dir_all(root.join("content/posts/探针b")).unwrap();
        std::fs::write(
            root.join("content/posts/探针b/index.md"),
            "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ002\ntitle: 探针b\nslug: 探针b\nstatus: draft\n---\n\n内容\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("static")).unwrap();
        std::fs::write(root.join("static/robots.txt"), "User-agent: *\n").unwrap();
        std::fs::create_dir_all(root.join(".kite/secrets")).unwrap();
        std::fs::write(root.join(".kite/secrets/account.json"), "secret").unwrap();
        std::fs::create_dir_all(root.join("public")).unwrap();
        std::fs::write(root.join("public/index.html"), "<html>").unwrap();

        let packed = pack_backup(&root, Local::now()).expect("backup packs");
        let raw = std::fs::read(&packed.file).unwrap();
        let files = crate::archive::unpack_any(&raw, 16 << 20, 200).expect("backup unpacks");

        assert!(files.contains_key("kite.yaml"));
        assert!(files.contains_key("kite-backup.json"));
        assert!(files.contains_key("content/posts/a/index.md"));
        assert!(files.contains_key("content/posts/hidden/index.md"));
        assert!(files.contains_key("content/posts/探针b/index.md"));
        assert!(files.contains_key("content/pages/about.md"));
        assert!(files.contains_key("static/robots.txt"));
        assert!(!files.keys().any(|k| k.starts_with(".kite/")));
        assert!(!files.keys().any(|k| k.starts_with("public/")));

        let _ = std::fs::remove_dir_all(&root);
    }
}
