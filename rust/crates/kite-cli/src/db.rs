//! Reading the content index.
//!
//! The index is a SQLite file the Go indexer writes, so this is a reader of
//! someone else's schema: the columns below are the ones `internal/reader`
//! selects, in the same order, because a row that means one thing to the writer
//! and another to the reader is how a studio shows a title where a slug goes.
//!
//! Two habits come from the fact that another program owns the file:
//!
//! * The handle is opened on first use, not at startup. A project that has
//!   never been indexed is not an error -- the first save creates the file, and
//!   a server that cached "there is no index" would go on answering "no such
//!   item" for the rest of its life.
//! * Every request gets its own connection, so it sees the last write the
//!   indexer made rather than the snapshot of whenever the server started.

use std::path::PathBuf;

use tokio::sync::Mutex;
use turso::{Builder, Connection, Database, Value};

/// The columns an item is read from. Spelled out rather than `SELECT *` so that
/// a schema that grows a column cannot silently shift what is read into what.
const COLUMNS: &str = "id, kind, slug, title, status, locale, locator, path, revision, \
     body, body_format, excerpt, meta_json, aliases_json, \
     created_at, updated_at, published_at, deleted_at";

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
}

/// The read model, as long as there is one.
pub struct ReadModel {
    path: PathBuf,
    /// Opened once the file exists, and kept: opening a database is the
    /// expensive half, connecting to it is not.
    database: Mutex<Option<Database>>,
}

impl ReadModel {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            database: Mutex::new(None),
        }
    }

    /// A connection to the index, or nothing when this project has none yet.
    async fn connect(&self) -> anyhow::Result<Option<Connection>> {
        if !self.path.exists() {
            return Ok(None);
        }
        let mut slot = self.database.lock().await;
        if slot.is_none() {
            let path = self.path.to_str().ok_or_else(|| {
                anyhow::anyhow!("index path is not utf-8: {}", self.path.display())
            })?;
            let db = Builder::new_local(path)
                .build()
                .await
                .map_err(|err| anyhow::anyhow!("open {}: {err}", self.path.display()))?;
            *slot = Some(db);
        }
        let db = slot.as_ref().expect("just opened");
        Ok(Some(db.connect().map_err(|err| {
            anyhow::anyhow!("connect {}: {err}", self.path.display())
        })?))
    }

    /// One item, or nothing when no such id is indexed.
    pub async fn get(&self, id: &str) -> anyhow::Result<Option<Row>> {
        let Some(conn) = self.connect().await? else {
            return Ok(None);
        };
        let sql = format!("SELECT {COLUMNS} FROM contents WHERE id = ?1");
        let mut rows = conn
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
    pub async fn terms(
        &self,
        id: &str,
    ) -> anyhow::Result<std::collections::BTreeMap<String, Vec<String>>> {
        let mut out = std::collections::BTreeMap::new();
        let Some(conn) = self.connect().await? else {
            return Ok(out);
        };
        let mut rows = conn
            .query(
                "SELECT taxonomy, term FROM terms WHERE content_id = ?1 ORDER BY taxonomy, position",
                (id,),
            )
            .await
            .map_err(|err| anyhow::anyhow!("read terms of {id}: {err}"))?;
        while let Some(row) = rows.next().await.map_err(db_error)? {
            let taxonomy = text(row.get_value(0).map_err(db_error)?)?;
            let term = text(row.get_value(1).map_err(db_error)?)?;
            out.entry(taxonomy).or_insert_with(Vec::new).push(term);
        }
        Ok(out)
    }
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
