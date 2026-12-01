//! Writing the read model, the way the indexer writes it.
//!
//! In file mode the markdown files are the source of truth and this database is
//! a cache: deleting it and reindexing must reproduce it exactly. Data flows one
//! way only, from files into the index, never back.
//!
//! The rules this implements are the Go side's `internal/index/reconcile.go`,
//! because the file is the same file: a Rust-written index is read by the Go
//! side's server and vice versa, and `kite index --verify` holds both to the
//! same bytes.
//!
//! What is *not* copied is the shape. The Go side walks with a prepared
//! statement set inside one transaction and a savepoint per file; here the pass
//! collects what changed and then says it in one place, because a `turso`
//! connection is the only writer and a savepoint it cannot roll back into is a
//! complication with no failure to show for it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kite_site::types::Kind;

use crate::Error;
use crate::metajson;

/// Where the derived index lives, relative to the project root.
pub const PATH: &str = ".kite/cache/index.db";

/// Bumped whenever the shape of the read model changes, or what it reads from a
/// body does. A mismatch discards the database rather than migrating it, which
/// is safe precisely because nothing here is a source of truth.
pub const SCHEMA_VERSION: i64 = 6;

const META_SCHEMA_VERSION: &str = "schema_version";
const META_GIT_HEAD: &str = "git_head";

/// Mirrors git's "racy timestamp" rule.
///
/// A filesystem whose timestamps have coarse granularity allows a file to be
/// modified, indexed and modified again inside a single tick, leaving stat data
/// that matches while the contents differ. Any file whose mtime falls inside
/// this window of the last index write is therefore rehashed regardless of what
/// stat says.
const RACY_WINDOW_NS: i64 = 1_000_000_000;

/// What a reconcile did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub scanned: usize,
    pub indexed: usize,
    pub skipped: usize,
    pub removed: usize,
    pub problems: usize,
}

/// One file the pass refused, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub reason: String,
}

/// An open read model that can be written.
pub struct Writer {
    index: crate::Index,
    root: std::path::PathBuf,
}

impl Writer {
    /// Opens or creates the index for a project.
    ///
    /// A database written by an older build is discarded rather than migrated:
    /// the version is read before it is written, or a database left by an older
    /// build would be stamped as current and silently kept.
    pub async fn open(root: &Path) -> Result<Self, Error> {
        let path = root.join(PATH);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| Error::Io(parent.to_path_buf(), err))?;
        }
        let mut index = crate::Index::open(&path).await?;
        index.apply_schema().await?;

        let recorded = index.meta(META_SCHEMA_VERSION).await?;
        if let Some(version) = recorded
            && version != SCHEMA_VERSION.to_string()
        {
            drop(index);
            for suffix in ["", "-wal", "-shm"] {
                let stale = std::path::PathBuf::from(format!("{}{suffix}", path.display()));
                match std::fs::remove_file(&stale) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => return Err(Error::Io(stale, err)),
                }
            }
            index = crate::Index::open(&path).await?;
            index.apply_schema().await?;
        }
        index
            .set_meta(META_SCHEMA_VERSION, &SCHEMA_VERSION.to_string())
            .await?;

        Ok(Self {
            index,
            root: root.to_owned(),
        })
    }

    /// The index underneath, for a reader that wants to query it.
    pub fn index(&self) -> &crate::Index {
        &self.index
    }

    /// Brings the index into agreement with the files on disk.
    ///
    /// The walk is stat only; a file is re-read just when its size or mtime
    /// differs from the recorded values, or when the racy timestamp rule
    /// applies, or when git reports that the checkout moved it. An item that
    /// will not parse becomes a problem and not a stop: one broken post should
    /// print a line, not hide the rest of the site.
    pub async fn reconcile(&self, kinds: &[Kind]) -> Result<(Stats, Vec<Problem>), Error> {
        let mut stats = Stats::default();
        let mut problems = Vec::new();

        let known = self.known_files().await?;
        let forced = self.forced_by_git().await?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or_default();

        let (entries, unreadable) = kite_site::scan::scan(&self.root, kinds);
        problems.extend(unreadable.into_iter().map(|p| Problem {
            path: p.path,
            reason: p.reason,
        }));

        // Every path the walk saw, so that a file the index knows and the tree
        // no longer has is a deletion.
        let mut seen: BTreeSet<String> = BTreeSet::new();

        for entry in entries {
            let item = &entry.item;
            stats.scanned += 1;
            seen.insert(item.path.clone());

            // The stat a skip is decided from, which the scanner has already
            // paid for.
            let Ok(stat) = std::fs::metadata(self.root.join(&item.path)) else {
                problems.push(Problem {
                    path: item.path.clone(),
                    reason: "cannot stat".to_owned(),
                });
                continue;
            };
            let size = stat.len() as i64;
            let mtime_ns = stat
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i64)
                .unwrap_or_default();

            if !forced.contains(&item.path)
                && let Some(prev) = known.get(&item.path)
                && !needs_reread(prev, size, mtime_ns)
            {
                stats.skipped += 1;
                continue;
            }

            if item.id.is_empty() {
                problems.push(Problem {
                    path: item.path.clone(),
                    reason: kite_site::claim::NO_ID.to_owned(),
                });
                continue;
            }
            if let Some(holder) = self.id_taken(&item.id, &item.path).await? {
                problems.push(Problem {
                    path: item.path.clone(),
                    reason: kite_site::claim::duplicate(&holder),
                });
                continue;
            }
            match self.upsert(item, size, mtime_ns, now).await {
                Ok(()) => stats.indexed += 1,
                Err(refused) => problems.push(Problem {
                    path: item.path.clone(),
                    reason: refused,
                }),
            }
        }

        for path in known.keys() {
            if seen.contains(path) {
                continue;
            }
            self.index.delete_by_path(path).await?;
            stats.removed += 1;
        }

        stats.problems = problems.len();
        self.record_git_head().await?;
        Ok((stats, problems))
    }

    /// Discards every row and indexes from scratch.
    ///
    /// The result must be identical to an incremental reconcile; the Go side's
    /// `kite index --verify` relies on that.
    pub async fn rebuild(&self, kinds: &[Kind]) -> Result<(Stats, Vec<Problem>), Error> {
        for statement in [
            "delete from terms",
            "delete from contents",
            "delete from files",
        ] {
            self.index.execute(statement).await?;
        }
        // The commit the old index last saw describes rows that no longer
        // exist, so it goes before the pass reads it: a rebuild re-reads every
        // file anyway, and a stale head left beside a full re-read would force
        // the same diff again on the next incremental pass.
        self.index.set_meta(META_GIT_HEAD, "").await?;
        self.reconcile(kinds).await
    }

    /// The content paths git says a checkout moved since the index last ran.
    ///
    /// An empty set means git had nothing extra to force, which is the
    /// ordinary case: the tree is not a repository, or it is on the commit the
    /// index already saw, or the diff could not be read. Each of those is safe,
    /// because the stat walk is still authoritative.
    async fn forced_by_git(&self) -> Result<BTreeSet<String>, Error> {
        let previous = self.index.meta(META_GIT_HEAD).await?.unwrap_or_default();
        let Some(current) = crate::git::head(&self.root) else {
            return Ok(BTreeSet::new());
        };
        if previous.is_empty() || previous == current {
            return Ok(BTreeSet::new());
        }
        Ok(crate::git::changed(&self.root, &previous, &current).unwrap_or_default())
    }

    /// Remembers the commit the rows just written were read from.
    ///
    /// Recording it only after the pass is what makes a pass that ran on a
    /// checkout it could not diff re-read those files next time, rather than
    /// storing a head whose rows were never written.
    async fn record_git_head(&self) -> Result<(), Error> {
        let Some(head) = crate::git::head(&self.root) else {
            return Ok(());
        };
        self.index.set_meta(META_GIT_HEAD, &head).await
    }

    async fn known_files(&self) -> Result<BTreeMap<String, FileRow>, Error> {
        let mut rows = self
            .index
            .query("select path, size, mtime_ns, content_sha256, indexed_at_ns from files")
            .await?;
        let mut out = BTreeMap::new();
        while let Some(row) = rows.next().await? {
            out.insert(
                row.get::<String>(0)?,
                FileRow {
                    size: row.get(1)?,
                    mtime_ns: row.get(2)?,
                    indexed_at_ns: row.get(4)?,
                },
            );
        }
        Ok(out)
    }

    /// The path of a file that still holds this entry's id.
    ///
    /// An id already sitting at another path means one of two things, and they
    /// must not be confused: the file was renamed, in which case the old path is
    /// gone and its row should go with it, or a second file now claims an id
    /// that is taken, in which case indexing it would make the first one
    /// disappear. Copying a bundle directory is an ordinary thing for an author
    /// to do, and it duplicates the id in the copy.
    async fn id_taken(&self, id: &str, path: &str) -> Result<Option<String>, Error> {
        let mut rows = self
            .index
            .query_params(
                "select path from contents where id = ? and path <> ?",
                vec![id.into(), path.into()],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        let holder: String = row.get(0)?;
        // The incumbent is stat'd rather than assumed gone: that stat is the
        // only thing that tells a rename from a copy.
        if self.root.join(&holder).exists() {
            return Ok(Some(holder));
        }
        Ok(None)
    }

    async fn upsert(
        &self,
        item: &kite_site::item::Item,
        size: i64,
        mtime_ns: i64,
        now_ns: i64,
    ) -> Result<(), String> {
        let meta = metajson::write(&item.meta).map_err(|err| err.to_string())?;
        let aliases = json_list(&item.aliases)?;

        // The summary is read from the description if there is one, which is
        // what the Go side's `summarize` does: an author-written description
        // always wins, because it was written to be read on its own. The word
        // counts stay the body's either way -- they count what the article is,
        // not what its summary says.
        let written = excerpt_of(item);
        let skim = kite_site::skim::skim(&item.body);
        let images = json_list(&skim.images)?;

        // A row for the same path or the same id goes first: a rename leaves an
        // id that is now at a different path.
        self.index
            .execute_params(
                "delete from contents where path = ? or id = ?",
                vec![item.path.as_str().into(), item.id.as_str().into()],
            )
            .await
            .map_err(|err| err.to_string())?;
        // And its terms go with it, because the terms table has no cascade a
        // SQLite delete would honour across a driver boundary.
        self.index
            .execute_params(
                "delete from terms where content_id = ?",
                vec![item.id.as_str().into()],
            )
            .await
            .map_err(|err| err.to_string())?;

        self.index
            .execute_params(
                "insert into contents (
                    id, kind, slug, title, status, locale, locator, path, revision,
                    body, body_format, excerpt, word_count, cjk_count, images_json,
                    meta_json, aliases_json, created_at, updated_at, published_at,
                    deleted_at
                ) values (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                vec![
                    item.id.as_str().into(),
                    item.kind.as_str().into(),
                    item.slug.as_str().into(),
                    item.title.as_str().into(),
                    item.status.as_str().into(),
                    item.locale.as_str().into(),
                    item.locator.as_str().into(),
                    item.path.as_str().into(),
                    item.revision.as_str().into(),
                    item.body.as_str().into(),
                    "markdown".into(),
                    written.as_str().into(),
                    skim.words.into(),
                    skim.cjk.into(),
                    images.as_str().into(),
                    meta.as_str().into(),
                    aliases.as_str().into(),
                    item.created_at.into(),
                    item.updated_at.into(),
                    item.published_at.into(),
                    item.deleted_at.into(),
                ],
            )
            .await
            .map_err(|err| err.to_string())?;

        for (taxonomy, terms) in &item.taxonomies {
            for (position, term) in terms.iter().enumerate() {
                self.index
                    .execute_params(
                        "insert or replace into terms
                            (content_id, taxonomy, term, slug, position)
                            values (?,?,?,?,?)",
                        vec![
                            item.id.as_str().into(),
                            taxonomy.as_str().into(),
                            term.as_str().into(),
                            kite_site::term::slug(term).into(),
                            (position as i64).into(),
                        ],
                    )
                    .await
                    .map_err(|err| err.to_string())?;
            }
        }

        self.index
            .execute_params(
                "insert into files (path, size, mtime_ns, content_sha256, indexed_at_ns)
                 values (?,?,?,?,?)
                 on conflict (path) do update set
                    size = excluded.size, mtime_ns = excluded.mtime_ns,
                    content_sha256 = excluded.content_sha256,
                    indexed_at_ns = excluded.indexed_at_ns",
                vec![
                    item.path.as_str().into(),
                    size.into(),
                    mtime_ns.into(),
                    item.revision.as_str().into(),
                    now_ns.into(),
                ],
            )
            .await
            .map_err(|err| err.to_string())?;
        Ok(())
    }
}

/// The excerpt a listing shows of an item: the description when its author
/// wrote one, and the opening of the body when they did not.
///
/// It is one function rather than two lines in `upsert`, because the API also
/// answers with an excerpt -- a term's page lists the items carrying it, and
/// the summary it draws for each one is the row the indexer would have written.
/// A server that answers from the files it has just changed, before the index
/// has been reconciled, has to compute the same string the index will hold a
/// moment later, so the rule has to live in one place.
pub fn excerpt_of(item: &kite_site::item::Item) -> String {
    let description = item
        .meta
        .iter()
        .find(|(key, _)| key == "description")
        .and_then(|(_, value)| value.as_str())
        .unwrap_or_default();
    let excerpt = kite_site::skim::excerpt(description);
    match excerpt.is_empty() {
        // The skim of the body is what is left when nothing describes it.
        true => kite_site::skim::skim(&item.body).excerpt,
        false => excerpt,
    }
}

/// What the `files` table remembers about one source file.
struct FileRow {
    size: i64,
    mtime_ns: i64,
    indexed_at_ns: i64,
}

fn needs_reread(prev: &FileRow, size: i64, mtime_ns: i64) -> bool {
    if prev.size != size || prev.mtime_ns != mtime_ns {
        return true;
    }
    // Racy timestamp: the file was touched close enough to the last index write
    // that identical stat data proves nothing.
    mtime_ns >= prev.indexed_at_ns - RACY_WINDOW_NS
}

fn json_list(items: &[String]) -> Result<String, String> {
    serde_json::to_string(items).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    // The rule itself lives in `kite_site::term`, which is where every other
    // reader of it looks; these say that the column this writer fills is the
    // one that rule produces, because the same slug decides a page's address.
    use kite_site::term::slug;

    // A term keeps the characters a title would drop. `slugify` would answer
    // `c` for `C++`, filing it under the same slug as `C`.
    #[test]
    fn a_term_slug_keeps_what_a_path_would_drop() {
        assert_eq!(slug("C++"), "c++");
        assert_eq!(slug(".NET"), ".net");
        assert_eq!(slug("C#"), "c#");
        assert_eq!(slug("node.js"), "node.js");
    }

    #[test]
    fn spaces_and_slashes_become_dashes() {
        assert_eq!(slug("Machine Learning"), "machine-learning");
        assert_eq!(slug("a/b"), "a-b");
        assert_eq!(slug("a  b"), "a-b");
        assert_eq!(slug("a/b c"), "a-b-c");
        // And a dash at either end is not part of the slug.
        assert_eq!(slug(" a "), "a");
        assert_eq!(slug("//a//"), "a");
    }

    #[test]
    fn a_term_of_nothing_has_no_slug() {
        assert_eq!(slug(""), "");
        assert_eq!(slug("   "), "");
        assert_eq!(slug("///"), "");
    }

    // Case folds both ways, so that `Go` and `go` cannot be filed apart. Only
    // ASCII folds: `ÉTÉ` keeps its accents, as the column the Go side writes
    // does, which the Go parity test in internal/index compares row by row.
    #[test]
    fn case_folds() {
        assert_eq!(slug("Go"), "go");
        assert_eq!(slug("GO"), "go");
        assert_eq!(slug("\u{00C9}T\u{00C9}"), "\u{00C9}t\u{00C9}");
    }
}
