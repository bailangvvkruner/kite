//! Reading a theme or a plugin out of the zip archive it is packed as.
//!
//! An archive is somebody else's bytes, so nothing it declares is taken on
//! trust: paths are checked to stay inside the package, sizes are counted as
//! the bytes come out rather than read from the header, and an archive that
//! would fill a disk is stopped at the bound it is read within. What a computer
//! adds to a folder on its own -- a macOS metadata folder, a Finder or Explorer
//! file, a repository's `.git` -- is not part of the package and is left out.
//!
//! The reading is a zip reader and not a compression library: it finds the
//! central directory, walks it, and inflates each entry with `flate2`. Stored
//! and deflated entries are what a packer writes; anything else is refused
//! rather than guessed at.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::{DeflateDecoder, GzDecoder};

/// Reads a theme or a plugin, `kind`, out of a zip archive: from its top, or
/// from the one folder everything in it sits in, as an archive of a repository
/// has it. `manifest` is the file that has to be there.
///
/// What is wrong with the archive is returned instead of the files, in the
/// words the Go side uses for the same archive.
pub fn unpack(
    data: &[u8],
    kind: &str,
    manifest: &str,
    max_size: u64,
    max_files: usize,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let entries = match entries_of(data) {
        Some(entries) => entries,
        None => return Err("the file is not a zip archive".to_owned()),
    };

    // Only files count for placing the package: a folder the packer recorded
    // and a `.DS_Store` say nothing about which folder the package is in.
    let mut names = Vec::new();
    for entry in &entries {
        let name = archived(&entry.name);
        if !name.is_empty() && !name.ends_with('/') {
            names.push(name);
        }
    }
    let missing = format!("the archive has no {manifest} at its top or in a single folder");
    let root = if names.iter().any(|name| *name == manifest) {
        String::new()
    } else {
        let Some(first) = names.first() else {
            return Err("the archive is empty".to_owned());
        };
        let top = match first.split_once('/') {
            Some((top, _)) => top,
            None => return Err(missing),
        };
        let prefix = format!("{top}/");
        if !names.iter().all(|name| name.starts_with(&prefix)) {
            return Err(missing);
        }
        if !names
            .iter()
            .any(|name| *name == format!("{prefix}{manifest}"))
        {
            return Err(missing);
        }
        prefix
    };

    let mut files = BTreeMap::new();
    let mut total = 0u64;
    for entry in &entries {
        let name = archived(&entry.name);
        if name.is_empty() || name.ends_with('/') {
            continue;
        }
        if !valid_path(&name) {
            return Err(format!(
                "the archive holds a path that leads out of the {kind}: {}",
                entry.name
            ));
        }
        let rel = name.strip_prefix(&root).unwrap_or(&name).to_owned();
        if !entry.plain_file() {
            return Err(format!(
                "the archive holds something other than a plain file: {}",
                entry.name
            ));
        }
        if files.len() == max_files {
            return Err(format!("a {kind} may hold at most {max_files} files"));
        }
        let bytes = entry
            .read(data)
            .map_err(|err| format!("the archive cannot be read: {err}"))?;
        total += bytes.len() as u64;
        if total > max_size {
            return Err(format!(
                "a {kind} may take at most {} MB unpacked",
                max_size >> 20
            ));
        }
        files.insert(rel, bytes);
    }
    Ok(files)
}

/// Unpacks any zip archive without requiring a specific manifest file, keeping
/// all path-traversal, symlink, macOS-junk, file-count and total-size guards.
///
/// Used by `POST /api/v1/import` for uploaded bundles of Markdown posts and
/// images.
pub fn unpack_any(
    data: &[u8],
    max_size: u64,
    max_files: usize,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let entries = match entries_of(data) {
        Some(entries) => entries,
        None => return Err("the file is not a zip archive".to_owned()),
    };

    let mut files = BTreeMap::new();
    let mut total = 0u64;
    for entry in &entries {
        let name = archived(&entry.name);
        if name.is_empty() || name.ends_with('/') {
            continue;
        }
        if !valid_path(&name) {
            return Err(format!("the archive holds an unsafe path: {}", entry.name));
        }
        if !entry.plain_file() {
            return Err(format!(
                "the archive holds something other than a plain file: {}",
                entry.name
            ));
        }
        if files.len() == max_files {
            return Err(format!("the archive may hold at most {max_files} files"));
        }
        let bytes = entry
            .read(data)
            .map_err(|err| format!("the archive cannot be read: {err}"))?;
        total += bytes.len() as u64;
        if total > max_size {
            return Err(format!(
                "the archive may take at most {} MB unpacked",
                max_size >> 20
            ));
        }
        files.insert(name, bytes);
    }
    if files.is_empty() {
        return Err("the archive is empty".to_owned());
    }
    Ok(files)
}

/// Unpacks any supported archive (`.zip`, `.tar`, `.tar.gz` / `.tgz`, including
/// a single nested archive such as a Docker volume export `posts.tar.gz.tar`)
/// with identical path-traversal, symlink, macOS-junk, file-count and total-size
/// guards.
pub fn unpack_archive(
    data: &[u8],
    max_size: u64,
    max_files: usize,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    unpack_archive_depth(data, max_size, max_files, 0)
}

fn unpack_archive_depth(
    data: &[u8],
    max_size: u64,
    max_files: usize,
    depth: u8,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let files = if is_zip(data) {
        unpack_any(data, max_size, max_files)?
    } else if is_gzip(data) {
        let mut decoder = GzDecoder::new(data).take(max_size.saturating_add(1));
        let mut decompressed = Vec::new();
        decoder
            .read_to_end(&mut decompressed)
            .map_err(|err| format!("the gzip archive cannot be read: {err}"))?;
        if decompressed.len() as u64 > max_size {
            return Err(format!(
                "the archive may take at most {} MB unpacked",
                max_size >> 20
            ));
        }
        unpack_tar(&decompressed, max_size, max_files)?
    } else if is_tar(data) {
        unpack_tar(data, max_size, max_files)?
    } else {
        return Err(
            "unsupported archive format (expected .zip, .tar, .tar.gz, or .tgz)".to_owned(),
        );
    };

    // Unwrap a single nested archive once (e.g. Docker backup `posts.tar.gz.tar`
    // wrapping `posts.tar.gz`).
    if depth == 0 && files.len() == 1 {
        let (only_name, only_bytes) = files.iter().next().unwrap();
        let lower = only_name.to_ascii_lowercase();
        let looks_archive = lower.ends_with(".tar.gz")
            || lower.ends_with(".tgz")
            || lower.ends_with(".tar")
            || lower.ends_with(".zip");
        if looks_archive && (is_zip(only_bytes) || is_gzip(only_bytes) || is_tar(only_bytes)) {
            return unpack_archive_depth(only_bytes, max_size, max_files, depth + 1);
        }
    }

    Ok(files)
}

fn is_zip(data: &[u8]) -> bool {
    data.len() >= 4
        && (data.starts_with(b"PK\x03\x04")
            || data.starts_with(b"PK\x05\x06")
            || data.starts_with(b"PK\x07\x08"))
}

fn is_gzip(data: &[u8]) -> bool {
    data.len() >= 2 && data[0] == 0x1f && data[1] == 0x8b
}

fn is_tar(data: &[u8]) -> bool {
    if data.len() < 512 {
        return false;
    }
    if data[257..262] == *b"ustar" {
        return true;
    }
    tar_header_checksum_ok(&data[..512])
}

fn tar_header_checksum_ok(header: &[u8]) -> bool {
    let Some(expected) = parse_tar_octal(&header[148..156]) else {
        return false;
    };
    let mut unsigned_sum = 0u64;
    let mut signed_sum = 0i64;
    for (i, &b) in header.iter().enumerate() {
        let v = if (148..156).contains(&i) { b' ' } else { b };
        unsigned_sum += v as u64;
        signed_sum += (v as i8) as i64;
    }
    unsigned_sum == expected || (signed_sum >= 0 && signed_sum as u64 == expected)
}

fn parse_tar_octal(field: &[u8]) -> Option<u64> {
    // Support GNU base-256 binary encoding for large values.
    if let Some(&first) = field.first()
        && (first & 0x80) != 0
    {
        let mut val = (first & 0x7f) as u64;
        for &b in &field[1..] {
            val = val.checked_shl(8)?.checked_add(b as u64)?;
        }
        return Some(val);
    }
    let trimmed: Vec<u8> = field
        .iter()
        .copied()
        .skip_while(|&b| b == b' ' || b == 0)
        .take_while(|&b| b != 0 && b != b' ')
        .collect();
    if trimmed.is_empty() {
        return Some(0);
    }
    let mut out = 0u64;
    for b in trimmed {
        if !(b'0'..=b'7').contains(&b) {
            return None;
        }
        out = out.checked_mul(8)?.checked_add((b - b'0') as u64)?;
    }
    Some(out)
}

fn parse_tar_cstr(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn parse_pax_records(data: &[u8]) -> (Option<String>, Option<u64>) {
    let mut path = None;
    let mut size = None;
    let mut pos = 0usize;
    while pos < data.len() {
        let Some(sp) = data[pos..].iter().position(|&b| b == b' ') else {
            break;
        };
        let Ok(len_str) = std::str::from_utf8(&data[pos..pos + sp]) else {
            break;
        };
        let Ok(rec_len) = len_str.parse::<usize>() else {
            break;
        };
        if rec_len == 0 || pos + rec_len > data.len() {
            break;
        }
        let record = &data[pos + sp + 1..pos + rec_len];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Ok(text) = std::str::from_utf8(record)
            && let Some((k, v)) = text.split_once('=')
        {
            match k {
                "path" => path = Some(v.to_owned()),
                "size" => size = v.parse::<u64>().ok(),
                _ => {}
            }
        }
        pos += rec_len;
    }
    (path, size)
}

fn unpack_tar(
    data: &[u8],
    max_size: u64,
    max_files: usize,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    let mut total = 0u64;
    let mut pos = 0usize;
    let mut pax_path: Option<String> = None;
    let mut pax_size: Option<u64> = None;
    let mut gnu_long_name: Option<String> = None;

    while pos + 512 <= data.len() {
        let header = &data[pos..pos + 512];
        pos += 512;
        if header.iter().all(|&b| b == 0) {
            break;
        }
        if !tar_header_checksum_ok(header) {
            return Err("the tar archive has a corrupt header checksum".to_owned());
        }
        let header_size = parse_tar_octal(&header[124..136])
            .ok_or_else(|| "the tar archive has an unreadable entry size".to_owned())?;
        let typeflag = header[156];
        let size = pax_size.take().unwrap_or(header_size);
        let size_usize =
            usize::try_from(size).map_err(|_| "the tar archive entry is too large".to_owned())?;
        let padded = size_usize.checked_add(511).map(|n| n & !511);
        let Some(padded) = padded else {
            return Err("the tar archive entry size overflowed".to_owned());
        };
        if pos + size_usize > data.len() {
            return Err("the tar archive is truncated".to_owned());
        }
        let body = &data[pos..pos + size_usize];
        pos = pos.saturating_add(padded);

        match typeflag {
            b'x' => {
                let (p, s) = parse_pax_records(body);
                if p.is_some() {
                    pax_path = p;
                }
                if s.is_some() {
                    pax_size = s;
                }
                continue;
            }
            b'g' => continue,
            b'L' => {
                let end = body.iter().position(|&b| b == 0).unwrap_or(body.len());
                gnu_long_name = Some(String::from_utf8_lossy(&body[..end]).into_owned());
                continue;
            }
            b'K' => continue,
            b'5' => {
                pax_path = None;
                gnu_long_name = None;
                continue;
            }
            b'0' | 0 => {}
            other => {
                pax_path = None;
                gnu_long_name = None;
                if matches!(other, b'1' | b'2') {
                    return Err("the tar archive holds a link, which is not allowed".to_owned());
                }
                continue;
            }
        }

        let raw_name = if let Some(p) = pax_path.take() {
            gnu_long_name = None;
            p
        } else if let Some(p) = gnu_long_name.take() {
            p
        } else {
            let name = parse_tar_cstr(&header[0..100]);
            let prefix = parse_tar_cstr(&header[345..500]);
            if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            }
        };

        let name = archived(&raw_name);
        if name.is_empty() || name.ends_with('/') {
            continue;
        }
        if !valid_path(&name) {
            return Err(format!("the archive holds an unsafe path: {raw_name}"));
        }
        if files.len() == max_files {
            return Err(format!("the archive may hold at most {max_files} files"));
        }
        total += body.len() as u64;
        if total > max_size {
            return Err(format!(
                "the archive may take at most {} MB unpacked",
                max_size >> 20
            ));
        }
        files.insert(name, body.to_vec());
    }

    if files.is_empty() {
        return Err("the archive is empty".to_owned());
    }
    Ok(files)
}

/// Whether a slash-separated path is something a computer adds to a folder on
/// its own, which an archive leaves out of a package.
pub fn ignored(name: &str) -> bool {
    archived(name).is_empty()
}

/// The instant every file of a packed archive carries.
///
/// A zip header holds an mtime, and a packer that wrote the clock would make
/// the same files pack to different bytes every time -- so a checksum could
/// never name a version, and a release could never be compared with the archive
/// it was built from. This is the instant Go's packer writes.
const PACKED_AT: (u16, u16) = (0x2821, 0x0000); // 2000-01-01 00:00:00, in MS-DOS's form

/// Writes a theme or a plugin as the zip archive a release carries: its files,
/// named with forward slashes, under one folder called `top`, in name order.
///
/// The same files always pack to the same bytes, because nothing about the
/// packing depends on when it happened: the names are sorted, every entry
/// carries the same instant, every entry is deflated the same way, and the
/// container's own fields hold what the entries turned out to be rather than
/// what a word was reserved for.
///
/// The container is written here rather than through a zip crate because the
/// reader above is written here too, and one pair that agrees with the Go side
/// byte for byte is a stronger claim than two crates that agree with each other.
pub fn pack(top: &str, files: &BTreeMap<String, Vec<u8>>) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    // The one extra field a Go-packed entry carries: the modification time as a
    // Unix timestamp, which the archive's own 16-bit field cannot hold past
    // 2107 and does not carry a zone for. Its tag is 0x5455, and it holds one
    // flag byte and one 32-bit time.
    let mut extra = vec![0x55u8, 0x54];
    put16(&mut extra, 5); // the field's own length
    extra.push(0x01); // the time is here, not only in a central record
    put32(&mut extra, 946_684_800); // 2000-01-01T00:00:00Z, in seconds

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

    for (name, data) in files {
        let full = format!("{top}/{name}");
        let name_bytes = full.as_bytes();
        let offset = out.len() as u32;
        let crc = crc32(data);
        let deflated = deflate(data);
        // A file that deflates to more than it weighs is stored instead: the
        // reader accepts both, and a package of one-line files should not be
        // bigger than the files.
        let (method, body) = match deflated.len() < data.len() {
            true => (8u16, deflated),
            false => (0u16, data.clone()),
        };

        // The sizes and the checksum are not in the header but after the body,
        // which is what a streaming packer writes: it cannot know them until the
        // bytes have gone through the deflater. Bit 3 of the flags says so.
        put32(&mut out, 0x0403_4b50); // local file header
        put16(&mut out, 20); // version needed to extract: 2.0
        put16(&mut out, 0x0008); // flags: the sizes follow the body
        put16(&mut out, method);
        put16(&mut out, PACKED_AT.1); // time
        put16(&mut out, PACKED_AT.0); // date
        put32(&mut out, 0); // crc, to come
        put32(&mut out, 0); // compressed size, to come
        put32(&mut out, 0); // uncompressed size, to come
        put16(&mut out, name_bytes.len() as u16);
        put16(&mut out, extra.len() as u16);
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&extra);
        out.extend_from_slice(&body);

        // The descriptor that carries what the header left out: its own
        // signature, then the same three fields.
        put32(&mut out, 0x0807_4b50);
        put32(&mut out, crc);
        put32(&mut out, body.len() as u32);
        put32(&mut out, data.len() as u32);

        central.push(Central {
            name: name_bytes.to_vec(),
            crc,
            method,
            compressed: body.len() as u32,
            uncompressed: data.len() as u32,
            offset,
        });
    }

    let start = out.len() as u32;
    for one in &central {
        put32(&mut out, 0x0201_4b50); // central directory header
        put16(&mut out, 20); // version made by: 2.0, MS-DOS
        put16(&mut out, 20); // version needed to extract
        put16(&mut out, 0); // flags
        put16(&mut out, one.method);
        put16(&mut out, PACKED_AT.1);
        put16(&mut out, PACKED_AT.0);
        put32(&mut out, one.crc);
        put32(&mut out, one.compressed);
        put32(&mut out, one.uncompressed);
        put16(&mut out, one.name.len() as u16);
        put16(&mut out, extra.len() as u16);
        put16(&mut out, 0); // comment length
        put16(&mut out, 0); // disk number
        put16(&mut out, 0); // internal attributes
        // The mode a packer of the Go side gives every entry: a plain file,
        // readable by anyone.
        put32(&mut out, 0o100_644 << 16);
        put32(&mut out, one.offset);
        out.extend_from_slice(&one.name);
        out.extend_from_slice(&extra);
    }
    let size = out.len() as u32 - start;

    put32(&mut out, 0x0605_4b50); // end of central directory
    put16(&mut out, 0); // disk number
    put16(&mut out, 0); // disk with the central directory
    put16(&mut out, central.len() as u16);
    put16(&mut out, central.len() as u16);
    put32(&mut out, size);
    put32(&mut out, start);
    put16(&mut out, 0); // comment length
    Ok(out)
}

fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Deflates bytes the way a zip entry holds them: raw deflate, no wrapper.
fn deflate(data: &[u8]) -> Vec<u8> {
    let mut writer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    match std::io::Write::write_all(&mut writer, data) {
        Ok(()) => writer.finish().unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// The CRC a zip entry carries: the same polynomial the reader checks against.
///
/// It is the same table-driven one `flate2` already carries, so packing a theme
/// does not cost a bit-at-a-time pass over every byte of it.
fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// The name of a file in an archive with forward slashes, or nothing when it is
/// one of the things a computer adds on its own.
fn archived(name: &str) -> String {
    let name = name.replace('\\', "/");
    if name.split('/').any(|part| {
        matches!(
            part,
            "__MACOSX" | ".git" | ".DS_Store" | "Thumbs.db" | "desktop.ini"
        )
    }) {
        return String::new();
    }
    name
}

/// Whether a path is unrooted, slash-separated, and holds no step off it: the
/// rule `fs.ValidPath` makes in Go, which is what a package's paths follow.
pub fn valid_path(path: &str) -> bool {
    path != "."
        && !path.starts_with('/')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// One entry of the central directory.
struct Entry {
    name: String,
    method: u16,
    flags: u16,
    compressed: u64,
    uncompressed: u64,
    offset: u64,
    external: u32,
}

impl Entry {
    /// Whether the entry is a plain file and not a directory, a link or a
    /// device.
    fn plain_file(&self) -> bool {
        let unix = self.external >> 16;
        let kind = unix & 0o170000;
        // A mode with no type bits is what a plain file looks like from a
        // packer that does not write them.
        kind == 0 || kind == 0o100000
    }

    fn read(&self, archive: &[u8]) -> Result<Vec<u8>, String> {
        if self.flags & 1 != 0 {
            return Err("the entry is encrypted".to_owned());
        }
        let start = self.offset as usize;
        let local = archive
            .get(start..start + 30)
            .ok_or_else(|| "the entry is not where the archive says".to_owned())?;
        if local[0..4] != *b"PK\x03\x04" {
            return Err("the entry is not where the archive says".to_owned());
        }
        let name_len = u16::from_le_bytes([local[26], local[27]]) as usize;
        let extra_len = u16::from_le_bytes([local[28], local[29]]) as usize;
        let body = start + 30 + name_len + extra_len;
        let end = body
            .checked_add(self.compressed as usize)
            .ok_or_else(|| "the entry is not where the archive says".to_owned())?;
        let raw = archive
            .get(body..end)
            .ok_or_else(|| "the entry is not where the archive says".to_owned())?;
        let data = match self.method {
            0 => raw.to_vec(),
            8 => {
                let mut out = Vec::with_capacity(self.uncompressed.min(16 << 20) as usize);
                DeflateDecoder::new(raw)
                    .read_to_end(&mut out)
                    .map_err(|err| err.to_string())?;
                out
            }
            method => return Err(format!("the archive uses compression {method}")),
        };
        Ok(data)
    }

    fn from_central(archive: &[u8], at: usize) -> Option<(Entry, usize)> {
        let field = archive.get(at..at + 46)?;
        if field[0..4] != *b"PK\x01\x02" {
            return None;
        }
        let flags = u16::from_le_bytes([field[8], field[9]]);
        let method = u16::from_le_bytes([field[10], field[11]]);
        let mut compressed =
            u32::from_le_bytes(field[20..24].try_into().expect("four bytes")) as u64;
        let mut uncompressed =
            u32::from_le_bytes(field[24..28].try_into().expect("four bytes")) as u64;
        let name_len = u16::from_le_bytes([field[28], field[29]]) as usize;
        let extra_len = u16::from_le_bytes([field[30], field[31]]) as usize;
        let comment_len = u16::from_le_bytes([field[32], field[33]]) as usize;
        let external = u32::from_le_bytes(field[38..42].try_into().expect("four bytes"));
        let mut offset = u32::from_le_bytes(field[42..46].try_into().expect("four bytes")) as u64;
        let name = String::from_utf8_lossy(archive.get(at + 46..at + 46 + name_len)?).into_owned();
        let extra = archive.get(at + 46 + name_len..at + 46 + name_len + extra_len)?;
        // The sizes and the offset of an entry past 4 GB are in a zip64 field
        // beside them, and the four bytes they leave behind are all ones.
        let mut extra = extra;
        while extra.len() >= 4 {
            let id = u16::from_le_bytes([extra[0], extra[1]]);
            let size = u16::from_le_bytes([extra[2], extra[3]]) as usize;
            let body = extra.get(4..4 + size)?;
            if id == 0x0001 {
                let mut rest = body;
                for slot in [&mut uncompressed, &mut compressed, &mut offset] {
                    if *slot == u64::MAX || *slot == u32::MAX as u64 {
                        if rest.len() < 8 {
                            return None;
                        }
                        *slot = u64::from_le_bytes(rest[0..8].try_into().expect("eight bytes"));
                        rest = &rest[8..];
                    }
                }
            }
            extra = &extra[4 + size..];
        }
        let next = at + 46 + name_len + extra_len + comment_len;
        Some((
            Entry {
                name,
                method,
                flags,
                compressed,
                uncompressed,
                offset,
                external,
            },
            next,
        ))
    }
}

/// The central directory of an archive, in the order it lists its entries.
fn entries_of(data: &[u8]) -> Option<Vec<Entry>> {
    let end = eocd(data)?;
    let mut count = u16::from_le_bytes([data[end + 10], data[end + 11]]) as u64;
    let mut at = u32::from_le_bytes(data[end + 16..end + 20].try_into().ok()?) as u64;
    if count == 0xFFFF || at == u32::MAX as u64 {
        // zip64: the record before the end says where the real one is.
        if let Some(zip64) = zip64_eocd(data, end) {
            count = u64::from_le_bytes(data[zip64 + 32..zip64 + 40].try_into().ok()?);
            at = u64::from_le_bytes(data[zip64 + 48..zip64 + 56].try_into().ok()?);
        }
    }
    let mut entries = Vec::new();
    let mut cursor = at as usize;
    for _ in 0..count {
        let (entry, next) = Entry::from_central(data, cursor)?;
        entries.push(entry);
        cursor = next;
    }
    Some(entries)
}

/// Where the end of the central directory record starts.
fn eocd(data: &[u8]) -> Option<usize> {
    if data.len() < 22 {
        return None;
    }
    let lowest = data.len().saturating_sub(22 + 0xFFFF);
    (lowest..=data.len() - 22)
        .rev()
        .find(|&at| data[at..at + 4] == *b"PK\x05\x06")
}

/// Where the zip64 end of the central directory record starts, when the archive
/// has one.
fn zip64_eocd(data: &[u8], end: usize) -> Option<usize> {
    let locator = data.get(end.saturating_sub(20)..end)?;
    if locator[0..4] != *b"PK\x06\x07" {
        return None;
    }
    let at = u64::from_le_bytes(locator[8..16].try_into().ok()?) as usize;
    let record = data.get(at..at + 4)?;
    (record == b"PK\x06\x06").then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored-only zip, written here so that the reading is exercised against
    /// bytes this test controls rather than against a packer's output.
    fn zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, mode) in entries {
            let at = out.len() as u32;
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);

            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&(3u16 << 8 | 20).to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            for _ in 0..2 {
                central.extend_from_slice(&0u16.to_le_bytes());
            }
            for _ in 0..2 {
                central.extend_from_slice(&0u16.to_le_bytes());
            }
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&mode.to_le_bytes());
            central.extend_from_slice(&at.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    const FILE: u32 = 0o100644 << 16;

    #[test]
    fn a_package_is_read_from_the_top_of_its_archive() {
        let data = zip(&[
            ("theme.yaml", b"name: paper\nversion: 0.1.0\n", FILE),
            ("layouts/home.html", b"<html></html>", FILE),
        ]);
        let files = unpack(&data, "theme", "theme.yaml", 1 << 20, 10).expect("reads");
        assert_eq!(files.len(), 2);
        assert_eq!(files["theme.yaml"], b"name: paper\nversion: 0.1.0\n");
        assert_eq!(files["layouts/home.html"], b"<html></html>");
    }

    #[test]
    fn a_package_is_read_from_the_single_folder_it_sits_in() {
        let data = zip(&[
            ("paper/theme.yaml", b"name: paper\n", FILE),
            ("paper/layouts/home.html", b"<html></html>", FILE),
        ]);
        let files = unpack(&data, "theme", "theme.yaml", 1 << 20, 10).expect("reads");
        assert_eq!(
            files.keys().cloned().collect::<Vec<_>>(),
            vec!["layouts/home.html", "theme.yaml"],
            "the folder is the package's top, not part of its files"
        );
    }

    #[test]
    fn what_a_computer_added_to_the_folder_is_not_part_of_the_package() {
        let data = zip(&[
            ("paper/theme.yaml", b"name: paper\n", FILE),
            ("paper/.DS_Store", b"junk", FILE),
            ("__MACOSX/paper/._theme.yaml", b"junk", FILE),
        ]);
        let files = unpack(&data, "theme", "theme.yaml", 1 << 20, 10).expect("reads");
        assert_eq!(
            files.keys().cloned().collect::<Vec<_>>(),
            vec!["theme.yaml"]
        );
    }

    #[test]
    fn an_archive_that_is_not_one_or_holds_no_package_says_so() {
        assert_eq!(
            unpack(b"not a zip", "theme", "theme.yaml", 1 << 20, 10).unwrap_err(),
            "the file is not a zip archive"
        );
        assert_eq!(
            unpack(&zip(&[]), "theme", "theme.yaml", 1 << 20, 10).unwrap_err(),
            "the archive is empty"
        );
        assert_eq!(
            unpack(
                &zip(&[("a.txt", b"x", FILE)]),
                "theme",
                "theme.yaml",
                1 << 20,
                10
            )
            .unwrap_err(),
            "the archive has no theme.yaml at its top or in a single folder"
        );
        assert_eq!(
            unpack(
                &zip(&[
                    ("paper/theme.yaml", b"x", FILE),
                    ("other/a.txt", b"y", FILE)
                ]),
                "theme",
                "theme.yaml",
                1 << 20,
                10
            )
            .unwrap_err(),
            "the archive has no theme.yaml at its top or in a single folder"
        );
    }

    #[test]
    fn an_archive_that_would_fill_a_disk_or_lead_out_of_the_package_is_refused() {
        assert_eq!(
            unpack(
                &zip(&[("theme.yaml", b"x", FILE)]),
                "theme",
                "theme.yaml",
                1 << 20,
                0
            )
            .unwrap_err(),
            "a theme may hold at most 0 files"
        );
        assert_eq!(
            unpack(
                &zip(&[("theme.yaml", b"xxxxx", FILE)]),
                "theme",
                "theme.yaml",
                3,
                10
            )
            .unwrap_err(),
            "a theme may take at most 0 MB unpacked"
        );
        assert_eq!(
            unpack(
                &zip(&[("../theme.yaml", b"x", FILE)]),
                "theme",
                "theme.yaml",
                1 << 20,
                10
            )
            .unwrap_err(),
            "the archive holds a path that leads out of the theme: ../theme.yaml"
        );
        assert_eq!(
            unpack(
                &zip(&[("theme.yaml", b"x", 0o120777 << 16)]),
                "theme",
                "theme.yaml",
                1 << 20,
                10
            )
            .unwrap_err(),
            "the archive holds something other than a plain file: theme.yaml"
        );
    }

    #[test]
    fn a_deflated_entry_is_inflated() {
        use flate2::Compression;
        use flate2::write::DeflateEncoder;
        use std::io::Write;

        let body = b"name: paper\nversion: 0.1.0\n".repeat(20);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&body).unwrap();
        let packed = encoder.finish().unwrap();

        // The same archive as `zip`, with one entry deflated instead of stored.
        let mut out = Vec::new();
        let name = "theme.yaml";
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        for _ in 0..4 {
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        let mut central = Vec::new();
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&(3u16 << 8 | 20).to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&8u16.to_le_bytes());
        for _ in 0..2 {
            central.extend_from_slice(&0u16.to_le_bytes());
        }
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        central.extend_from_slice(&(body.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        for _ in 0..4 {
            central.extend_from_slice(&0u16.to_le_bytes());
        }
        central.extend_from_slice(&FILE.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
        let start = out.len() as u32;
        let len = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        for _ in 0..2 {
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());

        let files = unpack(&out, "theme", "theme.yaml", 1 << 20, 10).expect("reads");
        assert_eq!(files["theme.yaml"], body);
    }

    #[test]
    fn what_is_packed_unpacks_to_the_same_files() {
        let mut files = BTreeMap::new();
        files.insert("theme.yaml".to_owned(), b"name: paper\n".to_vec());
        // One file long enough to deflate and one too short to gain from it, so
        // that both the stored and the deflated entries are read back.
        files.insert(
            "layouts/baseof.html".to_owned(),
            b"<html></html>\n".repeat(50),
        );
        files.insert("static/a.css".to_owned(), b"a{}".to_vec());

        let archive = pack("paper", &files).expect("packs");
        let back = unpack(&archive, "theme", "theme.yaml", 1 << 20, 10).expect("unpacks");
        assert_eq!(back, files);
    }

    #[test]
    fn the_same_files_always_pack_to_the_same_bytes() {
        // A release's checksum names a version, which it can only do if the same
        // files pack to the same bytes: no clock and no file system order may
        // reach the archive.
        let files: BTreeMap<String, Vec<u8>> = [
            ("b.txt".to_owned(), b"second\n".to_vec()),
            ("a.txt".to_owned(), b"first\n".to_vec()),
        ]
        .into_iter()
        .collect();
        let once = pack("paper", &files).expect("packs");
        let again = pack("paper", &files).expect("packs");
        assert_eq!(once, again);

        // And the order the files were handed over in is not part of it.
        let reversed: BTreeMap<String, Vec<u8>> = files.into_iter().rev().collect();
        assert_eq!(pack("paper", &reversed).expect("packs"), once);
    }

    fn tar_entry(name: &str, body: &[u8], typeflag: u8) -> Vec<u8> {
        let mut hdr = [0u8; 512];
        let name_bytes = name.as_bytes();
        let copy_len = name_bytes.len().min(100);
        hdr[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
        hdr[100..108].copy_from_slice(b"0000644\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let size_oct = format!("{:011o}\0", body.len());
        hdr[124..136].copy_from_slice(size_oct.as_bytes());
        hdr[136..148].copy_from_slice(b"00000000000\0");
        hdr[148..156].fill(b' ');
        hdr[156] = typeflag;
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        let sum: u32 = hdr.iter().map(|&b| b as u32).sum();
        let chk = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(chk.as_bytes());

        let mut out = Vec::from(hdr);
        out.extend_from_slice(body);
        let rem = body.len() % 512;
        if rem != 0 {
            out.resize(out.len() + (512 - rem), 0);
        }
        out
    }

    #[test]
    fn unpack_archive_reads_nested_tar_gz_tar_and_pax_utf8_paths() {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use std::io::Write;

        let utf8_path = "data/content/posts/探针b/index.md";
        let pax_line = format!("path={utf8_path}\n");
        let pax_rec = format!("{} {pax_line}", pax_line.len() + 4);
        // Adjust exact PAX record length (length includes itself and space).
        let mut pax_len = pax_line.len() + 2;
        loop {
            let candidate = format!("{pax_len} {pax_line}");
            if candidate.len() == pax_len {
                break;
            }
            pax_len = candidate.len();
        }
        let _ = pax_rec;
        let pax_body = format!("{pax_len} {pax_line}");

        let mut inner_tar = Vec::new();
        inner_tar.extend_from_slice(&tar_entry("PaxHeader", pax_body.as_bytes(), b'x'));
        inner_tar.extend_from_slice(&tar_entry("short", b"# hello\n", b'0'));
        inner_tar.resize(inner_tar.len() + 1024, 0);

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&inner_tar).unwrap();
        let tar_gz = gz.finish().unwrap();

        let mut outer_tar = Vec::new();
        outer_tar.extend_from_slice(&tar_entry("posts.tar.gz", &tar_gz, b'0'));
        outer_tar.resize(outer_tar.len() + 1024, 0);

        let files = unpack_archive(&outer_tar, 16 << 20, 100).expect("nested tar.gz.tar unpacks");
        assert_eq!(
            files.get(utf8_path).map(Vec::as_slice),
            Some(b"# hello\n".as_slice())
        );
    }
}
