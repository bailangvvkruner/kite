//! The files an item keeps beside it.
//!
//! A page bundle is a directory; everything in it that is not a source is
//! published next to the page, and the markdown links one by its name alone.
//! So what counts as a file of the bundle is a convention, not a listing: the
//! rules below are the ones a build publishes by, and a studio that showed a
//! different set would offer links the site does not serve.
//!
//! The walk is the Go side's (`internal/build.BundleFiles`), down to the order:
//! names sorted within a directory, depth first, so a bundle's files arrive in
//! one fixed order that both implementations can be compared on.

use std::path::{Path, PathBuf};

use crate::paths::is_markdown;
use crate::scan::BUNDLE_INDEX;

/// One file of a bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path within the bundle, which is how the markdown links it.
    pub name: String,
    /// Where it lives in the repository, slash separated and relative to the
    /// project root.
    pub path: String,
    pub size: u64,
}

/// Lists the files a bundle publishes, in the order a build walks it.
///
/// A bundle that does not exist lists nothing: a single file item, or one whose
/// folder was removed while the index still remembers it, is an empty list
/// rather than an error.
pub fn files(root: &Path, dir: &str) -> std::io::Result<Vec<File>> {
    let start = join(root, dir);
    match std::fs::metadata(&start) {
        Ok(meta) if meta.is_dir() => {}
        _ => return Ok(Vec::new()),
    }
    let mut out = Vec::new();
    walk(&start, dir, "", &mut out)?;
    Ok(out)
}

fn walk(dir: &Path, bundle: &str, within: &str, out: &mut Vec<File>) -> std::io::Result<()> {
    for (name, path, is_dir) in entries(dir)? {
        let inside = match within.is_empty() {
            true => name.clone(),
            false => format!("{within}/{name}"),
        };
        if is_dir {
            // Hidden folders are not published, and another item's bundle is
            // that item's business.
            if name.starts_with('.') || path.join(BUNDLE_INDEX).is_file() {
                continue;
            }
            walk(&path, bundle, &inside, out)?;
            continue;
        }
        if name.starts_with('.') || is_markdown(&name) {
            continue; // a source is rendered, not published
        }
        // A file may be gone between the listing and the stat; a build skips
        // it rather than failing the whole page.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        out.push(File {
            name: inside.clone(),
            path: format!("{bundle}/{inside}"),
            size: meta.len(),
        });
    }
    Ok(())
}

/// A directory's entries, sorted by name, the way `fs.ReadDir` sorts them.
fn entries(dir: &Path) -> std::io::Result<Vec<(String, PathBuf, bool)>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        out.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
            is_dir,
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// A project relative, slash separated path as a path on this machine.
fn join(root: &Path, relative: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for part in relative.split('/').filter(|part| !part.is_empty()) {
        out.push(part);
    }
    out
}

/// What a browser takes a file of this name for.
///
/// The name's extension is folded to lower case first, the way the Go side asks
/// (`strings.ToLower(path.Ext(name))`): the case of an extension is not a
/// different kind of file.
///
/// The table is `mime.TypeByExtension`, which on Windows and on Unix is more
/// than a table: Go adds what the operating system says, so `woff2` has a type
/// on Linux and none here, and `csv` is a spreadsheet here and text there.
/// Only the entries Go itself carries are portable, and those are the ones this
/// table was compared against; the rest are what this machine answered, kept so
/// that the studio shows what the deployment beside it shows.
pub fn type_of(name: &str) -> String {
    let ext = extension(name).to_lowercase();
    match TYPES.iter().find(|(known, _)| *known == ext) {
        Some((_, media)) => (*media).to_owned(),
        None => String::new(),
    }
}

/// The extension of a file's name, including the dot, as Go's `path.Ext` reads
/// it: the last dot in the last element, and nothing at all without one.
pub fn extension(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut at = bytes.len();
    while at > 0 && bytes[at - 1] != b'/' {
        at -= 1;
        if bytes[at] == b'.' {
            return name[at..].to_owned();
        }
    }
    String::new()
}

/// Extensions, lowercased, to the type Go answers for them here.
const TYPES: &[(&str, &str)] = &[
    (".avif", "image/avif"),
    (".css", "text/css; charset=utf-8"),
    (".csv", "application/vnd.ms-excel"),
    (".gif", "image/gif"),
    (".htm", "text/html; charset=utf-8"),
    (".html", "text/html; charset=utf-8"),
    (".ico", "image/x-icon"),
    (".jpeg", "image/jpeg"),
    (".jpg", "image/jpeg"),
    (".js", "text/javascript; charset=utf-8"),
    (".json", "application/json"),
    (".m4a", "audio/mp4"),
    (".mjs", "text/javascript; charset=utf-8"),
    (".mp3", "audio/mpeg"),
    (".mp4", "video/mp4"),
    (".ogg", "audio/ogg"),
    (".pdf", "application/pdf"),
    (".png", "image/png"),
    (".svg", "image/svg+xml"),
    (".txt", "text/plain; charset=utf-8"),
    (".wasm", "application/wasm"),
    (".webm", "video/webm"),
    (".webp", "image/webp"),
    (".xml", "text/xml; charset=utf-8"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A project with one bundle and the files a walk has to sort out.
    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let bundle = root.join("content/posts/one");
        fs::create_dir_all(bundle.join("nested")).unwrap();
        fs::create_dir_all(bundle.join(".hidden")).unwrap();
        fs::create_dir_all(bundle.join("other")).unwrap();
        fs::write(bundle.join("index.md"), "---\ntitle: One\n---\n").unwrap();
        fs::write(bundle.join("b.png"), "pixels").unwrap();
        fs::write(bundle.join("a.jpg"), "jpeg").unwrap();
        fs::write(bundle.join("notes.MD"), "source").unwrap();
        fs::write(bundle.join(".dotfile"), "hidden").unwrap();
        fs::write(bundle.join("nested/deep.pdf"), "pdf").unwrap();
        fs::write(bundle.join(".hidden/secret.png"), "hidden").unwrap();
        // Another item's bundle, which publishes its own files, not ours.
        fs::write(bundle.join("other/index.md"), "---\ntitle: Two\n---\n").unwrap();
        fs::write(bundle.join("other/theirs.png"), "theirs").unwrap();
        dir
    }

    #[test]
    fn a_bundle_lists_what_a_build_publishes_and_skips_what_it_does_not() {
        let dir = project();
        let listed = files(dir.path(), "content/posts/one").unwrap();
        let names: Vec<&str> = listed.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a.jpg", "b.png", "nested/deep.pdf"], "{listed:?}");
        assert_eq!(listed[0].path, "content/posts/one/a.jpg");
        assert_eq!(listed[0].size, 4);
    }

    #[test]
    fn a_bundle_that_is_not_there_lists_nothing() {
        let dir = project();
        // A single file item: its locator is a file, not a folder.
        assert!(
            files(dir.path(), "content/posts/one/index.md")
                .unwrap()
                .is_empty()
        );
        assert!(files(dir.path(), "content/posts/gone").unwrap().is_empty());
    }

    #[test]
    fn an_extension_is_the_last_dot_of_the_last_element() {
        assert_eq!(extension("a/b/c.png"), ".png");
        assert_eq!(extension("a.png/b"), "");
        assert_eq!(extension("a."), ".");
        assert_eq!(extension(".hidden"), ".hidden");
        assert_eq!(extension(""), "");
    }

    #[test]
    fn a_type_is_what_the_go_side_answers() {
        for (name, want) in [
            ("a.png", "image/png"),
            ("nested/deep.JPG", "image/jpeg"), // the case is folded before asking
            ("a.jpeg", "image/jpeg"),
            ("a.svg", "image/svg+xml"),
            ("a.avif", "image/avif"),
            ("a.woff2", ""),
            ("a.unknown", ""),
            ("no-extension", ""),
        ] {
            assert_eq!(type_of(name), want, "{name}");
        }
    }
}
