//! Reads the derived read model.
//!
//! The schema is not copied here: [`SCHEMA`] *is* the Go side's
//! `internal/index/schema.sql`, included at compile time. A column added on
//! either side therefore fails to compile, or fails the dump diff, instead of
//! drifting quietly.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::OptionalExtension;

pub mod dump;
pub mod git;
pub mod metajson;
pub mod verify;
pub mod write;

/// The read model's schema, shared with the Go implementation by inclusion.
pub const SCHEMA: &str = include_str!("../../../../internal/index/schema.sql");

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("cannot format the dump: {0}")]
    Format(#[from] fmt::Error),

    #[error("path is not valid UTF-8: {}", .0.display())]
    NonUtf8Path(PathBuf),

    #[error("{}: {}", .0.display(), .1)]
    Io(PathBuf, std::io::Error),
    #[error("{table}.{column}: default {default} is not text, and the dump has no token for it")]
    UnprintableDefault {
        table: String,
        column: String,
        default: String,
    },
}

/// One value as the database hands it over.
///
/// This exists rather than using [`rusqlite::types::Value`] directly for two
/// reasons: the canonical text of a value is a property of the dump, and the
/// orphan rule keeps us from implementing it on someone else's type.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Cell {
    /// The token this value prints as.
    ///
    /// `NULL` and the empty string are deliberately different tokens: in SQLite
    /// they are different values, and a dump that renders both as an empty gap
    /// cannot see a row change from one to the other.
    pub fn canonical(&self) -> String {
        match self {
            Self::Null => "~".to_owned(),
            Self::Integer(n) => format!("i{n}"),
            Self::Real(x) => format!("r{x}"),
            Self::Text(s) => format!("s{}", quoted(s)),
            Self::Blob(bytes) => {
                let mut out = String::with_capacity(1 + bytes.len() * 2);
                out.push('b');
                for byte in bytes {
                    out.push_str(&format!("{byte:02x}"));
                }
                out
            }
        }
    }
}

impl From<rusqlite::types::Value> for Cell {
    fn from(value: rusqlite::types::Value) -> Self {
        match value {
            rusqlite::types::Value::Null => Self::Null,
            rusqlite::types::Value::Integer(n) => Self::Integer(n),
            rusqlite::types::Value::Real(x) => Self::Real(x),
            rusqlite::types::Value::Text(s) => Self::Text(s),
            rusqlite::types::Value::Blob(b) => Self::Blob(b),
        }
    }
}

impl fmt::Display for Cell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical())
    }
}

/// Quotes and escapes text so that a body spanning lines stays one line.
///
/// The Go side applies the same rules character by character; anything that
/// would end up as a raw newline is the difference between one row and two.
fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A column as `pragma table_info` describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub type_name: String,
    pub not_null: bool,
    pub default: Option<String>,
    /// 0 for a plain column, 1..n for the position within the primary key.
    pub pk: i64,
}

/// A table, with the column order the dump prints.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub name: String,
    pub columns: Vec<Column>,
}

impl Table {
    /// Rows come out in primary key order, because rowid order is not a
    /// contract either driver has to honour.
    pub fn order_by(&self) -> String {
        let mut keys: Vec<&Column> = self.columns.iter().filter(|c| c.pk > 0).collect();
        if keys.is_empty() {
            return "order by rowid".to_owned();
        }
        keys.sort_by_key(|c| c.pk);
        let names: Vec<String> = keys.iter().map(|c| format!("\"{}\"", c.name)).collect();
        format!("order by {}", names.join(", "))
    }
}

/// An open read model.
pub struct Index {
    conn: Mutex<rusqlite::Connection>,
}

impl Index {
    /// Opens a database the Go or Rust indexer may have written.
    ///
    /// Read-write on purpose: a database left in WAL mode keeps rows in the
    /// `-wal` file, and a reader that cannot replay it would quietly answer from
    /// an older database than the one on disk.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = rusqlite::Connection::open(path.as_ref())?;
        conn.busy_timeout(Duration::from_secs(5))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, rusqlite::Connection> {
        self.conn.lock().expect("index mutex poisoned")
    }

    /// Applies the read model's schema, which is the Go side's own `schema.sql`.
    ///
    /// Every statement is `if not exists`, so this is safe to run on a database
    /// that already has it: opening a project's index is not the moment to
    /// decide whether it needs creating.
    pub(crate) fn apply_schema(&self) -> Result<()> {
        self.lock().execute_batch(SCHEMA)?;
        Ok(())
    }

    /// The value recorded under a key in `meta`, or none when no key is there.
    pub(crate) fn meta(&self, key: &str) -> Result<Option<String>> {
        meta_on(&self.lock(), key)
    }

    pub(crate) fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        set_meta_on(&self.lock(), key, value)
    }

    /// Every table the read model defines, sorted by name.
    pub async fn tables(&self) -> Result<Vec<Table>> {
        let conn = self.lock();
        let mut names = Vec::new();
        {
            let mut stmt = conn.prepare("select name from sqlite_master where type = 'table'")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                // SQLite's own bookkeeping is not part of the read model.
                if !name.starts_with("sqlite_") {
                    names.push(name);
                }
            }
        }
        names.sort();

        let mut tables = Vec::with_capacity(names.len());
        for name in names {
            let columns = columns_on(&conn, &name)?;
            tables.push(Table { name, columns });
        }
        Ok(tables)
    }

    pub async fn count(&self, table: &str) -> Result<i64> {
        let count: i64 =
            self.lock()
                .query_row(&format!("select count(*) from \"{table}\""), [], |row| {
                    row.get(0)
                })?;
        Ok(count)
    }
}

fn columns_on(conn: &rusqlite::Connection, table: &str) -> Result<Vec<Column>> {
    let mut stmt = conn.prepare(&format!("pragma table_info(\"{table}\")"))?;
    let mut rows = stmt.query([])?;
    let mut columns = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        let default = match row.get::<_, rusqlite::types::Value>(4)? {
            rusqlite::types::Value::Null => None,
            rusqlite::types::Value::Text(text) => Some(text),
            other => {
                return Err(Error::UnprintableDefault {
                    table: table.to_owned(),
                    column: name,
                    default: format!("{other:?}"),
                });
            }
        };
        columns.push(Column {
            name,
            type_name: row.get(2)?,
            not_null: row.get::<_, i64>(3)? != 0,
            default,
            pk: row.get(5)?,
        });
    }
    Ok(columns)
}

pub(crate) fn meta_on(conn: &rusqlite::Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("select value from meta where key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?)
}

pub(crate) fn set_meta_on(conn: &rusqlite::Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "insert into meta (key, value) values (?1, ?2)
         on conflict (key) do update set value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

/// Removes a file's row and the item it carried.
pub(crate) fn delete_by_path_on(conn: &rusqlite::Connection, path: &str) -> Result<()> {
    // The terms go first: the table is keyed by content id, so the id has
    // to be read before the row that holds it is gone.
    let mut ids = Vec::new();
    {
        let mut stmt = conn.prepare("select id from contents where path = ?1")?;
        let mut rows = stmt.query([path])?;
        while let Some(row) = rows.next()? {
            ids.push(row.get::<_, String>(0)?);
        }
    }
    for id in ids {
        conn.execute("delete from terms where content_id = ?1", [&id])?;
    }
    conn.execute("delete from contents where path = ?1", [path])?;
    conn.execute("delete from files where path = ?1", [path])?;
    Ok(())
}

/// The statements a schema file holds, in order, with comments dropped.
///
/// `schema.sql` is the Go side's own file and carries a `--` comment above
/// almost every statement, one of which holds a semicolon. Splitting on the
/// semicolon alone would therefore cut a statement in half at the point a
/// comment happens to describe it.
///
/// This is not what applies the schema -- `execute_batch` does, so that the
/// file runs as the one file it is -- but it is how the shape of that file is
/// checked, and a test that knows how many statements it holds is what notices
/// a table being added on one side only.
#[cfg(test)]
fn statements(schema: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in schema.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("--") || trimmed.is_empty() {
            continue;
        }
        current.push_str(line);
        current.push('\n');
        if trimmed.ends_with(';') {
            let statement = current.trim().trim_end_matches(';').trim().to_owned();
            if !statement.is_empty() {
                out.push(statement);
            }
            current.clear();
        }
    }
    let tail = current.trim().trim_end_matches(';').trim().to_owned();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_splits_into_whole_statements() {
        let parts = statements(SCHEMA);
        // Two pragmas, four tables and six indexes.
        assert_eq!(parts.len(), 12, "{}", parts.join("\n---\n"));
        assert!(parts[0].starts_with("PRAGMA journal_mode"), "{}", parts[0]);
        assert!(
            parts
                .iter()
                .any(|p| p.contains("CREATE TABLE IF NOT EXISTS contents")),
            "the contents table is missing"
        );
        // No statement is left holding a semicolon, or it is two.
        assert!(
            parts.iter().all(|p| !p.trim_end().ends_with(';')),
            "a statement kept its semicolon"
        );
    }

    // The comment above the last index holds a semicolon, which is exactly what
    // a split that ignored comments would cut the file at.
    #[test]
    fn a_semicolon_in_a_comment_does_not_cut_a_statement() {
        let parts = statements("-- a comment; with a semicolon\nselect 1;\n");
        assert_eq!(parts, vec!["select 1".to_owned()]);
    }

    #[test]
    fn null_and_the_empty_string_are_different_tokens() {
        assert_eq!(Cell::Null.canonical(), "~");
        assert_eq!(Cell::Text(String::new()).canonical(), "s\"\"");
        assert_ne!(
            Cell::Null.canonical(),
            Cell::Text(String::new()).canonical()
        );
    }

    #[test]
    fn values_carry_their_type() {
        assert_eq!(Cell::Integer(-3).canonical(), "i-3");
        assert_eq!(Cell::Real(1.5).canonical(), "r1.5");
        assert_eq!(Cell::Blob(vec![0x00, 0xff]).canonical(), "b00ff");
        // An integer and a text column holding the same digits must not print
        // the same, or a changed affinity would go unnoticed.
        assert_ne!(
            Cell::Integer(42).canonical(),
            Cell::Text("42".into()).canonical()
        );
    }

    #[test]
    fn text_stays_on_one_line() {
        assert_eq!(Cell::Text("a\nb".into()).canonical(), "s\"a\\nb\"");
        assert_eq!(Cell::Text("a\"b".into()).canonical(), "s\"a\\\"b\"");
        assert_eq!(Cell::Text("a\\b".into()).canonical(), "s\"a\\\\b\"");
        assert_eq!(Cell::Text("a\tb\r".into()).canonical(), "s\"a\\tb\\r\"");
        assert_eq!(Cell::Text("\u{7f}".into()).canonical(), "s\"\\x7f\"");
        // Text that is not ASCII survives as itself, not as byte escapes.
        assert_eq!(Cell::Text("中文".into()).canonical(), "s\"中文\"");
    }

    #[test]
    fn primary_key_order_is_the_order_columns_declare() {
        let table = |keys: &[(i64, &str)]| Table {
            name: "t".into(),
            columns: keys
                .iter()
                .map(|(pk, name)| Column {
                    name: (*name).into(),
                    type_name: "TEXT".into(),
                    not_null: true,
                    default: None,
                    pk: *pk,
                })
                .collect(),
        };

        assert_eq!(
            table(&[(2, "b"), (1, "a")]).order_by(),
            "order by \"a\", \"b\""
        );
        assert_eq!(table(&[(0, "x"), (0, "y")]).order_by(), "order by rowid");
    }
}
