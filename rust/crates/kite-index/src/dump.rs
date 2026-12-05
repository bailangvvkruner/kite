//! Renders a read model as text that two implementations can compare byte for
//! byte.
//!
//! This is a diff format, not a product contract: the Go half lives in
//! `internal/index/dump_parity_test.go`. Everything here is chosen so that
//! agreement is *possible* — names sorted, rows ordered by primary key, every
//! value carrying its type, text escaped onto a single line — and so that a
//! disagreement lands on a line number instead of hiding.

use std::fmt;

use crate::{Cell, Index, Result, Table};

/// Bumped when the shape of the text changes, so that a stale pair of binaries
/// fails on the first line instead of comparing two different formats.
pub const HEADER: &str = "kite-index-dump v1";

/// Writes the whole read model to `out`.
pub async fn render(index: &Index, out: &mut impl fmt::Write) -> Result<()> {
    writeln!(out, "{HEADER}")?;
    for table in index.tables().await? {
        render_table(index, &table, out).await?;
    }
    Ok(())
}

async fn render_table(index: &Index, table: &Table, out: &mut impl fmt::Write) -> Result<()> {
    writeln!(out, "table {} {}", table.name, table.columns.len())?;
    for (cid, column) in table.columns.iter().enumerate() {
        writeln!(
            out,
            "col {cid} {} {} notnull={} pk={} default={}",
            column.name,
            column.type_name,
            u8::from(column.not_null),
            column.pk,
            match &column.default {
                Some(text) => Cell::Text(text.clone()).canonical(),
                None => "~".to_owned(),
            },
        )?;
    }

    writeln!(out, "rows {}", index.count(&table.name).await?)?;

    let sql = format!("select * from \"{}\" {}", table.name, table.order_by());
    let conn = index.lock();
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        out.write_str("row")?;
        for (at, column) in table.columns.iter().enumerate() {
            out.write_char(' ')?;
            let value: rusqlite::types::Value = row.get(at)?;
            out.write_str(&token(Cell::from(value), &column.type_name))?;
        }
        out.write_char('\n')?;
    }
    Ok(())
}

/// The token for one value, in the context of the column that holds it.
///
/// A blob inside a column that declares TEXT affinity is text: SQLite stores no
/// type with the value, so Go's driver hands it over as a string and rusqlite
/// hands it over as bytes. Rendering both as text is what lets the two dumps
/// agree on a database neither side would describe differently.
fn token(cell: Cell, declared_type: &str) -> String {
    match cell {
        Cell::Blob(bytes) if declares_text(declared_type) => {
            Cell::Text(String::from_utf8_lossy(&bytes).into_owned()).canonical()
        }
        other => other.canonical(),
    }
}

fn declares_text(declared_type: &str) -> bool {
    declared_type.to_ascii_uppercase().contains("TEXT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_in_a_text_column_reads_as_text() {
        let bytes = "正文".as_bytes().to_vec();
        assert_eq!(token(Cell::Blob(bytes.clone()), "TEXT"), "s\"正文\"");
        // The same bytes in a column that does not claim to be text are bytes.
        assert_eq!(token(Cell::Blob(bytes), "BLOB"), "be6ada3e69687");
    }

    // The rule is Go's, not SQLite's affinity rules: the two dumps have to agree
    // on one, and the one that already exists is the one the Go half applies.
    #[test]
    fn affinity_is_read_from_the_declared_type() {
        assert!(declares_text("TEXT"));
        assert!(declares_text("text"));
        assert!(declares_text("TEXT(10)"));
        assert!(!declares_text("INTEGER"));
        assert!(!declares_text("BLOB"));
    }
}
