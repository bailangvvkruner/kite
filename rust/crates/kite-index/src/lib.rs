//! Reads the derived read model.
//!
//! The schema is not copied here: [`SCHEMA`] *is* the Go side's
//! `internal/index/schema.sql`, included at compile time. A column added on
//! either side therefore fails to compile, or fails the dump diff, instead of
//! drifting quietly.

pub mod dump;

/// The read model's schema, shared with the Go implementation by inclusion.
pub const SCHEMA: &str = include_str!("../../../../internal/index/schema.sql");

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// Opens a database the Go side may have written.
///
/// Read-write on purpose: a database left in WAL mode has rows in the `-wal`
/// file, and a reader that cannot replay it would silently see an older
/// database than the one on disk.
pub async fn open(path: &str) -> Result<turso::Connection> {
    let db = turso::Builder::new_local(path).build().await?;
    Ok(db.connect()?)
}
