//! Walking the content tree, the way the scanner walks it.
//!
//! The walk decides which files are items, which are a bundle's files, and
//! which are not content at all. Everything downstream trusts this answer, so
//! it is compared before anything else in the dump is.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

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

/// File metadata collected once during a stat-aware scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub size: i64,
    pub mtime_ns: i64,
}

/// Output of [`scan_filtered`]: decoded entries that needed reading, paths that
/// were skipped without reading, and any files that failed to stat or parse.
pub struct Filtered {
    pub entries: Vec<(Entry, Stat)>,
    pub skipped: Vec<String>,
    pub problems: Vec<Problem>,
}

struct Candidate<'a> {
    kind: &'a Kind,
    path: PathBuf,
    locator: String,
    relative: String,
}

/// Reads every item under `root`, in path order, and reports what it could not
/// read. A file that will not parse does not stop the others: one broken post
/// should print a line, not hide the rest of the site.
pub fn scan(root: &Path, kinds: &[Kind]) -> (Vec<Entry>, Vec<Problem>) {
    let mut candidates = Vec::new();
    for kind in kinds {
        let dir = root.join(CONTENT_DIR).join(&kind.dir);
        if !dir.is_dir() {
            continue;
        }
        collect_candidates(root, kind, &dir, false, &mut candidates);
    }

    let (mut entries, mut problems) = decode_candidates(&candidates);
    entries.sort_by(|a, b| a.item.path.cmp(&b.item.path));
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    (entries, problems)
}

/// Walks the content tree with a stat-only prefilter so unchanged files are
/// never opened or parsed.
pub fn scan_filtered<F>(root: &Path, kinds: &[Kind], mut should_read: F) -> Filtered
where
    F: FnMut(&str, Stat) -> bool,
{
    let mut candidates = Vec::new();
    for kind in kinds {
        let dir = root.join(CONTENT_DIR).join(&kind.dir);
        if !dir.is_dir() {
            continue;
        }
        collect_candidates(root, kind, &dir, false, &mut candidates);
    }

    let mut to_read: Vec<(Candidate<'_>, Stat)> = Vec::new();
    let mut skipped = Vec::new();
    let mut problems = Vec::new();

    for cand in candidates {
        let Ok(meta) = fs::metadata(&cand.path) else {
            problems.push(Problem {
                path: cand.relative,
                reason: "cannot stat".to_owned(),
            });
            continue;
        };
        let stat = Stat {
            size: meta.len() as i64,
            mtime_ns: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i64)
                .unwrap_or_default(),
        };
        if !should_read(&cand.relative, stat) {
            skipped.push(cand.relative);
            continue;
        }
        to_read.push((cand, stat));
    }

    let (mut entries, read_problems) = decode_candidates_with_stat(&to_read);
    problems.extend(read_problems);
    entries.sort_by(|a, b| a.0.item.path.cmp(&b.0.item.path));
    skipped.sort();
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    Filtered {
        entries,
        skipped,
        problems,
    }
}

fn decode_candidates(candidates: &[Candidate<'_>]) -> (Vec<Entry>, Vec<Problem>) {
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    if candidates.len() < 32 || workers <= 1 {
        let mut entries = Vec::with_capacity(candidates.len());
        let mut problems = Vec::new();
        for cand in candidates {
            match decode_one(cand) {
                Ok(entry) => entries.push(entry),
                Err(problem) => problems.push(problem),
            }
        }
        return (entries, problems);
    }

    let chunk_size = candidates.len().div_ceil(workers);
    let mut entries = Vec::with_capacity(candidates.len());
    let mut problems = Vec::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = candidates
            .chunks(chunk_size)
            .map(|chunk| {
                s.spawn(move || {
                    let mut local_entries = Vec::with_capacity(chunk.len());
                    let mut local_problems = Vec::new();
                    for cand in chunk {
                        match decode_one(cand) {
                            Ok(entry) => local_entries.push(entry),
                            Err(problem) => local_problems.push(problem),
                        }
                    }
                    (local_entries, local_problems)
                })
            })
            .collect();
        for handle in handles {
            let (e, p) = handle.join().expect("scan worker panicked");
            entries.extend(e);
            problems.extend(p);
        }
    });
    (entries, problems)
}

fn decode_candidates_with_stat(
    candidates: &[(Candidate<'_>, Stat)],
) -> (Vec<(Entry, Stat)>, Vec<Problem>) {
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    if candidates.len() < 32 || workers <= 1 {
        let mut entries = Vec::with_capacity(candidates.len());
        let mut problems = Vec::new();
        for (cand, stat) in candidates {
            match decode_one(cand) {
                Ok(entry) => entries.push((entry, *stat)),
                Err(problem) => problems.push(problem),
            }
        }
        return (entries, problems);
    }

    let chunk_size = candidates.len().div_ceil(workers);
    let mut entries = Vec::with_capacity(candidates.len());
    let mut problems = Vec::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = candidates
            .chunks(chunk_size)
            .map(|chunk| {
                s.spawn(move || {
                    let mut local_entries = Vec::with_capacity(chunk.len());
                    let mut local_problems = Vec::new();
                    for (cand, stat) in chunk {
                        match decode_one(cand) {
                            Ok(entry) => local_entries.push((entry, *stat)),
                            Err(problem) => local_problems.push(problem),
                        }
                    }
                    (local_entries, local_problems)
                })
            })
            .collect();
        for handle in handles {
            let (e, p) = handle.join().expect("scan worker panicked");
            entries.extend(e);
            problems.extend(p);
        }
    });
    (entries, problems)
}

fn decode_one(cand: &Candidate<'_>) -> Result<Entry, Problem> {
    match fs::read(&cand.path) {
        Ok(data) => match item::decode(cand.kind, &cand.locator, &cand.relative, &data) {
            Ok(item) => Ok(Entry { item }),
            Err(reason) => Err(Problem {
                path: cand.relative.clone(),
                reason,
            }),
        },
        Err(err) => Err(Problem {
            path: cand.relative.clone(),
            reason: err.to_string(),
        }),
    }
}

fn collect_candidates<'a>(
    root: &Path,
    kind: &'a Kind,
    dir: &Path,
    in_bundle: bool,
    out: &mut Vec<Candidate<'a>>,
) {
    let dir_entries = sorted_entries(dir);
    let has_bundle_index = !in_bundle
        && dir_entries
            .iter()
            .any(|e| !e.is_dir && e.name == BUNDLE_INDEX);
    let bundled = in_bundle || has_bundle_index;

    for entry in dir_entries {
        let name = entry.name;
        let path = entry.path;
        if entry.is_dir {
            if name.starts_with('.') {
                continue;
            }
            collect_candidates(root, kind, &path, bundled, out);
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
        out.push(Candidate {
            kind,
            path,
            locator,
            relative,
        });
    }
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
