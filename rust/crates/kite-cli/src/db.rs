//! Reading the content index.
//!
//! The index is a SQLite file the Go indexer writes, so this is a reader of
//! someone else's schema: the columns below are the ones `internal/reader`
//! selects, in the same order, because a row that means one thing to the writer
//! and another to the reader is how a studio shows a title where a slug goes.
//!
//! Two habits come from the fact that another program owns the file:
//!
//! * The file is opened on first use, not at startup. A project that has never
//!   been indexed is not an error -- the first save creates the file, and a
//!   server that cached "there is no index" would go on answering "no such
//!   item" for the rest of its life.
//! * Nothing is kept between reads. A kept handle does not notice another
//!   process's writes -- the indexer runs beside this server, not inside it --
//!   and a *writable* kept handle stops those writes from landing at all.
//!   SQLite keeps its unflushed rows in the write-ahead log beside the
//!   database, and a writer needs the shared-memory file beside that log to
//!   itself for a moment. A reader holding either one is a writer that gets
//!   `SQLITE_BUSY` -- or, on Windows, `permission denied` before it starts.
//!   So every read opens the index, answers, and drops the handle; the open
//!   costs a `stat` and a header read, which is nothing next to the query, and
//!   the indexer is never made to wait for a reader that has already gone.
//! * Read-only exactly when another process writes. Turso keeps one `Database`
//!   per file per process and hands it to whoever opens the file next, whatever
//!   flags they asked for. A read-only handle therefore does not just read: it
//!   leaves behind an object that the next writable open in this process is
//!   given instead of the writable one it asked for, and the answer to that
//!   open is `database is readonly`. Since the writer and the reader are the
//!   same process whenever this server keeps the index (see
//!   `Serve::owns_the_index`), the reader opens it writable too, and the one
//!   database is shared rather than fought over. When the Go server is the
//!   indexer, this process never opens a writer and read-only is what keeps the
//!   reader from even being able to.

use std::collections::BTreeMap;
use std::path::PathBuf;

use turso::{Builder, Connection, Database, Value};

use crate::query::{Cursor, Page, Query, SortKey};

/// The columns an item is read from. Spelled out rather than `SELECT *` so that
/// a schema that grows a column cannot silently shift what is read into what.
const COLUMNS: &str = "id, kind, slug, title, status, locale, locator, path, revision, \
     body, body_format, excerpt, meta_json, aliases_json, \
     created_at, updated_at, published_at, deleted_at";

/// The columns a listing reads. Shorter than [`COLUMNS`] because a listing
/// sends less: no body, no metadata, no file path. The last one is the source
/// file's modification time, which a list shows for an item that records no
/// date of its own.
const LIST_COLUMNS: &str = "id, kind, slug, title, status, locale, locator, revision, \
     excerpt, meta_json, created_at, updated_at, published_at, \
     COALESCE((SELECT mtime_ns FROM files WHERE files.path = contents.path), 0)";

/// One row of the index, as stored.
#[derive(Debug, Default)]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub slug: String,
    pub title: String,
    pub status: String,
    pub locale: String,
    pub locator: String,
    pub path: String,
    pub revision: String,
    pub body: String,
    pub body_format: String,
    pub excerpt: String,
    pub meta_json: String,
    pub aliases_json: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub published_at: Option<i64>,
    pub deleted_at: Option<i64>,
    /// When the source file changed, in nanoseconds. Zero for a single item,
    /// whose query does not ask for it.
    pub modified_ns: i64,
}

/// One term of a taxonomy, as a term list draws it.
///
/// A term is named by the way most items write it, and the other ways are its
/// variants: `Go` and `go` are one term with two spellings, and a page that
/// listed them as two would be two halves of one page.
#[derive(Debug)]
pub struct Term {
    pub term: String,
    pub count: i64,
    pub variants: Vec<String>,
}

/// The read model, as long as there is one.
pub struct ReadModel {
    path: PathBuf,
    /// Whether this process is also the one that writes the file.
    ///
    /// It decides the flags every read is opened with, and it has to: the
    /// writer is not only another library here, it is the same process, and
    /// Turso's one-database-per-file registry turns the wrong flags into a
    /// writer that cannot open its own index (see the module's second habit).
    writes: bool,
}

/// An open index, alive for one query.
///
/// The database is held rather than just the connection because dropping the
/// connection is not enough: Turso keeps one database object per file per
/// process, so a handle that outlives its answer keeps the file mapped and the
/// writer waiting. Dropping this drops both.
pub struct Reader {
    _db: Database,
    conn: Connection,
}

impl ReadModel {
    /// The read model of a project, told whether this process also writes it.
    pub fn new(path: PathBuf, writes: bool) -> Self {
        Self { path, writes }
    }

    /// A connection for the length of one read.
    ///
    /// Opened, used and dropped inside the call that needed it, rather than
    /// kept across requests. A handle -- read-only or not -- still maps the
    /// shared-memory file beside the write-ahead log, and holding that mapping
    /// while another process writes costs it a `SQLITE_BUSY` it cannot retry
    /// out of: reconcile runs once per watcher settle, and a settle that loses
    /// its write is a save that never reaches the list. Opening a local
    /// database is a `stat` and a header read, which is the cheap half next to
    /// the query this is about to run -- so the handle is dropped with the
    /// answer, and the writer is never made to wait for a reader that has
    /// already gone.
    async fn reader(&self) -> anyhow::Result<Option<Reader>> {
        // Absent until the first index is written, and a project without one
        // answers "nothing" rather than opening a database that is not there:
        // a writable open would create one, and an index that this process
        // invented is one the real indexer will disagree with.
        if !self.path.is_file() {
            return Ok(None);
        }
        let path = self
            .path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("index path is not utf-8: {}", self.path.display()))?;
        // Read only when the writer is another process, and read-write when it
        // is this one: the registry above hands the object to whichever open
        // comes next, so a read-only handle left alive by this server makes its
        // own writer's open come back "database is readonly".
        let db = Builder::new_local(path)
            .read_only(!self.writes)
            .build()
            .await
            .map_err(|err| anyhow::anyhow!("open {}: {err}", self.path.display()))?;
        let conn = db
            .connect()
            .map_err(|err| anyhow::anyhow!("connect {}: {err}", self.path.display()))?;
        Ok(Some(Reader { _db: db, conn }))
    }

    /// One item, or nothing when no such id is indexed.
    pub async fn get(&self, id: &str) -> anyhow::Result<Option<Row>> {
        let Some(reader) = self.reader().await? else {
            return Ok(None);
        };
        let sql = format!("SELECT {COLUMNS} FROM contents WHERE id = ?1");
        let mut rows = reader
            .conn
            .query(sql, (id,))
            .await
            .map_err(|err| anyhow::anyhow!("read {id}: {err}"))?;
        let Some(row) = rows.next().await.map_err(db_error)? else {
            return Ok(None);
        };

        let mut item = Row::default();
        for (at, column) in [
            ("id", 0),
            ("kind", 1),
            ("slug", 2),
            ("title", 3),
            ("status", 4),
            ("locale", 5),
            ("locator", 6),
            ("path", 7),
            ("revision", 8),
            ("body", 9),
            ("body_format", 10),
            ("excerpt", 11),
            ("meta_json", 12),
            ("aliases_json", 13),
        ] {
            let value = row.get_value(column).map_err(db_error)?;
            let text = text(value).map_err(|err| anyhow::anyhow!("{column} of {id}: {err}"))?;
            match at {
                "id" => item.id = text,
                "kind" => item.kind = text,
                "slug" => item.slug = text,
                "title" => item.title = text,
                "status" => item.status = text,
                "locale" => item.locale = text,
                "locator" => item.locator = text,
                "path" => item.path = text,
                "revision" => item.revision = text,
                "body" => item.body = text,
                "body_format" => item.body_format = text,
                "excerpt" => item.excerpt = text,
                "meta_json" => item.meta_json = text,
                "aliases_json" => item.aliases_json = text,
                _ => unreachable!("every column above is handled"),
            }
        }
        item.created_at = integer(row.get_value(14).map_err(db_error)?)?;
        item.updated_at = integer(row.get_value(15).map_err(db_error)?)?;
        item.published_at = optional_integer(row.get_value(16).map_err(db_error)?)?;
        item.deleted_at = optional_integer(row.get_value(17).map_err(db_error)?)?;
        Ok(Some(item))
    }

    /// The taxonomies one item is filed under, each term list in file order.
    pub async fn terms(&self, id: &str) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
        let mut all = self.terms_for(&[id.to_owned()]).await?;
        Ok(all.remove(id).unwrap_or_default())
    }

    /// The taxonomies of every listed item, one query for the whole page.
    ///
    /// A page is the one place where asking per item would be a round trip per
    /// row, and the join is the same query either way.
    pub async fn terms_for(
        &self,
        ids: &[String],
    ) -> anyhow::Result<BTreeMap<String, BTreeMap<String, Vec<String>>>> {
        let mut out: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
        if ids.is_empty() {
            return Ok(out);
        }
        let Some(reader) = self.reader().await? else {
            return Ok(out);
        };
        let args = ids
            .iter()
            .map(|id| Value::Text(id.clone()))
            .collect::<Vec<_>>();
        let sql = format!(
            "SELECT content_id, taxonomy, term FROM terms WHERE content_id IN ({}) \
             ORDER BY content_id, taxonomy, position",
            placeholders(ids.len())
        );
        let mut rows = reader
            .conn
            .query(sql, args)
            .await
            .map_err(|err| anyhow::anyhow!("read terms: {err}"))?;
        while let Some(row) = rows.next().await.map_err(db_error)? {
            let id = text(row.get_value(0).map_err(db_error)?)?;
            let taxonomy = text(row.get_value(1).map_err(db_error)?)?;
            let term = text(row.get_value(2).map_err(db_error)?)?;
            out.entry(id)
                .or_default()
                .entry(taxonomy)
                .or_default()
                .push(term);
        }
        Ok(out)
    }

    /// One page of a listing: the rows, their taxonomies, and the cursor that
    /// continues the ordering.
    pub async fn list(&self, query: &Query) -> anyhow::Result<Page> {
        let Some(reader) = self.reader().await? else {
            return Ok(Page {
                rows: Vec::new(),
                terms: BTreeMap::new(),
                next_cursor: String::new(),
                has_more: false,
            });
        };

        let (where_sql, mut args) = where_clause(query, true);
        // One extra row says whether another page exists, without counting the
        // whole set.
        args.push(Value::Integer(query.limit as i64 + 1));
        let sql = format!(
            "SELECT {LIST_COLUMNS} FROM contents{where_sql}{} LIMIT ?",
            order_clause(&query.sort)
        );
        let mut rows = reader
            .conn
            .query(sql, args)
            .await
            .map_err(|err| anyhow::anyhow!("list contents: {err}"))?;

        let mut page = Page {
            rows: Vec::new(),
            terms: BTreeMap::new(),
            next_cursor: String::new(),
            has_more: false,
        };
        while let Some(row) = rows.next().await.map_err(db_error)? {
            page.rows.push(list_row(&row)?);
        }

        if page.rows.len() > query.limit {
            page.rows.truncate(query.limit);
            page.has_more = true;
            let last = page.rows.last().expect("a page longer than its limit");
            page.next_cursor = cursor_for(last, &query.sort).encode();
        }

        let ids = page
            .rows
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>();
        page.terms = self.terms_for(&ids).await?;
        Ok(page)
    }

    /// How many items a query selects, cursor and limit disregarded.
    ///
    /// It shares [`where_clause`] with [`ReadModel::list`], so a total can
    /// never describe a different set than the rows it is a total of.
    pub async fn count(&self, query: &Query) -> anyhow::Result<i64> {
        let Some(reader) = self.reader().await? else {
            return Ok(0);
        };
        let (where_sql, args) = where_clause(query, false);
        let sql = format!("SELECT count(*) FROM contents{where_sql}");
        let mut rows = reader
            .conn
            .query(sql, args)
            .await
            .map_err(|err| anyhow::anyhow!("count contents: {err}"))?;
        let Some(row) = rows.next().await.map_err(db_error)? else {
            return Ok(0);
        };
        integer(row.get_value(0).map_err(db_error)?)
    }

    /// How many items of one kind the site holds.
    ///
    /// `/site` counts each kind it declares, and the studio shows the number
    /// beside a section. It goes through the same query as a listing with a
    /// kind filter, so the number and the page can never disagree about what a
    /// kind is, and the trash stays out of it: an item waiting to be deleted is
    /// not part of the site's answer about itself.
    pub async fn count_kind(&self, kind: &str) -> anyhow::Result<i64> {
        let query = Query {
            kinds: vec![kind.to_owned()],
            ..Query::default()
        };
        self.count(&query).await
    }

    /// How many distinct terms one taxonomy holds, over the items a query
    /// selects.
    ///
    /// `/taxonomies` asks this per taxonomy to say how many terms it has, which
    /// is the number of distinct slugs rather than the number of rows: `Go` and
    /// `go` are one term written two ways, and a term list would draw it once.
    /// An empty slug is not a term, which is why it is excluded here as it is in
    /// the Go side's aggregation.
    pub async fn count_terms(&self, taxonomy: &str, query: &Query) -> anyhow::Result<i64> {
        let Some(reader) = self.reader().await? else {
            return Ok(0);
        };
        let (where_sql, mut args) = where_clause(query, false);
        let sql = format!(
            "SELECT count(*) FROM (SELECT DISTINCT slug FROM terms \
             WHERE taxonomy = ? AND slug <> '' AND content_id IN \
             (SELECT id FROM contents{where_sql}))"
        );
        args.insert(0, Value::Text(taxonomy.to_owned()));
        let mut rows = reader
            .conn
            .query(sql, args)
            .await
            .map_err(|err| anyhow::anyhow!("count terms: {err}"))?;
        let Some(row) = rows.next().await.map_err(db_error)? else {
            return Ok(0);
        };
        integer(row.get_value(0).map_err(db_error)?)
    }

    /// One taxonomy's terms, each with how many items carry it and the other
    /// ways they write it, over the items a query selects.
    ///
    /// Terms with one slug are one term: `/tags/go/` is where every spelling of
    /// `go` leads, so the list draws one row for them and counts each item once
    /// however many spellings it wrote. The name is the spelling most items use
    /// -- a tag cloud built out of one author's lowercase typo is not the
    /// site's word for the tag.
    pub async fn term_counts(&self, taxonomy: &str, query: &Query) -> anyhow::Result<Vec<Term>> {
        let Some(reader) = self.reader().await? else {
            return Ok(Vec::new());
        };
        let (where_sql, mut args) = where_clause(query, false);
        // One row per way a term is written, saying how many items write it so
        // and how many carry the term at all. The second number is what a term
        // list shows, so it is the distinct count rather than the sum.
        let sql = format!(
            "WITH used AS (SELECT slug, term, content_id FROM terms \
             WHERE taxonomy = ? AND slug <> '' AND content_id IN \
             (SELECT id FROM contents{where_sql})) \
             SELECT spelled.slug, spelled.term, spelled.items, carried.items \
             FROM (SELECT slug, term, count(*) AS items FROM used GROUP BY slug, term) AS spelled \
             JOIN (SELECT slug, count(DISTINCT content_id) AS items FROM used GROUP BY slug) AS carried \
             ON carried.slug = spelled.slug"
        );
        args.insert(0, Value::Text(taxonomy.to_owned()));
        let mut rows = reader
            .conn
            .query(sql, args)
            .await
            .map_err(|err| anyhow::anyhow!("read terms of {taxonomy}: {err}"))?;

        // slug -> (how many items write it each way, how many carry it)
        let mut by_slug: BTreeMap<String, (BTreeMap<String, i64>, i64)> = BTreeMap::new();
        while let Some(row) = rows.next().await.map_err(db_error)? {
            let slug = text(row.get_value(0).map_err(db_error)?)?;
            let term = text(row.get_value(1).map_err(db_error)?)?;
            let spelled = integer(row.get_value(2).map_err(db_error)?)?;
            let carried = integer(row.get_value(3).map_err(db_error)?)?;
            let (spellings, items) = by_slug
                .entry(slug)
                .or_insert_with(|| (BTreeMap::new(), carried));
            spellings.insert(term, spelled);
            *items = carried;
        }

        let mut out = by_slug
            .into_values()
            .map(|(spellings, carried)| {
                let mut names = spellings.into_iter().collect::<Vec<_>>();
                // Most used first, and ways used alike in byte order, so that
                // `Go` is named before `go`.
                names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                let mut names = names.into_iter().map(|(name, _)| name);
                let term = names.next().unwrap_or_default();
                Term {
                    term,
                    count: carried,
                    variants: names.collect(),
                }
            })
            .collect::<Vec<_>>();
        // Most used first, then by name, so that a tag cloud keeps its order.
        out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.term.cmp(&b.term)));
        Ok(out)
    }
}

/// The WHERE clause a query selects, and the values it binds.
///
/// The cursor is part of the set only when paging: a count asks how many items
/// match, not how many are left after this page.
fn where_clause(query: &Query, with_cursor: bool) -> (String, Vec<Value>) {
    let mut parts: Vec<(String, Vec<Value>)> = Vec::new();

    let mut list = |clause: &str, values: Vec<String>| {
        parts.push((
            format!("{clause} IN ({})", placeholders(values.len())),
            values.into_iter().map(Value::Text).collect(),
        ));
    };
    if !query.kinds.is_empty() {
        list("kind", query.kinds.clone());
    }
    if !query.statuses.is_empty() {
        list("status", query.statuses.clone());
    }
    if !query.locales.is_empty() {
        list("locale", query.locales.clone());
    }
    if !query.ids.is_empty() {
        list("id", query.ids.clone());
    }

    if query.deleted_only {
        parts.push(("deleted_at IS NOT NULL".to_owned(), Vec::new()));
    } else if !query.include_deleted {
        parts.push(("deleted_at IS NULL".to_owned(), Vec::new()));
    }

    if let Some(range) = query.published {
        if let Some(from) = range.from {
            parts.push(("published_at >= ?".to_owned(), vec![Value::Integer(from)]));
        }
        if let Some(to) = range.to {
            parts.push(("published_at <= ?".to_owned(), vec![Value::Integer(to)]));
        }
    }
    if let Some(range) = query.updated {
        if let Some(from) = range.from {
            parts.push(("updated_at >= ?".to_owned(), vec![Value::Integer(from)]));
        }
        if let Some(to) = range.to {
            parts.push(("updated_at <= ?".to_owned(), vec![Value::Integer(to)]));
        }
    }

    if !query.text.is_empty() {
        // SQLite's LIKE is case-insensitive for ASCII, and the Go side relies on
        // that rather than folding the text itself.
        let like = format!("%{}%", query.text);
        parts.push((
            "(title LIKE ? OR excerpt LIKE ? OR body LIKE ?)".to_owned(),
            vec![
                Value::Text(like.clone()),
                Value::Text(like.clone()),
                Value::Text(like),
            ],
        ));
    }

    // A term is found by its slug, however the item writes it.
    for (taxonomy, terms) in &query.terms_any {
        if terms.is_empty() {
            continue;
        }
        let mut args = vec![Value::Text(taxonomy.clone())];
        args.extend(terms.iter().map(|term| Value::Text(term_slug(term))));
        parts.push((
            format!(
                "id IN (SELECT content_id FROM terms WHERE taxonomy = ? AND slug IN ({}))",
                placeholders(terms.len())
            ),
            args,
        ));
    }
    for (taxonomy, terms) in &query.terms_all {
        for term in terms {
            parts.push((
                "id IN (SELECT content_id FROM terms WHERE taxonomy = ? AND slug = ?)".to_owned(),
                vec![Value::Text(taxonomy.clone()), Value::Text(term_slug(term))],
            ));
        }
    }

    if with_cursor && let Some(cursor) = &query.cursor {
        // Normalize has already checked the ordering, so a cursor of the wrong
        // length is the one thing left that cannot continue it.
        if let Some((clause, args)) = cursor_clause(&query.sort, cursor) {
            parts.push((clause, args));
        }
    }

    let clauses = parts
        .iter()
        .map(|(clause, _)| clause.clone())
        .collect::<Vec<_>>();
    let args = parts.into_iter().flat_map(|(_, args)| args).collect();
    if clauses.is_empty() {
        return (String::new(), args);
    }
    (format!(" WHERE {}", clauses.join(" AND ")), args)
}

/// The comparison that continues an ordering, as a lexicographic range.
///
/// With sort keys (a, b) it expands to `a < ?a OR (a = ?a AND b < ?b)`, which a
/// range scan over the matching index satisfies without sorting the result.
fn cursor_clause(sort: &[SortKey], cursor: &Cursor) -> Option<(String, Vec<Value>)> {
    if cursor.values.len() != sort.len() {
        return None;
    }
    let mut branches = Vec::new();
    let mut args = Vec::new();
    for (i, key) in sort.iter().enumerate() {
        let mut parts = Vec::new();
        for (j, before) in sort.iter().enumerate().take(i) {
            parts.push(format!("{} = ?", sort_column(&before.field)));
            args.push(cursor_arg(&before.field, &cursor.values[j]));
        }
        let operator = if key.desc { "<" } else { ">" };
        parts.push(format!("{} {operator} ?", sort_column(&key.field)));
        args.push(cursor_arg(&key.field, &cursor.values[i]));
        branches.push(format!("({})", parts.join(" AND ")));
    }
    Some((format!("({})", branches.join(" OR ")), args))
}

fn order_clause(sort: &[SortKey]) -> String {
    let parts = sort
        .iter()
        .map(|key| {
            let direction = if key.desc { "DESC" } else { "ASC" };
            format!("{} {direction}", sort_column(&key.field))
        })
        .collect::<Vec<_>>();
    format!(" ORDER BY {}", parts.join(", "))
}

/// The column an ordering field names. [`Query::normalize`] has already refused
/// unknown fields, so no request text reaches the SQL here.
///
/// An item without a publication date sorts as oldest rather than first, which
/// is why its column is coalesced instead of compared as NULL.
fn sort_column(field: &str) -> &'static str {
    match field {
        "published_at" => "COALESCE(published_at, 0)",
        "updated_at" => "updated_at",
        "created_at" => "created_at",
        "title" => "title",
        "slug" => "slug",
        _ => "id",
    }
}

/// The instant Go's zero `time.Time` reports, which is what its cursor carries
/// for an item whose stored time is 0.
///
/// It is not a truth about content -- the year 1 is not a date an item was
/// written -- but it is the value the ordering compared against, so a cursor
/// that carries 0 instead would continue a different ordering.
const ZERO_TIME_UNIX: i64 = -62_135_596_800;

/// The position of one row in the ordering, as the values a cursor carries.
fn cursor_for(row: &Row, sort: &[SortKey]) -> Cursor {
    Cursor {
        values: sort
            .iter()
            .map(|key| match key.field.as_str() {
                "published_at" => row.published_at.unwrap_or(0).to_string(),
                // A stored 0 is read back as the zero time, and the zero time
                // is what the cursor then carries.
                "updated_at" => or_zero_time(row.updated_at).to_string(),
                "created_at" => or_zero_time(row.created_at).to_string(),
                "title" => row.title.clone(),
                "slug" => row.slug.clone(),
                _ => row.id.clone(),
            })
            .collect(),
    }
}

fn or_zero_time(unix: i64) -> i64 {
    if unix == 0 { ZERO_TIME_UNIX } else { unix }
}

fn cursor_arg(field: &str, value: &str) -> Value {
    match field {
        "published_at" | "updated_at" | "created_at" => Value::Integer(value.parse().unwrap_or(0)),
        _ => Value::Text(value.to_owned()),
    }
}

/// A term's page address, which is not the same thing as a slug: it folds ASCII
/// case and turns spaces and slashes into dashes, and it leaves every other
/// character alone.
///
/// Public within the crate because a taxonomy's page is addressed the same way
/// as its terms': `url::Resolver` needs it to say where `/tags/` lives.
pub(crate) fn term_slug(term: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for character in term.trim().chars() {
        match character {
            '/' | ' ' | '\t' => {
                if !last_dash {
                    out.push('-');
                    last_dash = true;
                }
            }
            'A'..='Z' => {
                out.push(character.to_ascii_lowercase());
                last_dash = false;
            }
            other => {
                out.push(other);
                last_dash = false;
            }
        }
    }
    out.trim_matches('-').to_owned()
}

fn placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(",")
}

/// One row of a listing.
fn list_row(row: &turso::Row) -> anyhow::Result<Row> {
    Ok(Row {
        id: text(column(row, 0)?)?,
        kind: text(column(row, 1)?)?,
        slug: text(column(row, 2)?)?,
        title: text(column(row, 3)?)?,
        status: text(column(row, 4)?)?,
        locale: text(column(row, 5)?)?,
        locator: text(column(row, 6)?)?,
        revision: text(column(row, 7)?)?,
        excerpt: text(column(row, 8)?)?,
        meta_json: text(column(row, 9)?)?,
        created_at: integer(column(row, 10)?)?,
        updated_at: integer(column(row, 11)?)?,
        published_at: optional_integer(column(row, 12)?)?,
        modified_ns: integer(column(row, 13)?)?,
        ..Row::default()
    })
}

fn column(row: &turso::Row, at: usize) -> anyhow::Result<Value> {
    row.get_value(at).map_err(db_error)
}

fn db_error(err: turso::Error) -> anyhow::Error {
    anyhow::anyhow!("{err}")
}
fn text(value: Value) -> anyhow::Result<String> {
    match value {
        Value::Text(text) => Ok(text),
        Value::Null => Ok(String::new()),
        other => anyhow::bail!("expected text, found {other:?}"),
    }
}

fn integer(value: Value) -> anyhow::Result<i64> {
    match value {
        Value::Integer(number) => Ok(number),
        Value::Real(number) => Ok(number as i64),
        other => anyhow::bail!("expected an integer, found {other:?}"),
    }
}

fn optional_integer(value: Value) -> anyhow::Result<Option<i64>> {
    match value {
        Value::Null => Ok(None),
        other => Ok(Some(integer(other)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turso hands the next open of a file the database this process already
    /// has, whatever flags that open asked for. A server that owns the index
    /// answers a list with a handle per query and reconciles on every watcher
    /// settle, so the two are open at once: a reader opened read-only leaves an
    /// object behind that the writer's open is given instead, and the pass says
    /// `database is readonly` and never reaches the list. The reader has to be
    /// opened the way the writer will want the file.
    #[tokio::test]
    async fn a_reader_does_not_poison_the_writer_of_its_own_index() {
        let root = tempfile::tempdir().unwrap();
        kite_index::write::Writer::open(root.path())
            .await
            .unwrap()
            .reconcile(&[])
            .await
            .unwrap();

        let model = ReadModel::new(root.path().join(crate::project::INDEX_PATH), true);
        // Held across the writer's open, the way an answer in flight is.
        let reader = model.reader().await.unwrap().expect("the index is there");
        assert!(model.get("no-such-id").await.is_ok());

        let writer = kite_index::write::Writer::open(root.path())
            .await
            .expect("the writer opens over a reader of the same file");
        writer
            .reconcile(&[])
            .await
            .expect("and reconciles through it");
        drop(reader);
    }

    /// The same file, read by a process that is not its writer: nothing is
    /// there until the indexer has written something, and asking must not make
    /// an index that the indexer would disagree with.
    #[tokio::test]
    async fn a_project_with_no_index_answers_nothing() {
        let root = tempfile::tempdir().unwrap();
        let model = ReadModel::new(root.path().join(crate::project::INDEX_PATH), false);
        assert!(model.get("anything").await.unwrap().is_none());
        assert!(!root.path().join(crate::project::INDEX_PATH).exists());
    }
}
