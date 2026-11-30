//! Reads a Kite project the way the Go implementation reads it, one slice at a
//! time, and prints what it found.
//!
//! The slices are ordered by what can be compared byte for byte. `config` is
//! first because `kite.yaml` is the only input to a site that needs neither the
//! renderer nor the index, and because every later slice is defined in terms of
//! the values it resolves.

pub mod bundle;
pub mod claim;
pub mod codec;
pub mod config;
pub mod dump;
pub mod entities;
pub mod frontmatter;
pub mod item;
pub mod items;
pub mod paths;
pub mod scan;
pub mod schema;
pub mod skim;
pub mod term;
pub mod time;
pub mod types;
pub mod yaml;
