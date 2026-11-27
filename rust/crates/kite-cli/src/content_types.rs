//! `GET /api/v1/content-types`: what kinds of content the site has, and the form
//! that writes one.
//!
//! This is the answer that makes the studio additive rather than opinionated: it
//! knows about no kinds of its own, and draws whatever this returns. A kind a
//! site declares arrives with its own fields, its own taxonomies, its own
//! address, and the studio has no code that mentions it.
//!
//! Three parts come from three places, which is why this is a slice of its own:
//!
//! * the kinds and their schemas, from the registry (`/taxonomies` used only its
//!   names, this reads the whole of it);
//! * the templates each kind may choose, from the theme's `theme.yaml` — the
//!   first answer here that depends on a theme at all;
//! * the default category a new item is filed under, from the site's language.
//!
//! The field schema travels as written, in declaration order. Order is the
//! contract here more than anywhere else: it is the order the form is drawn in,
//! and a map would lose it.

use axum::response::Response;

use crate::api;
use crate::contents::{State, internal};
use crate::theme;
use crate::wire;

/// `GET /api/v1/content-types`.
pub async fn get(state: &State) -> Response {
    let project = state.project().await;
    let config = &project.config;
    let new_category = config.content.new_category(&config.site.language);
    let layouts = &project.theme.layouts;

    let items: Vec<wire::ContentType> = project
        .kinds
        .iter()
        .map(|kind| wire::ContentType {
            kind: kind.kind.clone(),
            label: kind.label.clone(),
            dir: kind.dir.clone(),
            route: kind.route.clone(),
            layout: match kind.layout {
                kite_site::types::Layout::Bundle => "bundle",
                kite_site::types::Layout::Single => "single",
            }
            .to_owned(),
            taxonomies: kind.taxonomies.clone(),
            sortable: kind.sortable.clone(),
            fields: kind.fields.clone(),
            new_terms: kind
                .taxonomies
                .iter()
                .any(|name| name == "categories")
                .then(|| {
                    [("categories".to_owned(), vec![new_category.clone()])]
                        .into_iter()
                        .collect()
                }),
            layouts: layouts_for(layouts, &kind.kind),
        })
        .collect();

    match api::succeed(&wire::List::whole(items)) {
        Ok(response) => response,
        Err(err) => internal(err.into()),
    }
}

/// The layouts a theme offers items of one kind, in the theme's order.
///
/// A layout that names no kinds is offered to every kind, which is the common
/// case: a theme that has one look for everything should not have to list the
/// kinds it has never heard of.
pub(crate) fn layouts_for(layouts: &[theme::Layout], kind: &str) -> Vec<wire::LayoutOption> {
    layouts
        .iter()
        // No kind named means every layout, including the ones that are offered
        // to particular kinds only.
        .filter(|layout| kind.is_empty() || layout.for_type(kind))
        .map(|layout| wire::LayoutOption {
            name: layout.name.clone(),
            // A layout with no label of its own is called by its name rather
            // than shown unlabelled in a menu.
            label: if layout.label.is_empty() {
                layout.name.clone()
            } else {
                layout.label.clone()
            },
            description: layout.description.clone(),
            types: layout.types.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(name: &str, types: &[&str]) -> theme::Layout {
        theme::Layout {
            name: name.to_owned(),
            types: types.iter().map(|kind| (*kind).to_owned()).collect(),
            ..theme::Layout::default()
        }
    }

    #[test]
    fn a_layout_without_a_label_is_offered_under_its_name() {
        let offered = layouts_for(&[layout("links", &[])], "page");
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].label, "links");
    }

    #[test]
    fn a_layout_that_names_kinds_is_offered_only_to_those() {
        let layouts = [layout("links", &["page"])];
        assert_eq!(layouts_for(&layouts, "page").len(), 1);
        assert!(layouts_for(&layouts, "post").is_empty());
    }

    #[test]
    fn no_kind_named_offers_every_layout() {
        // A theme's own page offers every layout it has, since there is no kind
        // to narrow it to: `layout.for_type("")` answers "no" for a layout
        // offered to one kind, which is right for a menu and wrong here.
        let layouts = [layout("links", &["page"]), layout("plain", &[])];
        assert_eq!(layouts_for(&layouts, "").len(), 2);
    }
}
