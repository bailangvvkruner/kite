//! Answers one question about a read model: which of the files it remembers does
//! it no longer describe?
//!
//! This is the half of reconcile that needs no parser and no config — it only
//! stats. It exists to be compared against what the Go side actually re-reads,
//! which is the only way to find out whether the two agree about the racy window
//! before either of them is allowed to write.

use std::fmt;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::{Index, Result};

/// Mirrors `racyWindow` in `internal/index/reconcile.go`.
///
/// A file whose timestamp is this close to the moment it was indexed cannot be
/// trusted to have held still: stat can report identical numbers for a file that
/// changed twice inside the same timestamp tick. Both sides must use the same
/// window, or they will disagree about which files were *already* current.
pub const RACY_WINDOW_NS: i64 = 1_000_000_000;

/// What the read model still knows about one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub path: String,
    pub size: i64,
    pub mtime_ns: i64,
    pub indexed_at_ns: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The row still describes the file.
    Current,
    /// The file's size changed, so its content must have.
    Size,
    /// The size is the same but the timestamp moved.
    Mtime,
    /// Nothing moved, but the timestamp is too close to the last index write to
    /// prove anything.
    Racy,
    /// There is no such file any more.
    Missing,
}

impl Verdict {
    /// The word the dump prints. Stable, because it is compared across
    /// implementations.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Size => "size",
            Self::Mtime => "mtime",
            Self::Racy => "racy",
            Self::Missing => "missing",
        }
    }

    /// Whether the row has to be re-read before it can be trusted.
    pub fn is_stale(self) -> bool {
        matches!(self, Self::Size | Self::Mtime | Self::Racy)
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.tag())
    }
}

/// Every file the read model remembers, in path order.
pub async fn known_files(index: &Index) -> Result<Vec<FileRow>> {
    let mut rows = index
        .connection()
        .query(
            "select path, size, mtime_ns, indexed_at_ns from files order by path",
            (),
        )
        .await?;

    let mut files = Vec::new();
    while let Some(row) = rows.next().await? {
        files.push(FileRow {
            path: row.get(0)?,
            size: row.get(1)?,
            mtime_ns: row.get(2)?,
            indexed_at_ns: row.get(3)?,
        });
    }
    Ok(files)
}

/// Classifies one row against the file on disk.
pub fn verdict(row: &FileRow, root: &Path) -> Verdict {
    let metadata = match fs::metadata(root.join(&row.path)) {
        Ok(metadata) => metadata,
        // A directory that cannot be read is indistinguishable here from a file
        // that is gone; both mean the row cannot be trusted, and the caller
        // treats "the file is not there" the same way reconcile does.
        Err(_) => return Verdict::Missing,
    };
    // A file that grew into a directory is not the file the row describes.
    if !metadata.is_file() {
        return Verdict::Missing;
    }

    let size = metadata.len() as i64;
    if size != row.size {
        return Verdict::Size;
    }

    let Some(mtime_ns) = mtime_ns(&metadata) else {
        return Verdict::Mtime;
    };
    if mtime_ns != row.mtime_ns {
        return Verdict::Mtime;
    }
    if mtime_ns >= row.indexed_at_ns - RACY_WINDOW_NS {
        return Verdict::Racy;
    }
    Verdict::Current
}

fn mtime_ns(metadata: &fs::Metadata) -> Option<i64> {
    let modified = metadata.modified().ok()?;
    let since_epoch = modified.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since_epoch.as_nanos()).ok()
}

/// Writes one line per remembered file, sorted by path.
pub async fn render(index: &Index, root: &Path, out: &mut impl fmt::Write) -> Result<()> {
    for row in known_files(index).await? {
        writeln!(out, "{} {}", verdict(&row, root), row.path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A throwaway site directory; `describe` reports the row the index would
    /// have written for a file it just read.
    struct Site {
        dir: PathBuf,
    }

    impl Site {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("kite-verify-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("content/posts/a")).unwrap();
            Self { dir }
        }

        fn write(&self, body: &str) -> FileRow {
            let path = "content/posts/a/index.md";
            fs::write(self.dir.join(path), body).unwrap();
            let metadata = fs::metadata(self.dir.join(path)).unwrap();
            FileRow {
                path: path.to_owned(),
                size: metadata.len() as i64,
                mtime_ns: mtime_ns(&metadata).unwrap(),
                // Indexed an hour later, which is well outside the racy window.
                indexed_at_ns: mtime_ns(&metadata).unwrap() + 3_600 * RACY_WINDOW_NS,
            }
        }
    }

    impl Drop for Site {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn an_untouched_file_is_current() {
        let site = Site::new("current");
        let row = site.write("body");
        assert_eq!(verdict(&row, &site.dir), Verdict::Current);
        assert!(!Verdict::Current.is_stale());
    }

    #[test]
    fn a_size_change_is_seen_before_the_timestamp_is_consulted() {
        let site = Site::new("size");
        let row = site.write("body");
        site.write("body, longer");
        assert_eq!(verdict(&row, &site.dir), Verdict::Size);
    }

    #[test]
    fn a_moved_timestamp_is_seen_even_at_the_same_size() {
        let site = Site::new("mtime");
        let mut row = site.write("body");
        row.mtime_ns -= RACY_WINDOW_NS * 60;
        assert_eq!(verdict(&row, &site.dir), Verdict::Mtime);
    }

    #[test]
    fn a_file_indexed_inside_the_racy_window_is_not_trusted() {
        let site = Site::new("racy");
        let mut row = site.write("body");
        // The boundary itself is racy: `mtime >= indexed_at - window`.
        row.indexed_at_ns = row.mtime_ns + RACY_WINDOW_NS;
        assert_eq!(verdict(&row, &site.dir), Verdict::Racy);

        row.indexed_at_ns += 1;
        assert_eq!(verdict(&row, &site.dir), Verdict::Current);
    }

    #[test]
    fn a_row_without_a_file_is_missing() {
        let site = Site::new("missing");
        let row = site.write("body");
        fs::remove_file(site.dir.join(&row.path)).unwrap();
        assert_eq!(verdict(&row, &site.dir), Verdict::Missing);
        // Missing is a deletion, not a re-read, so reconcile counts it the other way.
        assert!(!Verdict::Missing.is_stale());
    }

    #[test]
    fn tags_are_the_contract() {
        assert_eq!(Verdict::Current.tag(), "current");
        assert_eq!(Verdict::Size.tag(), "size");
        assert_eq!(Verdict::Mtime.tag(), "mtime");
        assert_eq!(Verdict::Racy.tag(), "racy");
        assert_eq!(Verdict::Missing.tag(), "missing");
    }
}
