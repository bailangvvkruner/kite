//! Which folders hold content, and how their items are laid out.
//!
//! The registry is the same two built-in kinds the Go side registers, plus the
//! kinds a site declares in `content.types`. The defaults a declared kind gets
//! when it leaves them out are the Go side's (`ContentTypes`), because a kind
//! that leaves out its `dir` lands in `content/<kind>` on both sides or the
//! dump would disagree about where to look.

use crate::config::Config;

/// How a kind's items sit on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// A directory holding `index.md` and the item's media.
    Bundle,
    /// One markdown file.
    Single,
}

/// One kind of content, reduced to what finding its files and linking its
/// items needs.
#[derive(Debug, Clone)]
pub struct Kind {
    pub kind: String,
    pub dir: String,
    /// Where an item's page lives, with `:slug` standing for its slug.
    pub route: String,
    pub layout: Layout,
    pub taxonomies: Vec<String>,
}

/// The kinds a project has: the built-in ones first, then the declared ones, in
/// the order the Go registry holds them.
pub fn kinds(config: &Config) -> Vec<Kind> {
    let mut out = vec![
        Kind {
            kind: "post".to_owned(),
            dir: "posts".to_owned(),
            route: "/posts/:slug".to_owned(),
            layout: Layout::Bundle,
            taxonomies: vec!["tags".to_owned(), "categories".to_owned()],
        },
        Kind {
            kind: "page".to_owned(),
            dir: "pages".to_owned(),
            route: "/:slug".to_owned(),
            layout: Layout::Single,
            taxonomies: Vec::new(),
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
            route,
            layout: match declared.layout.as_str() {
                "single" => Layout::Single,
                _ => Layout::Bundle,
            },
            dir,
            taxonomies: declared.taxonomies.clone(),
        });
    }
    out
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
