//! `GET /api/v1/site`: the project itself.
//!
//! It is the first request the studio makes on every screen, and it is small on
//! purpose: a title to put in the tab, the kinds and how many items each holds
//! to draw the sidebar, whether this server takes writes, and which Kite builds
//! the site. Everything that needs an item to answer lives somewhere else, so a
//! screen can be drawn before any content has been read.
//!
//! The counts are the one part that costs a query per kind. That is the same
//! shape the Go side has, and it is a count over an indexed column: making it
//! one grouped query would be faster and would put two implementations in
//! charge of agreeing about what a kind is.

use std::collections::BTreeMap;

use axum::response::Response;

use crate::api;
use crate::contents::{State, internal};
use crate::release::KiteRelease;
use crate::wire;

/// `GET /api/v1/site`.
pub async fn get(state: &State) -> Response {
    let project = state.project().await;
    let config = &project.config;

    let mut counts = BTreeMap::new();
    for kind in &project.kinds {
        match state.index.count_kind(&kind.kind).await {
            Ok(total) => counts.insert(kind.kind.clone(), total),
            Err(err) => return internal(err),
        };
    }

    let info = wire::SiteInfo {
        title: config.site.title.clone(),
        description: config.site.description.clone(),
        base_url: config.site.base_url.clone(),
        language: config.site.language.clone(),
        store: config.content.store.clone(),
        // The cell of the store x runtime matrix this server is: the same
        // "serve" the Go server reports, because it is the same cell — a
        // process serving a site — and not a claim about which language it is
        // written in.
        runtime: "serve".to_owned(),
        theme: config.theme.name.clone(),
        version: kite_core::VERSION.to_owned(),
        kite: KiteRelease::of(&project.root, kite_core::VERSION),
        writable: state.writable,
        // Content the index refused. The pass that builds it runs at startup,
        // before this server answers anything, so a file that would not parse
        // has already been written to stderr by then. Reporting an empty list
        // is therefore the truth here rather than a placeholder: this server
        // was started, which means it got past that pass.
        problems: Vec::new(),
        counts,
    };

    match api::succeed(&info) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}

/// What one indexing pass did, and what it could not read.
///
/// This is the startup pass as well as the one behind `kite index`, so it says
/// what both would say: a file the index refused is a line an author can act on,
/// and a pass that refused files must not look like one that found none.
pub struct Report {
    stats: kite_index::write::Stats,
    problems: Vec<kite_index::write::Problem>,
    quiet: bool,
}

impl Report {
    /// Says what the pass did, unless there is nothing worth saying.
    ///
    /// A server that re-indexes an unchanged project has done no work, and a
    /// line about it every time it starts is noise an author learns to skip. A
    /// pass that indexed something, removed something or refused something is
    /// worth a line, because each of those is a fact about the project the
    /// author would otherwise not hear.
    pub fn say(&self) {
        if self.quiet {
            return;
        }
        if self.stats.indexed == 0 && self.stats.removed == 0 && self.problems.is_empty() {
            return;
        }
        // `scanned` and `skipped` are printed with the two numbers that were
        // there before, because "indexed 32" on its own is ambiguous in the
        // one case that matters: a pass that walked 33 files and wrote 32 of
        // them says the same thing as a pass that walked 32. A file the tree
        // holds and the index does not is either a scan that missed it or a
        // skip that should not have happened, and those are different bugs in
        // different crates -- so the line has to say which.
        println!(
            "  indexed {} file(s), {} removed, {} problem(s), of {} scanned, {} skipped",
            self.stats.indexed,
            self.stats.removed,
            self.problems.len(),
            self.stats.scanned,
            self.stats.skipped
        );
        for problem in &self.problems {
            eprintln!("  {}: {}", problem.path, problem.reason);
        }
    }
}

/// Brings `.kite/cache/index.db` into agreement with the project's files.
///
/// The studio reads that database for every list, every count and every item it
/// opens, so a server that does not build it answers `GET /api/v1/contents` with
/// an empty list over a project full of posts. The files are the source of truth
/// and the database is a cache of them, which is why this can be run at any time
/// and why a failure to run it is not fatal: the pages still render from the
/// files, and the pass runs again on the next save or the next start.
pub async fn reindex(root: &std::path::Path) -> anyhow::Result<Report> {
    let config = kite_site::config::load(root)?;
    let kinds = kite_site::types::kinds(&config)?;
    let writer = kite_index::write::Writer::open(root).await?;
    let (stats, problems) = writer.reconcile(&kinds).await?;
    Ok(Report {
        stats,
        problems,
        quiet: false,
    })
}
