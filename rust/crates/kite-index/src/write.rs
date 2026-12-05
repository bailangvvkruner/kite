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
//! Each pass runs inside one `BEGIN IMMEDIATE` transaction with a savepoint per
//! file, mirroring `internal/index/reconcile.go`: readers never see a deleted
//! row between `delete` and `insert`, and a single broken item rolls back only
//! itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kite_site::types::Kind;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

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
        index.apply_schema()?;

        let recorded = index.meta(META_SCHEMA_VERSION)?;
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
            index.apply_schema()?;
        }
        index.set_meta(META_SCHEMA_VERSION, &SCHEMA_VERSION.to_string())?;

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
        let mut conn = self.index.lock();
        let mut tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = self.reconcile_in(&mut tx, kinds)?;
        tx.commit()?;
        Ok(result)
    }

    /// Discards every row and indexes from scratch.
    ///
    /// The result must be identical to an incremental reconcile; the Go side's
    /// `kite index --verify` relies on that.
    pub async fn rebuild(&self, kinds: &[Kind]) -> Result<(Stats, Vec<Problem>), Error> {
        let mut conn = self.index.lock();
        let mut tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for statement in [
            "delete from terms",
            "delete from contents",
            "delete from files",
        ] {
            tx.execute(statement, [])?;
        }
        // The commit the old index last saw describes rows that no longer
        // exist, so it goes before the pass reads it: a rebuild re-reads every
        // file anyway, and a stale head left beside a full re-read would force
        // the same diff again on the next incremental pass.
        crate::set_meta_on(&tx, META_GIT_HEAD, "")?;
        let result = self.reconcile_in(&mut tx, kinds)?;
        tx.commit()?;
        Ok(result)
    }

    fn reconcile_in(
        &self,
        tx: &mut Transaction<'_>,
        kinds: &[Kind],
    ) -> Result<(Stats, Vec<Problem>), Error> {
        let mut stats = Stats::default();
        let mut problems = Vec::new();

        let known = known_files_on(tx)?;
        let forced = self.forced_by_git_on(tx)?;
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
            if let Some(holder) = self.id_taken_on(tx, &item.id, &item.path)? {
                problems.push(Problem {
                    path: item.path.clone(),
                    reason: kite_site::claim::duplicate(&holder),
                });
                continue;
            }
            let sp = tx.savepoint()?;
            match upsert_on(&sp, item, size, mtime_ns, now) {
                Ok(()) => {
                    sp.commit()?;
                    stats.indexed += 1;
                }
                Err(refused) => {
                    drop(sp);
                    problems.push(Problem {
                        path: item.path.clone(),
                        reason: refused,
                    });
                }
            }
        }

        for path in known.keys() {
            if seen.contains(path) {
                continue;
            }
            crate::delete_by_path_on(tx, path)?;
            stats.removed += 1;
        }

        stats.problems = problems.len();
        self.record_git_head_on(tx)?;
        Ok((stats, problems))
    }

    /// The content paths git says a checkout moved since the index last ran.
    ///
    /// An empty set means git had nothing extra to force, which is the
    /// ordinary case: the tree is not a repository, or it is on the commit the
    /// index already saw, or the diff could not be read. Each of those is safe,
    /// because the stat walk is still authoritative.
    fn forced_by_git_on(&self, conn: &Connection) -> Result<BTreeSet<String>, Error> {
        let previous = crate::meta_on(conn, META_GIT_HEAD)?.unwrap_or_default();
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
    fn record_git_head_on(&self, conn: &Connection) -> Result<(), Error> {
        let Some(head) = crate::git::head(&self.root) else {
            return Ok(());
        };
        crate::set_meta_on(conn, META_GIT_HEAD, &head)
    }

    /// The path of a file that still holds this entry's id.
    ///
    /// An id already sitting at another path means one of two things, and they
    /// must not be confused: the file was renamed, in which case the old path is
    /// gone and its row should go with it, or a second file now claims an id
    /// that is taken, in which case indexing it would make the first one
    /// disappear. Copying a bundle directory is an ordinary thing for an author
    /// to do, and it duplicates the id in the copy.
    fn id_taken_on(
        &self,
        conn: &Connection,
        id: &str,
        path: &str,
    ) -> Result<Option<String>, Error> {
        let holder: Option<String> = conn
            .query_row(
                "select path from contents where id = ?1 and path <> ?2",
                params![id, path],
                |row| row.get(0),
            )
            .optional()?;
        let Some(holder) = holder else {
            return Ok(None);
        };
        // The incumbent is stat'd rather than assumed gone: that stat is the
        // only thing that tells a rename from a copy.
        if self.root.join(&holder).exists() {
            return Ok(Some(holder));
        }
        Ok(None)
    }
}

fn known_files_on(conn: &Connection) -> Result<BTreeMap<String, FileRow>, Error> {
    let mut stmt =
        conn.prepare("select path, size, mtime_ns, content_sha256, indexed_at_ns from files")?;
    let mut rows = stmt.query([])?;
    let mut out = BTreeMap::new();
    while let Some(row) = rows.next()? {
        out.insert(
            row.get::<_, String>(0)?,
            FileRow {
                size: row.get(1)?,
                mtime_ns: row.get(2)?,
                indexed_at_ns: row.get(4)?,
            },
        );
    }
    Ok(out)
}

fn upsert_on(
    conn: &Connection,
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
    conn.execute(
        "delete from contents where path = ?1 or id = ?2",
        params![item.path.as_str(), item.id.as_str()],
    )
    .map_err(|err| err.to_string())?;
    // And its terms go with it, in case foreign keys are off on an older handle.
    conn.execute(
        "delete from terms where content_id = ?1",
        params![item.id.as_str()],
    )
    .map_err(|err| err.to_string())?;

    conn.execute(
        "insert into contents (
            id, kind, slug, title, status, locale, locator, path, revision,
            body, body_format, excerpt, word_count, cjk_count, images_json,
            meta_json, aliases_json, created_at, updated_at, published_at,
            deleted_at
        ) values (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
        params![
            item.id.as_str(),
            item.kind.as_str(),
            item.slug.as_str(),
            item.title.as_str(),
            item.status.as_str(),
            item.locale.as_str(),
            item.locator.as_str(),
            item.path.as_str(),
            item.revision.as_str(),
            item.body.as_str(),
            "markdown",
            written.as_str(),
            skim.words,
            skim.cjk,
            images.as_str(),
            meta.as_str(),
            aliases.as_str(),
            item.created_at,
            item.updated_at,
            item.published_at,
            item.deleted_at,
        ],
    )
    .map_err(|err| err.to_string())?;

    for (taxonomy, terms) in &item.taxonomies {
        for (position, term) in terms.iter().enumerate() {
            conn.execute(
                "insert or replace into terms
                    (content_id, taxonomy, term, slug, position)
                    values (?1,?2,?3,?4,?5)",
                params![
                    item.id.as_str(),
                    taxonomy.as_str(),
                    term.as_str(),
                    kite_site::term::slug(term),
                    position as i64,
                ],
            )
            .map_err(|err| err.to_string())?;
        }
    }

    conn.execute(
        "insert into files (path, size, mtime_ns, content_sha256, indexed_at_ns)
         values (?1,?2,?3,?4,?5)
         on conflict (path) do update set
            size = excluded.size, mtime_ns = excluded.mtime_ns,
            content_sha256 = excluded.content_sha256,
            indexed_at_ns = excluded.indexed_at_ns",
        params![
            item.path.as_str(),
            size,
            mtime_ns,
            item.revision.as_str(),
            now_ns,
        ],
    )
    .map_err(|err| err.to_string())?;
    // The other half of the same sentence `contents::get` prints. A row the
    // reader found stale is either a row this never wrote, or a row it wrote
    // with bytes that were already old when it read them. The tail names
    // which version this pass put in, so the two lines can be laid side by
    // side rather than argued about.
    if std::env::var_os("KITE_WATCH_LOG").is_some() {
        eprintln!(
            "  upsert {}: revision {}, body {} bytes ending {:?} (size {}, mtime {})",
            item.path,
            item.revision,
            item.body.len(),
            tail_of(&item.body, 60),
            size,
            mtime_ns
        );
    }
    Ok(())
}

/// The last `count` characters of `text`, on a character boundary, for a log
/// line that has to name which version of a body it wrote without printing a
/// whole post into a build log.
///
/// A tail rather than a head because the two versions a watcher races against
/// usually share the beginning: a test that appends a sentence to a paragraph
/// leaves the first words identical, and a log that printed them would name
/// both versions the same.
///
/// Public because the other half of that sentence is printed by the server
/// when it hands the row back, and two copies of a trim would drift into two
/// different answers to the same question.
pub fn tail_of(text: &str, count: usize) -> &str {
    let cut = text
        .char_indices()
        .rev()
        .take(count)
        .last()
        .map(|(at, _)| at)
        .unwrap_or(0);
    &text[cut..]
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

    use super::tail_of;

    #[test]
    fn a_tail_is_the_last_characters_and_never_too_many() {
        assert_eq!(tail_of("A day by the sea.", 60), "A day by the sea.");
        assert_eq!(tail_of("A day by the sea.", 5), " sea.");
        assert_eq!(tail_of("", 5), "");
    }

    // A tail cut through a multi-byte character would panic on slicing rather
    // than print half of one, and the log line it lives in is written exactly
    // when something else is already going wrong.
    #[test]
    fn a_tail_starts_on_a_character_boundary() {
        assert_eq!(tail_of("带了外套。", 3), "外套。");
        assert_eq!(tail_of("带了外套。", 4), "了外套。");
        assert_eq!(tail_of("带了外套。", 1), "。");
    }

    // A savepoint per file means a failing insert (such as a unique slug
    // collision) rolls back only itself and never leaves the old row deleted.
    #[tokio::test]
    async fn a_failed_upsert_rolls_back_its_savepoint() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content/posts/a")).unwrap();
        std::fs::create_dir_all(dir.path().join("content/posts/b")).unwrap();
        std::fs::write(
            dir.path().join("content/posts/a/index.md"),
            "---\nid: 01K2AAAAAAAAAAAAAAAAAAAAAA01\ntitle: A\nslug: shared\nstatus: published\n---\n\nFirst body.\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("content/posts/b/index.md"),
            "---\nid: 01K2AAAAAAAAAAAAAAAAAAAAAA02\ntitle: B\nslug: second\nstatus: published\n---\n\nSecond body.\n",
        )
        .unwrap();

        let kinds = kite_site::types::kinds(&kite_site::config::Config::default()).unwrap();
        let writer = super::Writer::open(dir.path()).await.unwrap();
        let (stats, problems) = writer.reconcile(&kinds).await.unwrap();
        assert_eq!(stats.indexed, 2, "problems: {problems:?}");
        assert!(problems.is_empty());

        // Now give B the same slug as A: its insert violates contents_kind_slug,
        // so the savepoint must roll back and leave B's previous row intact.
        std::fs::write(
            dir.path().join("content/posts/b/index.md"),
            "---\nid: 01K2AAAAAAAAAAAAAAAAAAAAAA02\ntitle: B\nslug: shared\nstatus: published\n---\n\nSecond body updated.\n",
        )
        .unwrap();
        let (stats, problems) = writer.reconcile(&kinds).await.unwrap();
        assert_eq!(stats.problems, 1, "stats: {stats:?}");
        assert_eq!(problems.len(), 1);
        assert_eq!(writer.index().count("contents").await.unwrap(), 2);
    }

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
