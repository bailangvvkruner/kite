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

use std::path::Path;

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
    pub layouts: Vec<Layout>,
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

fn parse(text: &str) -> Result<Manifest, String> {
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
