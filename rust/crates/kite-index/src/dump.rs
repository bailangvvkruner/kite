//! Renders a database as text that two implementations can diff.
//!
//! Nothing about the format is clever. It exists so that a Rust reader and the
//! Go writer can be compared byte for byte, which means every choice here has
//! to be one the Go side can make identically:
//!
//! * tables sorted by name, then declared column order, then primary key;
//! * `NULL` and the empty string are different tokens (`~` and `s""`);
//! * text is escaped, so a body with newlines stays on one line;
//! * integers carry their type (`i42`), so a column that changes affinity shows
//!   up as a diff rather than as a differently-rendered number.

use std::fmt::Write as _;

use turso::{Connection, Value};

use crate::Result;

pub const HEADER: &str = "kite-index-dump v1";

struct Column {
    name: String,
    type_name: String,
    notnull: bool,
    default: Option<String>,
    pk: i64,
}

pub async fn render(conn: &Connection) -> Result<String> {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');

    let mut tables = Vec::new();
    let mut rows = conn
        .query("select name from sqlite_master where type = 'table'", ())
        .await?;
    while let Some(row) = rows.next().await? {
        let name: String = row.get(0)?;
        // SQLite's own bookkeeping is not part of the read model.
        if !name.starts_with("sqlite_") {
            tables.push(name);
        }
    }
    tables.sort();

    for table in &tables {
        let cols = columns(conn, table).await?;
        let _ = writeln!(out, "table {table} {}", cols.len());
        for (cid, col) in cols.iter().enumerate() {
            let _ = writeln!(
                out,
                "col {cid} {} {} notnull={} pk={} default={}",
                col.name,
                col.type_name,
                u8::from(col.notnull),
                col.pk,
                match &col.default {
                    Some(d) => encode_text(d),
                    None => "~".to_string(),
                }
            );
        }

        let mut counted = conn
            .query(&format!("select count(*) from \"{table}\""), ())
            .await?;
        let count: i64 = match counted.next().await? {
            Some(row) => row.get(0)?,
            None => 0,
        };
        let _ = writeln!(out, "rows {count}");

        let sql = format!("select * from \"{table}\" {}", order_by(&cols));
        let mut rows = conn.query(&sql, ()).await?;
        while let Some(row) = rows.next().await? {
            out.push_str("row");
            for i in 0..row.column_count() {
                out.push(' ');
                out.push_str(&encode(row.get_value(i)?));
            }
            out.push('\n');
        }
    }

    Ok(out)
}

async fn columns(conn: &Connection, table: &str) -> Result<Vec<Column>> {
    let mut rows = conn
        .query(&format!("pragma table_info(\"{table}\")"), ())
        .await?;
    let mut cols = Vec::new();
    while let Some(row) = rows.next().await? {
        cols.push(Column {
            name: row.get(1)?,
            type_name: row.get(2)?,
            notnull: row.get::<i64>(3)? != 0,
            default: match row.get_value(4)? {
                Value::Null => None,
                Value::Text(s) => Some(s),
                other => {
                    return Err(
                        format!("default of {table}.{}: {other:?}", row.get::<String>(1)?).into(),
                    );
                }
            },
            pk: row.get(5)?,
        });
    }
    Ok(cols)
}

/// Primary key order, which is the only ordering both sides can agree on
/// without inventing one.
fn order_by(cols: &[Column]) -> String {
    let mut keys: Vec<&Column> = cols.iter().filter(|c| c.pk > 0).collect();
    if keys.is_empty() {
        return "order by rowid".to_string();
    }
    keys.sort_by_key(|c| c.pk);
    let names: Vec<String> = keys.iter().map(|c| format!("\"{}\"", c.name)).collect();
    format!("order by {}", names.join(", "))
}

fn encode(value: Value) -> String {
    match value {
        Value::Null => "~".to_string(),
        Value::Integer(n) => format!("i{n}"),
        Value::Real(f) => format!("r{f}"),
        Value::Text(s) => encode_text(&s),
        Value::Blob(b) => {
            let mut out = String::with_capacity(1 + b.len() * 2);
            out.push('b');
            for byte in b {
                let _ = write!(out, "{byte:02x}");
            }
            out
        }
    }
}

/// Text is printed as `s"..."` with the same escapes the Go side applies, so
/// that a body containing newlines, quotes or control characters stays on one
/// line and cannot be mistaken for two rows.
fn encode_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 3);
    out.push_str("s\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl std::fmt::Debug for Column {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.name, self.type_name)
    }
}
