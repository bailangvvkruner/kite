//! `GET /api/v1/taxonomies`: the taxonomies the site uses, and how many terms
//! each one holds.
//!
//! The names come from the registry rather than from the index, so a taxonomy
//! nobody has used yet is still listed -- it is a thing the site declares, and a
//! sidebar that only appeared once someone wrote a tag would be missing the
//! place to look for one. The numbers come from the index, and are the one part
//! that costs a query per taxonomy, the same shape `/site` has for kinds.

use axum::response::Response;

use crate::api;
use crate::contents::{State, internal};
use crate::query::Query;
use crate::wire;

/// `GET /api/v1/taxonomies`.
pub async fn get(state: &State) -> Response {
    let project = state.project().await;
    let names = kite_site::types::taxonomy_names(&project.kinds);

    let mut items = Vec::with_capacity(names.len());
    for name in names {
        let terms = match state.index.count_terms(&name, &Query::default()).await {
            Ok(total) => total,
            Err(err) => return internal(err),
        };
        items.push(wire::Taxonomy {
            name: name.clone(),
            terms,
            url: project
                .resolver
                .for_taxonomy(&name, &project.config.site.language),
        });
    }

    match api::succeed(&wire::List::whole(items)) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}
