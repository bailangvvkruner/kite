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
//! A theme may say its labels in the site's language through `i18n/`, which is
//! [`crate::packs`]: [`Manifest::localized`] answers the descriptor in one
//! language, and a key the pack does not have stays as the descriptor wrote it.
//! That is for the API and not for the renderer: a page is drawn with the word
//! pack of [`crate::render::i18n`], which layers a language over English.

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

/// Who made a theme.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Author {
    pub name: String,
    pub url: String,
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
    pub author: Author,
    pub license: String,
    pub tags: Vec<String>,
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

    /// The descriptor in one language, from the theme's pack for it: the title
    /// and description, the label, help, placeholder and option labels of each
    /// setting, and the label and description of each layout and menu.
    ///
    /// A theme that speaks no such language answers as it wrote itself, which is
    /// the point of a pack rather than a gap in it; an empty pack is the same as
    /// none at all.
    pub fn localized(&self, words: Option<&crate::packs::Words>) -> Manifest {
        if words.is_none_or(crate::packs::Words::is_empty) {
            return self.clone();
        }
        let mut one = self.clone();
        one.title = crate::packs::say(words, "theme.title", &self.title).to_owned();
        one.description =
            crate::packs::say(words, "theme.description", &self.description).to_owned();
        one.settings = crate::packs::schema(&self.settings, "theme.settings.", words);
        one.layouts = self
            .layouts
            .iter()
            .map(|layout| {
                let key = format!("theme.layouts.{}.", layout.name);
                Layout {
                    label: crate::packs::say(words, &format!("{key}label"), &layout.label)
                        .to_owned(),
                    description: crate::packs::say(
                        words,
                        &format!("{key}description"),
                        &layout.description,
                    )
                    .to_owned(),
                    ..layout.clone()
                }
            })
            .collect();
        one.menus = self
            .menus
            .iter()
            .map(|menu| {
                let key = format!("theme.menus.{}.", menu.name);
                Menu {
                    label: crate::packs::say(words, &format!("{key}label"), &menu.label).to_owned(),
                    description: crate::packs::say(
                        words,
                        &format!("{key}description"),
                        &menu.description,
                    )
                    .to_owned(),
                    ..menu.clone()
                }
            })
            .collect();
        one
    }
}

/// The picture the theme built into Kite ships.
///
/// It is the file beside the descriptor in the repository, not a copy of it: a
/// theme's templates are written twice because the two draw with different
/// engines, and a picture is not written at all.
pub const BUILTIN_SCREENSHOT: &[u8] = include_bytes!("../../../../themes/default/screenshot.webp");

/// The name that picture has, as the built-in theme's descriptor gives it.
pub const BUILTIN_SCREENSHOT_NAME: &str = "screenshot.webp";

/// Where a theme's picture of itself is, when it has one.
///
/// `dir` is the theme's own directory, or `None` for the theme built into Kite,
/// whose files are in the binary rather than on disk. The names are the ones the
/// Go side looks for: what the descriptor names, and otherwise the four names a
/// picture of a theme usually has.
pub fn screenshot_path(dir: Option<&Path>, manifest: &Manifest) -> Option<String> {
    let candidates: Vec<String> = match manifest.screenshot.is_empty() {
        true => [
            "screenshot.png",
            "screenshot.jpg",
            "screenshot.jpeg",
            "screenshot.webp",
        ]
        .iter()
        .map(|name| (*name).to_owned())
        .collect(),
        false => vec![clean(&manifest.screenshot)],
    };
    for name in candidates {
        if !valid_path(&name) {
            continue;
        }
        let there = match dir {
            Some(dir) => std::fs::metadata(dir.join(&name))
                .map(|meta| !meta.is_dir())
                .unwrap_or(false),
            // The built-in theme's templates are the ones `build.rs` compiled
            // in, which is also the list a page is drawn from: a picture it did
            // not carry is one this build cannot serve. Its screenshot is the
            // one file it keeps beside the descriptor instead of in that list.
            None => {
                name == BUILTIN_SCREENSHOT_NAME
                    || crate::render::theme::FILES
                        .iter()
                        .any(|(file, _)| *file == name)
            }
        };
        if there {
            return Some(name);
        }
    }
    None
}

/// A path inside a theme, as `path.Clean` writes one: no `.` steps, no doubled
/// separators, and no trailing one.
fn clean(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out.join("/")
}

/// A name a theme can hold: one path inside it, never one that steps out.
fn valid_path(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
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
    serde_yaml::from_str(kite_site::yaml::strip_bom(text)).map_err(|err| err.to_string())
}

/// The apiVersion this build implements.
pub const API_VERSION: &str = "kite/v1";

/// Checks a descriptor before anything is drawn with it.
///
/// The order and the wording are the Go side's, because these sentences are what
/// a person reads in `theme list` and in the studio when a theme they installed
/// does not load. A theme that half lives is worse than one that says which line
/// is wrong.
pub fn validate(manifest: &Manifest) -> Result<(), String> {
    let name = manifest.name.as_str();
    if name.is_empty() {
        return Err(format!("theme: name is required in {MANIFEST}"));
    }
    if manifest.api_version.is_empty() {
        return Err(format!(
            "theme {name}: apiVersion is required in {MANIFEST}"
        ));
    }
    if manifest.api_version != API_VERSION {
        return Err(format!(
            "theme {name} declares apiVersion {:?}, this build implements {API_VERSION:?}",
            manifest.api_version
        ));
    }
    kite_site::schema::validate(&manifest.settings)
        .map_err(|err| format!("theme {name}: {err}"))?;
    valid_pagination(&manifest.pagination)
        .map_err(|err| format!("theme {name}: pagination: {err}"))?;

    let mut seen: Vec<&str> = Vec::new();
    for layout in &manifest.layouts {
        if !valid_layout_name(&layout.name) {
            return Err(format!(
                "theme {name}: layout name {:?} must be lowercase letters, digits, - or _",
                layout.name
            ));
        }
        if seen.contains(&layout.name.as_str()) {
            return Err(format!(
                "theme {name}: layout {:?} is declared twice",
                layout.name
            ));
        }
        seen.push(&layout.name);
    }

    let mut menus: Vec<&str> = Vec::new();
    for menu in &manifest.menus {
        if !kite_site::config::valid_menu_name(&menu.name) {
            return Err(format!(
                "theme {name}: menu name {:?} must be lowercase letters, digits and _, starting with a letter",
                menu.name
            ));
        }
        if menus.contains(&menu.name.as_str()) {
            return Err(format!(
                "theme {name}: menu {:?} is declared twice",
                menu.name
            ));
        }
        if !(0..=kite_site::config::MAX_MENU_DEPTH as i64).contains(&menu.depth) {
            return Err(format!(
                "theme {name}: menu {}: depth is 1 to {}",
                menu.name,
                kite_site::config::MAX_MENU_DEPTH
            ));
        }
        menus.push(&menu.name);
    }
    Ok(())
}

/// A layout's name is spelled into front matter, so it is one lowercase word.
fn valid_layout_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b) if b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The listings a page size may be given for, and the sizes that mean something.
fn valid_pagination(sizes: &std::collections::BTreeMap<String, i64>) -> Result<(), String> {
    for (kind, size) in sizes {
        if !["home", "list", "term"].contains(&kind.as_str()) {
            return Err(format!(
                "{kind:?} is not a kind of listing (want home, list or term)"
            ));
        }
        if *size < 0 {
            return Err(format!(
                "{kind}: {size} is not a page size (want 0 for all on one page, or more)"
            ));
        }
    }
    Ok(())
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

    #[test]
    fn a_manifest_with_a_byte_order_mark_is_read() {
        // A descriptor written by an editor on Windows reaches this as a mark
        // before the first key, and Go's reader drops it rather than ending the
        // document there.
        let root = std::env::temp_dir().join("kite-theme-bom-test");
        let dir = root.join(DIR).join("paper");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST),
            "\u{feff}name: paper\nversion: 1.0.0\napiVersion: kite/v1\n",
        )
        .unwrap();
        let theme = open(&root, "paper").expect("reads");
        assert_eq!(theme.name, "paper");
        std::fs::remove_dir_all(&root).ok();
    }
}
