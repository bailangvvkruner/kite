//! The theme a project draws with, as much of it as the API asks about.
//!
//! A theme is a directory: `theme.yaml` says what it is and what it offers,
//! and the templates it offers are files beside it. Only the descriptor is read
//! here — the studio asks which layouts a kind may choose and, later, which
//! settings a theme declares, and both are answered by `theme.yaml` alone.
//!
//! The theme Kite ships with is compiled in, the same way the Go binary embeds
//! it: [`DEFAULT`] is the file under `themes/default`, read at build time. One
//! copy in the repository rather than one per implementation, and a site with
//! no theme of its own gets the same answer from both sides.
//!
//! What is *not* here: a theme's word packs. A theme may say its labels in the
//! site's language through `packs/`, and until that is ported a label a pack
//! would have translated is answered as the theme wrote it.

use std::path::{Path, PathBuf};

use kite_site::schema::Schema;
use serde::Deserialize;

/// Where a site keeps the themes it installed.
pub const DIR: &str = "themes";

/// The descriptor's file name.
pub const MANIFEST: &str = "theme.yaml";

/// The theme a site gets when it names none.
pub const BUILTIN: &str = "default";

/// The theme Kite ships with, embedded.
pub const DEFAULT: &str = include_str!("../../../../themes/default/theme.yaml");

/// One template a theme offers, chosen by name in an item's front matter.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub name: String,
    pub label: String,
    /// What the layout is for, in the theme author's words.
    pub description: String,
    /// The kinds it is offered to; empty means every kind.
    pub types: Vec<String>,
}

impl Layout {
    /// Reports whether items of a kind may choose this layout.
    pub fn for_type(&self, kind: &str) -> bool {
        self.types.is_empty() || self.types.iter().any(|name| name == kind)
    }
}

/// A menu a theme draws, which the site fills in.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Menu {
    pub name: String,
    pub label: String,
    /// What the menu is for, in the theme author's words.
    pub description: String,
    /// How many levels of links it draws; 1 is a row of links.
    pub depth: i64,
}

impl Menu {
    /// The levels the theme draws, with 0 read as the row of links it means.
    pub fn levels(&self) -> i64 {
        self.depth.max(1)
    }
}

/// The parsed `theme.yaml`, reduced to what the API answers about.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    #[serde(rename = "apiVersion")]
    pub api_version: String,
    pub title: String,
    pub description: String,
    /// The theme's own address, which the index compares against the repository
    /// it lists the theme under.
    pub homepage: String,
    /// The range of Kite releases the theme is written for.
    pub requires: String,
    /// What the theme can be built for: `static`, `dynamic`, or nothing, which
    /// means both.
    pub capabilities: Vec<String>,
    /// The picture of itself the theme ships, when it is not one of the names
    /// Kite looks for.
    pub screenshot: String,
    pub layouts: Vec<Layout>,
    pub menus: Vec<Menu>,
    /// What the theme can be configured with. A theme author gets a settings
    /// form without writing any admin code, so this is the form.
    pub settings: Schema,
    /// How many items a page of each listing shows when the theme would rather
    /// not follow `build.pageSize`.
    pub pagination: std::collections::BTreeMap<String, i64>,
}

impl Manifest {
    /// Reports whether the theme can be built into a static site. A theme that
    /// declares no capabilities at all can be built either way.
    pub fn supports_static(&self) -> bool {
        self.capabilities.is_empty()
            || self
                .capabilities
                .iter()
                .any(|name| name.eq_ignore_ascii_case("static"))
    }

    /// Reports whether the theme can be drawn from a running site.
    #[allow(dead_code)] // what a preview asks; the preview is the next port
    pub fn supports_dynamic(&self) -> bool {
        self.capabilities.is_empty()
            || self
                .capabilities
                .iter()
                .any(|name| name.eq_ignore_ascii_case("dynamic"))
    }
}

/// The file a named theme is read from, when it is one the site installed.
///
/// The built-in theme is compiled in: it has no file to read, and nothing on
/// disk can change it.
pub fn manifest_path(root: &Path, name: &str) -> Option<PathBuf> {
    if !valid_name(name) || name == BUILTIN {
        return None;
    }
    Some(root.join(DIR).join(name).join(MANIFEST))
}

/// Reads the theme a site names: its own under `themes/`, or the built-in one.
///
/// Failing to read it is a failure to open the project, as on the Go side: a
/// site whose theme is missing cannot draw a page, and answering as if it had no
/// theme would make every item's layout look invalid instead.
pub fn open(root: &Path, name: &str) -> Result<Manifest, String> {
    if name.is_empty() || name == BUILTIN {
        return parse(DEFAULT).map_err(|err| format!("built-in theme: {err}"));
    }
    if !valid_name(name) {
        return Err(format!(
            "{name:?} cannot name a theme, which is one directory under {DIR}/"
        ));
    }
    let file = root.join(DIR).join(name).join(MANIFEST);
    let text = std::fs::read_to_string(&file).map_err(|err| format!("{DIR}/{name}: {err}"))?;
    parse(&text).map_err(|err| format!("{DIR}/{name}: {err}"))
}

pub fn parse(text: &str) -> Result<Manifest, String> {
    serde_yaml::from_str(text).map_err(|err| err.to_string())
}

/// A theme's name is one directory, never a path.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_theme_is_the_one_kite_ships() {
        let theme = open(Path::new("."), "").expect("the built-in theme parses");
        assert_eq!(theme.name, "default");
        assert!(!theme.layouts.is_empty(), "it offers a layout to choose");
    }

    #[test]
    fn the_built_in_theme_declares_the_settings_it_draws_with() {
        let theme = open(Path::new("."), "").expect("the built-in theme parses");
        let look = theme.settings[0].clone();
        assert_eq!(look.key, "look");
        assert_eq!(look.kind, "section");
        assert_eq!(look.fields[0].key, "accent");
        assert_eq!(
            look.fields[0].default,
            Some(kite_site::config::Any::Str("#7d5c3c".to_owned())),
            "the accent a page is drawn with before anyone chooses one"
        );
        assert_eq!(theme.menus[0].name, "main");
        assert_eq!(theme.menus[0].levels(), 1, "0 depth means a row of links");
    }

    #[test]
    fn a_layout_is_offered_to_the_kinds_it_names_and_to_every_kind_when_it_names_none() {
        let one = Layout {
            types: vec!["page".to_owned()],
            ..Layout::default()
        };
        assert!(one.for_type("page"));
        assert!(!one.for_type("post"));
        assert!(Layout::default().for_type("post"), "no types means all");
    }

    #[test]
    fn a_theme_name_is_one_directory() {
        assert!(valid_name("paper"));
        assert!(valid_name("paper-2"));
        assert!(!valid_name("../etc"));
        assert!(!valid_name("Paper"));
        assert!(!valid_name(""));
    }

    #[test]
    fn the_theme_a_site_names_is_read_from_its_own_directory() {
        let root = std::env::temp_dir().join("kite-theme-test");
        let dir = root.join(DIR).join("paper");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST),
            "name: paper\nlayouts:\n  - name: wide\n    label: Wide\n",
        )
        .unwrap();
        let theme = open(&root, "paper").expect("reads");
        assert_eq!(theme.name, "paper");
        assert_eq!(theme.layouts[0].label, "Wide");
        assert!(
            open(&root, "missing").is_err(),
            "a theme that is named but absent is an error, not the default"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
