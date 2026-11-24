//! Reads the derived read model.
//!
//! The schema is not copied here: [`SCHEMA`] *is* the Go side's
//! `internal/index/schema.sql`, included at compile time. A column added on
//! either side therefore fails to compile, or fails the dump diff, instead of
//! drifting quietly.

use std::fmt;
use std::path::{Path, PathBuf};

pub mod dump;
pub mod verify;

/// The read model's schema, shared with the Go implementation by inclusion.
pub const SCHEMA: &str = include_str!("../../../../internal/index/schema.sql");

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] turso::Error),

    #[error("cannot format the dump: {0}")]
    Format(#[from] fmt::Error),

    #[error("path is not valid UTF-8: {}", .0.display())]
    NonUtf8Path(PathBuf),
    #[error("{table}.{column}: default {default} is not text, and the dump has no token for it")]
    UnprintableDefault {
        table: String,
        column: String,
        default: String,
    },
}

/// One value as the database hands it over.
///
/// This exists rather than using [`turso::Value`] directly for two reasons: the
/// canonical text of a value is a property of the dump, and the orphan rule
/// keeps us from implementing it on someone else's type.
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

impl From<turso::Value> for Cell {
    fn from(value: turso::Value) -> Self {
        match value {
            turso::Value::Null => Self::Null,
            turso::Value::Integer(n) => Self::Integer(n),
            turso::Value::Real(x) => Self::Real(x),
            turso::Value::Text(s) => Self::Text(s),
            turso::Value::Blob(b) => Self::Blob(b),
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
    conn: turso::Connection,
}

impl Index {
    /// Opens a database the Go side may have written.
    ///
    /// Read-write on purpose: a database left in WAL mode keeps rows in the
    /// `-wal` file, and a reader that cannot replay it would quietly answer from
    /// an older database than the one on disk.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let path = path
            .to_str()
            .ok_or_else(|| Error::NonUtf8Path(path.into()))?;
        let db = turso::Builder::new_local(path).build().await?;
        Ok(Self {
            conn: db.connect()?,
        })
    }

    pub(crate) fn connection(&self) -> &turso::Connection {
        &self.conn
    }

    /// Every table the read model defines, sorted by name.
    pub async fn tables(&self) -> Result<Vec<Table>> {
        let mut rows = self
            .conn
            .query("select name from sqlite_master where type = 'table'", ())
            .await?;

        let mut names = Vec::new();
        while let Some(row) = rows.next().await? {
            let name: String = row.get(0)?;
            // SQLite's own bookkeeping is not part of the read model.
            if !name.starts_with("sqlite_") {
                names.push(name);
            }
        }
        names.sort();

        let mut tables = Vec::with_capacity(names.len());
        for name in names {
            let columns = self.columns(&name).await?;
            tables.push(Table { name, columns });
        }
        Ok(tables)
    }

    pub async fn count(&self, table: &str) -> Result<i64> {
        let mut rows = self
            .conn
            .query(&format!("select count(*) from \"{table}\""), ())
            .await?;
        match rows.next().await? {
            Some(row) => Ok(row.get(0)?),
            None => Ok(0),
        }
    }

    async fn columns(&self, table: &str) -> Result<Vec<Column>> {
        let mut rows = self
            .conn
            .query(&format!("pragma table_info(\"{table}\")"), ())
            .await?;
        let mut columns = Vec::new();
        while let Some(row) = rows.next().await? {
            let name: String = row.get(1)?;
            let default = match row.get_value(4)? {
                turso::Value::Null => None,
                turso::Value::Text(text) => Some(text),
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
                not_null: row.get::<i64>(3)? != 0,
                default,
                pk: row.get(5)?,
            });
        }
        Ok(columns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
