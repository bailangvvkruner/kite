//! `GET /api/v1/taxonomies`: the taxonomies the site uses, and how many terms
//! each one holds.
//!
//! The names come from the registry rather than from the index, so a taxonomy
//! nobody has used yet is still listed -- it is a thing the site declares, and a
//! sidebar that only appeared once someone wrote a tag would be missing the
//! place to look for one. The numbers come from the index, and are the one part
//! that costs a query per taxonomy, the same shape `/site` has for kinds.

use axum::http::StatusCode;
use axum::response::Response;

use crate::api;
use crate::contents::{State, asked, internal};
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

/// `GET /api/v1/taxonomies/{taxonomy}/terms`.
///
/// The counterpart of `/contents`: the same filters, the same refusals, and the
/// same answer shape, but over the words the items are filed under rather than
/// the items themselves. A term list is what a sidebar draws and what an author
/// picks from when filing a post, so it has to agree with `/contents` about what
/// a filter selects -- which is why both go through the same query.
pub async fn terms(state: &State, taxonomy: &str, raw_query: &str) -> Response {
    let project = state.project().await;
    // A taxonomy is a thing the site declares, so one it does not declare is
    // not an empty list: it is a name that means nothing here.
    if !kite_site::types::taxonomy_names(&project.kinds)
        .iter()
        .any(|name| name == taxonomy)
    {
        return api::fail(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("no such taxonomy: {taxonomy}"),
        );
    }

    let listing = match asked(raw_query) {
        Ok(listing) => listing,
        Err(refusal) => return refusal.response(),
    };
    let mut asked = listing.query;
    // An aggregate is over the whole set, not one page of it, so a cursor is
    // accepted (it is a valid parameter) and then ignored rather than refused.
    asked.cursor = None;

    let counts = match state.index.term_counts(taxonomy, &asked).await {
        Ok(counts) => counts,
        Err(err) => return internal(err),
    };

    let items = counts
        .into_iter()
        .map(|count| wire::TermCount {
            // The term's page is the site's own address for it, in the site's
            // language, because a term list is drawn from the site's point of
            // view rather than from whichever locale happened to be asked for.
            url: project
                .resolver
                .for_term(taxonomy, &count.term, &project.config.site.language),
            term: count.term,
            count: count.count,
            variants: count.variants,
        })
        .collect::<Vec<_>>();

    match api::succeed(&wire::List::whole(items)) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}
