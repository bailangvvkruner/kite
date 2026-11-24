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
        // Content the index refused. This server does not run the reconcile
        // that finds them (the Go side does, and writes the index both sides
        // read), so it has nothing to report and says nothing rather than
        // guessing.
        problems: Vec::new(),
        counts,
    };

    match api::succeed(&info) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}
