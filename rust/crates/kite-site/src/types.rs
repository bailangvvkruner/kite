//! Which folders hold content, and how their items are laid out.
//!
//! The registry is the same two built-in kinds the Go side registers, plus the
//! kinds a site declares in `content.types`. The defaults a declared kind gets
//! when it leaves them out are the Go side's (`ContentTypes`), because a kind
//! that leaves out its `dir` lands in `content/<kind>` on both sides or the
//! dump would disagree about where to look.
//!
//! It carries more than finding files needs: the studio draws a form from a
//! kind's field schema and a menu from its label, and both come from here
//! rather than from a second reading of `kite.yaml`.

use crate::config::{Any, Config};
use crate::schema::{self, Schema};

/// How a kind's items sit on disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Layout {
    /// A directory holding `index.md` and the item's media.
    #[default]
    Bundle,
    /// One markdown file.
    Single,
}

/// One kind of content.
///
/// `Default` is the kind nothing has been filled in on: stored as a bundle,
/// which is also what a declared kind gets when it leaves its layout out. Tests
/// and fixtures start here and say what they care about.
#[derive(Debug, Clone, Default)]
pub struct Kind {
    pub kind: String,
    /// What the studio calls it, which the site may say in its own words.
    pub label: String,
    pub dir: String,
    /// Where an item's page lives, with `:slug` standing for its slug.
    pub route: String,
    pub layout: Layout,
    pub taxonomies: Vec<String>,
    /// The front matter keys an item of this kind may be sorted by.
    pub sortable: Vec<String>,
    /// The fields the studio's form is generated from.
    pub fields: Schema,
    /// Whether this kind's items go in the site's feed.
    pub feed: bool,
}

/// The keys every kind may be sorted by, and the ones a displayed page may be
/// sorted by: the same list, because a listing is where sorting is asked for.
const SORTABLE: [&str; 3] = ["published_at", "updated_at", "title"];

/// The kinds a project has: the built-in ones first, then the declared ones, in
/// the order the Go registry holds them.
pub fn kinds(config: &Config) -> Vec<Kind> {
    let mut out = vec![
        Kind {
            kind: "post".to_owned(),
            label: "Post".to_owned(),
            dir: "posts".to_owned(),
            route: "/posts/:slug".to_owned(),
            layout: Layout::Bundle,
            taxonomies: vec!["tags".to_owned(), "categories".to_owned()],
            sortable: sortable(),
            fields: vec![
                field("description", schema::field_type::TEXT, "Description"),
                field("cover", schema::field_type::IMAGE, "Cover image"),
                schema::Field {
                    default: Some(Any::Bool(false)),
                    ..field("pinned", schema::field_type::BOOLEAN, "Pinned")
                },
            ],
            feed: true,
        },
        Kind {
            kind: "page".to_owned(),
            label: "Page".to_owned(),
            dir: "pages".to_owned(),
            route: "/:slug".to_owned(),
            layout: Layout::Single,
            taxonomies: Vec::new(),
            sortable: vec!["updated_at".to_owned(), "title".to_owned()],
            fields: vec![
                field("description", schema::field_type::TEXT, "Description"),
                field("menu_weight", schema::field_type::NUMBER, "Menu weight"),
            ],
            feed: false,
        },
    ];
    for declared in &config.content.types {
        let dir = if declared.dir.is_empty() {
            declared.kind.clone()
        } else {
            declared.dir.clone()
        };
        // A declared kind that leaves out its route lives at `/<dir>/:slug`,
        // which is the Go side's default and the reason `dir` is settled first.
        let route = if declared.route.is_empty() {
            format!("/{dir}/:slug")
        } else {
            declared.route.clone()
        };
        out.push(Kind {
            kind: declared.kind.clone(),
            label: if declared.label.is_empty() {
                declared.kind.clone()
            } else {
                declared.label.clone()
            },
            route,
            layout: match declared.layout.as_str() {
                "single" => Layout::Single,
                _ => Layout::Bundle,
            },
            dir,
            taxonomies: declared.taxonomies.clone(),
            sortable: sortable(),
            fields: declared.fields.clone(),
            feed: declared.feed,
        });
    }
    out
}

/// One field of a built-in kind's form.
fn field(key: &str, kind: &str, label: &str) -> schema::Field {
    schema::Field {
        key: key.to_owned(),
        kind: kind.to_owned(),
        label: label.to_owned(),
        ..schema::Field::default()
    }
}

/// The keys a declared kind may be sorted by, in the Go side's order.
fn sortable() -> Vec<String> {
    SORTABLE.iter().map(|key| (*key).to_owned()).collect()
}

/// Every taxonomy any kind uses, in one sorted list, once each.
///
/// Sorted because the answer is a list of names and the site's term pages are
/// built from it: an order that followed registration would make two identical
/// sites produce two different builds, and a term page's place in a menu would
/// depend on which kind happened to be declared first.
pub fn taxonomy_names(kinds: &[Kind]) -> Vec<String> {
    let mut out: Vec<String> = kinds
        .iter()
        .flat_map(|kind| kind.taxonomies.iter().cloned())
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds_of(yaml: &str) -> Vec<Kind> {
        let mut config: Config = serde_yaml::from_str(yaml).expect("parses");
        config.normalize();
        kinds(&config)
    }

    #[test]
    fn the_two_built_in_kinds_come_first() {
        let kinds = kinds_of("site:\n  title: T\n");
        let names: Vec<&str> = kinds.iter().map(|k| k.kind.as_str()).collect();
        assert_eq!(names, ["post", "page"]);
        assert_eq!(kinds[0].layout, Layout::Bundle);
        assert_eq!(kinds[1].layout, Layout::Single);
        assert_eq!(kinds[0].taxonomies, ["tags", "categories"]);
    }

    #[test]
    fn a_declared_kind_gets_the_same_defaults_as_the_go_side() {
        let kinds = kinds_of("content:\n  types:\n    - kind: note\n");
        let note = kinds.last().unwrap();
        assert_eq!(note.dir, "note", "an omitted dir is the kind's name");
        assert_eq!(note.layout, Layout::Bundle, "an omitted layout is a bundle");
    }

    #[test]
    fn a_declared_kind_says_where_its_items_live() {
        let kinds = kinds_of(
            "content:\n  types:\n    - kind: note\n      dir: notes\n      layout: single\n      taxonomies: [tags]\n",
        );
        let note = kinds.last().unwrap();
        assert_eq!(note.dir, "notes");
        assert_eq!(note.layout, Layout::Single);
        assert_eq!(note.taxonomies, ["tags"]);
    }
}
