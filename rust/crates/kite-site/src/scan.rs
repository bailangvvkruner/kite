//! Walking the content tree, the way the scanner walks it.
//!
//! The walk decides which files are items, which are a bundle's files, and
//! which are not content at all. Everything downstream trusts this answer, so
//! it is compared before anything else in the dump is.

use std::fs;
use std::path::{Path, PathBuf};

use crate::item::{self, Item};
use crate::types::{Kind, Layout};

/// Where content lives, relative to the project root.
pub const CONTENT_DIR: &str = "content";

/// The file that carries a bundle's item.
pub const BUNDLE_INDEX: &str = "index.md";

/// The file Hugo keeps a list page's own content in, which is not content.
const HUGO_LIST_INDEX: &str = "_index.md";

/// One file that is an item.
pub struct Entry {
    pub item: Item,
}

/// One file that could not be read.
pub struct Problem {
    pub path: String,
    pub reason: String,
}

/// Reads every item under `root`, in path order, and reports what it could not
/// read. A file that will not parse does not stop the others: one broken post
/// should print a line, not hide the rest of the site.
pub fn scan(root: &Path, kinds: &[Kind]) -> (Vec<Entry>, Vec<Problem>) {
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    for kind in kinds {
        let dir = root.join(CONTENT_DIR).join(&kind.dir);
        if !dir.is_dir() {
            continue;
        }
        walk(root, kind, &dir, &mut entries, &mut problems);
    }
    entries.sort_by(|a, b| a.item.path.cmp(&b.item.path));
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    (entries, problems)
}

fn walk(
    root: &Path,
    kind: &Kind,
    dir: &Path,
    entries: &mut Vec<Entry>,
    problems: &mut Vec<Problem>,
) {
    let bundled = is_bundled(dir, root);
    for entry in sorted_entries(dir) {
        let name = entry.name.clone();
        let path = entry.path;
        if entry.is_dir {
            if name.starts_with('.') {
                continue;
            }
            walk(root, kind, &path, entries, problems);
            continue;
        }
        if !item::is_markdown(&name) || name.starts_with('.') {
            continue;
        }
        // In a bundle layout index.md carries the item and any other markdown
        // inside a bundle is one of its files; outside one, a file is an item
        // of its own.
        let locator = if kind.layout == Layout::Bundle {
            if name == BUNDLE_INDEX {
                slash(path.parent().unwrap_or(&path), root)
            } else if name.eq_ignore_ascii_case(HUGO_LIST_INDEX) || bundled {
                continue;
            } else {
                slash(&path, root)
            }
        } else {
            slash(&path, root)
        };

        let relative = slash(&path, root);
        match fs::read(&path) {
            Ok(data) => match item::decode(kind, &locator, &relative, &data) {
                Ok(item) => entries.push(Entry { item }),
                Err(reason) => problems.push(Problem {
                    path: relative,
                    reason,
                }),
            },
            Err(err) => problems.push(Problem {
                path: relative,
                reason: err.to_string(),
            }),
        }
    }
}

/// Whether a directory is a bundle or sits inside one, which decides whether
/// the markdown in it belongs to an item or is an item.
fn is_bundled(dir: &Path, type_root: &Path) -> bool {
    let mut current = Some(dir);
    while let Some(candidate) = current {
        if candidate.join(BUNDLE_INDEX).is_file() {
            return true;
        }
        if candidate == type_root {
            return false;
        }
        current = candidate.parent();
    }
    false
}

/// One thing a directory holds, before anything is read.
struct DirEntry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

/// A directory's entries in name order, so that two walks visit the same file
/// first no matter what the filesystem hands back.
fn sorted_entries(dir: &Path) -> Vec<DirEntry> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<DirEntry> = read
        .flatten()
        .map(|entry| {
            let path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path,
                is_dir,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// A project relative path with forward slashes, which is what a locator and
/// the index hold on every platform.
fn slash(path: &Path, root: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(files: &[(&str, &str)]) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("kite-site-scan-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, text) in files {
            let full = root.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }
        root
    }

    fn post() -> Kind {
        Kind {
            kind: "post".to_owned(),
            dir: "posts".to_owned(),
            layout: Layout::Bundle,
            taxonomies: vec!["tags".to_owned()],
            route: "/posts/:slug".to_owned(),
            ..Kind::default()
        }
    }

    fn page() -> Kind {
        Kind {
            kind: "page".to_owned(),
            dir: "pages".to_owned(),
            layout: Layout::Single,
            taxonomies: Vec::new(),
            route: "/:slug".to_owned(),
            ..Kind::default()
        }
    }

    #[test]
    fn a_bundle_index_carries_the_item_and_the_rest_is_its_files() {
        let root = project(&[
            ("content/posts/a/index.md", "---\nid: a\n---\n"),
            ("content/posts/a/photo.png", "x"),
            ("content/posts/a/notes.md", "---\nid: b\n---\n"),
            ("content/posts/b.md", "---\nid: c\n---\n"),
        ]);
        let (entries, problems) = scan(&root, &[post()]);
        assert_eq!(problems.len(), 0);
        let paths: Vec<&str> = entries.iter().map(|e| e.item.path.as_str()).collect();
        assert_eq!(paths, ["content/posts/a/index.md", "content/posts/b.md"]);
        assert_eq!(entries[0].item.locator, "content/posts/a");
        assert_eq!(entries[1].item.locator, "content/posts/b.md");
        assert_eq!(entries[1].item.slug, "b");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn hugos_list_index_is_not_an_item() {
        let root = project(&[
            ("content/posts/_index.md", "---\nid: list\n---\n"),
            ("content/posts/a/index.md", "---\nid: a\n---\n"),
        ]);
        let (entries, _) = scan(&root, &[post()]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].item.id, "a");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_single_file_kind_keeps_every_markdown_file() {
        let root = project(&[
            ("content/pages/about.md", "---\nid: about\n---\n"),
            ("content/pages/deep/more.md", "---\nid: more\n---\n"),
            ("content/pages/readme.txt", "not content"),
        ]);
        let (entries, _) = scan(&root, &[page()]);
        let paths: Vec<&str> = entries.iter().map(|e| e.item.path.as_str()).collect();
        assert_eq!(
            paths,
            ["content/pages/about.md", "content/pages/deep/more.md"]
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn hidden_directories_and_files_are_not_content() {
        let root = project(&[
            ("content/posts/.drafts/a/index.md", "---\nid: a\n---\n"),
            ("content/posts/.index.md", "---\nid: b\n---\n"),
            ("content/posts/real/index.md", "---\nid: c\n---\n"),
        ]);
        let (entries, _) = scan(&root, &[post()]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].item.id, "c");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_that_will_not_parse_is_a_problem_and_not_a_stop() {
        let root = project(&[
            ("content/posts/a/index.md", "---\nid: a\n"),
            ("content/posts/b/index.md", "---\nid: b\n---\n"),
        ]);
        let (entries, problems) = scan(&root, &[post()]);
        assert_eq!(entries.len(), 1);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].path, "content/posts/a/index.md");
        let _ = fs::remove_dir_all(root);
    }
}
