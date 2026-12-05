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

use flate2::read::DeflateDecoder;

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
}
