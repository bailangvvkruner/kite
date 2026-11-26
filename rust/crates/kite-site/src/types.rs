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

use crate::config::{Any, Config, ConfigError};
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

/// How a kind's items are listed, and read one after another.
///
/// `Date` is a blog: newest first on the page, and read from the oldest, which
/// is what "previous" means to someone reading it. `Weight` is documentation:
/// the order the front matter numbers, smallest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Date,
    Weight,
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
    /// How this kind's items are listed and read.
    pub order: Order,
    /// Whether this kind's items go in the site's feed.
    pub feed: bool,
}

/// The keys every kind may be sorted by, and the ones a displayed page may be
/// sorted by: the same list, because a listing is where sorting is asked for.
const SORTABLE: [&str; 3] = ["published_at", "updated_at", "title"];

/// The kinds a project has: the built-in ones first, then the declared ones, in
/// the order the Go registry holds them.
///
/// The declared ones are checked before they are handed out, because a kind
/// that cannot be used has to be refused where its author can still see the
/// line they wrote -- and because every caller of this would otherwise have to
/// remember to check. The messages are the Go registry's, word for word: they
/// are what an author reads when their `kite.yaml` is wrong.
pub fn kinds(config: &Config) -> Result<Vec<Kind>, ConfigError> {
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
            order: Order::Date,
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
            order: Order::Date,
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
            // An order the Go side would refuse has already been refused by
            // `Config::validate`, so anything but "weight" is the default.
            order: match declared.order.as_str() {
                "weight" => Order::Weight,
                _ => Order::Date,
            },
            feed: declared.feed,
        });
    }
    declared_ok(config, &out)?;
    Ok(out)
}

/// Refuses the kinds a site declares that could not be used, in the order the
/// Go registry checks them.
fn declared_ok(config: &Config, kinds: &[Kind]) -> Result<(), ConfigError> {
    let builtin = kinds.len().saturating_sub(config.content.types.len());
    let mut names: Vec<&str> = kinds[..builtin]
        .iter()
        .map(|kind| kind.kind.as_str())
        .collect();
    let mut dirs: Vec<(&str, &str)> = kinds[..builtin]
        .iter()
        .map(|kind| (kind.dir.as_str(), kind.kind.as_str()))
        .collect();
    let taxonomies: Vec<&str> = kinds
        .iter()
        .flat_map(|kind| kind.taxonomies.iter().map(String::as_str))
        .collect();

    for (declared, kind) in config.content.types.iter().zip(&kinds[builtin..]) {
        // A kind's own description has to hold together before anything is
        // said about how it sits beside the other kinds.
        if kind.kind.is_empty() {
            return fail("content type: kind is required");
        }
        if kind.dir.is_empty() {
            return fail(format!("content type {}: dir is required", kind.kind));
        }
        if kind.route.is_empty() {
            return fail(format!("content type {}: route is required", kind.kind));
        }
        match declared.layout.as_str() {
            "" | "bundle" | "single" => {}
            other => {
                return fail(format!(
                    "content type {}: unknown layout {other:?}",
                    kind.kind
                ));
            }
        }
        match declared.order.as_str() {
            "" | "date" | "weight" => {}
            other => {
                return fail(format!(
                    "content type {}: unknown order {other:?} (want date or weight)",
                    kind.kind
                ));
            }
        }
        if let Err(problem) = schema::validate(&declared.fields) {
            return fail(format!("content type {}: {problem}", kind.kind));
        }

        if !a_kind_name(&kind.kind) {
            return fail(format!(
                "content type {}: a kind is named by lowercase letters, digits, - and _",
                kind.kind
            ));
        }
        if names.contains(&kind.kind.as_str()) {
            return fail(format!(
                "content type {}: the kind is declared twice, or is built in",
                kind.kind
            ));
        }
        if !a_dir_name(&kind.dir) {
            return fail(format!(
                "content type {}: dir {:?} is not one folder named by lowercase letters, digits, - and _",
                kind.kind, kind.dir
            ));
        }
        if let Some((_, holder)) = dirs.iter().find(|(dir, _)| *dir == kind.dir) {
            return fail(format!(
                "content type {}: content/{} already holds the {holder} items",
                kind.kind, kind.dir
            ));
        }
        if taxonomies.contains(&kind.kind.as_str()) || taxonomies.contains(&kind.dir.as_str()) {
            return fail(format!(
                "content type {}: a taxonomy has the name, and its pages would be at the same address",
                kind.kind
            ));
        }
        if !kind.route.starts_with('/') || !kind.route.split('/').any(|part| part == ":slug") {
            return fail(format!(
                "content type {}: route {:?} does not start with / and hold :slug, as /{}/:slug does",
                kind.kind, kind.route, kind.dir
            ));
        }
        for name in &declared.taxonomies {
            if !a_kind_name(name) {
                return fail(format!(
                    "content type {}: taxonomy {name:?} is not named by lowercase letters, digits, - and _",
                    kind.kind
                ));
            }
        }

        names.push(kind.kind.as_str());
        dirs.push((kind.dir.as_str(), kind.kind.as_str()));
    }
    Ok(())
}

/// A kind is named by lowercase letters, digits, `-` and `_`, and starts with a
/// letter: `^[a-z][a-z0-9_-]*$` on the Go side.
fn a_kind_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// A folder is named by lowercase letters, digits, `-` and `_`, and may start
/// with a digit: `^[a-z0-9][a-z0-9_-]*$` on the Go side.
fn a_dir_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn fail<T>(message: impl Into<String>) -> Result<T, ConfigError> {
    Err(ConfigError(message.into()))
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
        kinds(&config).expect("declares")
    }

    fn refused(yaml: &str) -> String {
        let mut config: Config = serde_yaml::from_str(yaml).expect("parses");
        config.normalize();
        match kinds(&config) {
            Ok(_) => panic!("a bad kind was accepted"),
            Err(problem) => problem.to_string(),
        }
    }

    #[test]
    fn an_order_is_read_off_the_kind_that_declares_it() {
        let kinds = kinds_of("content:\n  types:\n    - kind: doc\n      order: weight\n");
        assert_eq!(kinds.last().unwrap().order, Order::Weight);
        let kinds = kinds_of("content:\n  types:\n    - kind: doc\n      order: date\n");
        assert_eq!(kinds.last().unwrap().order, Order::Date);
        let kinds = kinds_of("content:\n  types:\n    - kind: doc\n");
        assert_eq!(
            kinds.last().unwrap().order,
            Order::Date,
            "date is the default"
        );
    }

    #[test]
    fn an_order_nothing_could_read_is_refused() {
        assert_eq!(
            refused("content:\n  types:\n    - kind: doc\n      order: size\n"),
            "content type doc: unknown order \"size\" (want date or weight)"
        );
    }

    #[test]
    fn the_ways_a_kind_can_be_unusable_are_the_go_sides() {
        assert_eq!(
            refused("content:\n  types:\n    - kind: post\n"),
            "content type post: the kind is declared twice, or is built in"
        );
        assert_eq!(
            refused("content:\n  types:\n    - kind: note\n      dir: posts\n"),
            "content type note: content/posts already holds the post items"
        );
        assert_eq!(
            refused("content:\n  types:\n    - kind: Note\n"),
            "content type Note: a kind is named by lowercase letters, digits, - and _"
        );
        assert_eq!(
            refused("content:\n  types:\n    - kind: note\n      route: /notes/a-slug\n"),
            "content type note: route \"/notes/a-slug\" does not start with / and hold :slug, as /note/:slug does"
        );
        assert_eq!(
            refused("content:\n  types:\n    - kind: note\n      taxonomies: [Tags]\n"),
            "content type note: taxonomy \"Tags\" is not named by lowercase letters, digits, - and _"
        );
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
