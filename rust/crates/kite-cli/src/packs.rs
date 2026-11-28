//! The words a package says about itself in a language.
//!
//! A theme or a plugin keeps one file per language under `i18n/`, named after
//! the language: `en.yaml`, `zh-CN.yaml`. Each file is a tree whose shape
//! follows the descriptor's, so what the studio shows for a theme's accent
//! colour is three levels deep in the file:
//!
//! ```yaml
//! theme:
//!   settings:
//!     accent:
//!       label: 强调色
//! ```
//!
//! and one dotted key here: `theme.settings.accent.label`. The flattening is
//! the whole of the translation: a key a pack does not have stays as the
//! manifest wrote it, which is what keeps a half-translated theme readable
//! rather than blank.
//!
//! What this is *not*: the words a page is drawn with. Those are read by
//! [`crate::render::i18n`], which layers a language over English for templates;
//! a pack is asked about one language at a time and answers with that pack or
//! with nothing, because the studio is answering a request that named one
//! language.

use std::collections::BTreeMap;
use std::path::Path;

use kite_site::schema::{Choice, Schema, field_type};

/// Where a package keeps the languages it speaks.
pub const DIR: &str = "i18n";

/// One language's words, by the dotted keys the descriptor spells.
pub type Words = BTreeMap<String, String>;

/// Every language a package speaks, by lowercased name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Packs(BTreeMap<String, Words>);

impl Packs {
    /// The words for a language, or nothing when the package speaks none close
    /// to it.
    ///
    /// The order is the Go side's: the language itself, then the language
    /// without its region as `zh` for `zh-CN`, then any other pack for that
    /// language, taken in name order so that two answers to the same request
    /// cannot differ. A package that speaks nothing says so by having no words,
    /// which is the truth rather than a fallback nobody wrote.
    pub fn pick(&self, language: &str) -> Option<&Words> {
        if self.0.is_empty() || language.is_empty() {
            return None;
        }
        let language = language.to_lowercase().replace('_', "-");
        if let Some(words) = self.0.get(&language) {
            return Some(words);
        }
        let base = language.split('-').next().unwrap_or_default();
        if let Some(words) = self.0.get(base) {
            return Some(words);
        }
        // A `BTreeMap` is walked in name order, which is the order the Go side
        // sorts the pack names into for this same search.
        let region = format!("{base}-");
        self.0
            .iter()
            .find(|(name, _)| name.starts_with(&region))
            .map(|(_, words)| words)
    }
}

/// Reads the packs under a package's directory: `<dir>/i18n/*.yaml`.
///
/// A package that keeps no `i18n/` speaks one language: the one its descriptor
/// is written in. That is not an error, so a directory that is not there is
/// answered as no packs at all.
pub fn load(dir: &Path, owner: &str) -> Result<Packs, String> {
    let entries = match std::fs::read_dir(dir.join(DIR)) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Packs::default()),
        Err(err) => return Err(format!("{owner}: {DIR}: {err}")),
    };
    // The Go side's `fs.ReadDir` answers in name order, and the order decides
    // which pack an unlisted region falls back to.
    let mut files: Vec<std::path::PathBuf> = entries.flatten().map(|one| one.path()).collect();
    files.sort();

    let mut packs = Packs::default();
    for file in files {
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        // A folder where a pack would be is a name Go's `path.Ext` gives no
        // extension, which is skipped as not a pack at all.
        if !file.is_file() {
            continue;
        }
        let Some((language, ext)) = name.rsplit_once('.') else {
            continue;
        };
        if ext != "yaml" && ext != "yml" {
            continue;
        }
        let where_ = format!("{DIR}/{name}");
        if !named_after_a_language(language) {
            return Err(format!(
                "{owner}: {where_} is not named after a language, as zh-CN.yaml is"
            ));
        }
        let text =
            std::fs::read_to_string(&file).map_err(|err| format!("{owner}: {where_}: {err}"))?;
        let (language, words) = read_one(name, &text, owner, &where_)?;
        packs.0.insert(language, words);
    }
    Ok(packs)
}

/// Reads the packs a package's files hold, the way [`load`] reads them from a
/// directory: `i18n/*.yaml`, in name order.
///
/// A package that has not been written yet is read this way before it is: the
/// studio cannot describe a plugin whose words it cannot read, and finding that
/// out after its files are on disk would leave a plugin that cannot be turned
/// on inside a site that already has it.
pub fn check(files: &BTreeMap<String, Vec<u8>>, owner: &str) -> Result<Packs, String> {
    let mut packs = Packs::default();
    // `BTreeMap`'s own order is by name, which is the order Go's `fs.ReadDir`
    // answers in and the order the fallback of an unlisted region depends on.
    for (name, data) in files {
        let Some(file) = name.strip_prefix(&format!("{DIR}/")) else {
            continue;
        };
        if file.contains('/') {
            continue;
        }
        let Some((language, ext)) = file.rsplit_once('.') else {
            continue;
        };
        if ext != "yaml" && ext != "yml" {
            continue;
        }
        let where_ = format!("{DIR}/{file}");
        if !named_after_a_language(language) {
            return Err(format!(
                "{owner}: {where_} is not named after a language, as zh-CN.yaml is"
            ));
        }
        let text = std::str::from_utf8(data).map_err(|err| format!("{owner}: {where_}: {err}"))?;
        let (language, words) = read_one(file, text, owner, &where_)?;
        packs.0.insert(language, words);
    }
    Ok(packs)
}

/// One pack, from its file name and its bytes: the language it speaks, and the
/// words it says in it.
fn read_one(name: &str, text: &str, owner: &str, where_: &str) -> Result<(String, Words), String> {
    let Some((language, _)) = name.rsplit_once('.') else {
        return Err(format!(
            "{owner}: {where_} is not named after a language, as zh-CN.yaml is"
        ));
    };
    Ok((language.to_lowercase(), parse(text, owner, where_)?))
}

/// The words a theme in the binary speaks: its files, read from the bytes
/// `build.rs` compiled in.
///
/// The built-in theme is a directory like any other, so the reader is the same
/// one: a pack that only worked for a theme on disk would be a studio that could
/// not translate its own default.
pub fn builtin(files: &[(&str, &str)]) -> Packs {
    let mut packs = Packs::default();
    for (name, text) in files {
        // Both a directory's `i18n/en.yaml` and the built-in theme's `en.yaml`
        // are the same file seen from two places.
        let name = name.rsplit('/').next().unwrap_or(name);
        let Some((language, ext)) = name.rsplit_once('.') else {
            continue;
        };
        if (ext != "yaml" && ext != "yml") || !named_after_a_language(language) {
            continue;
        }
        let Ok(words) = parse(text, "the built-in theme", name) else {
            continue;
        };
        packs.0.insert(language.to_lowercase(), words);
    }
    packs
}

/// Reads one pack into dotted keys.
fn parse(text: &str, owner: &str, where_: &str) -> Result<Words, String> {
    let tree: serde_yaml::Value = serde_yaml::from_str(kite_site::yaml::strip_bom(text))
        .map_err(|err| format!("{owner}: {where_}: {err}"))?;
    let mut words = Words::new();
    flatten("", &tree, &mut words);
    Ok(words)
}

/// Turns a tree of keys into the dotted ones a schema is looked up by.
///
/// Only what can be said is kept: a list is not a word, and a key that is not a
/// string cannot be one either.
fn flatten(prefix: &str, tree: &serde_yaml::Value, into: &mut Words) {
    let Some(map) = tree.as_mapping() else {
        return;
    };
    for (key, value) in map {
        let Some(key) = key.as_str() else {
            continue;
        };
        let path = format!("{prefix}{key}");
        match value {
            serde_yaml::Value::Mapping(_) => flatten(&format!("{path}."), value, into),
            serde_yaml::Value::String(text) => {
                into.insert(path, text.clone());
            }
            // A number or a flag is a word too, written the way Go writes it:
            // `1` rather than `1.0`, so a pack cannot change a number's spelling.
            serde_yaml::Value::Number(number) => {
                let text = match number.as_i64() {
                    Some(whole) => whole.to_string(),
                    None => number.to_string(),
                };
                into.insert(path, text);
            }
            serde_yaml::Value::Bool(flag) => {
                into.insert(path, flag.to_string());
            }
            _ => {}
        }
    }
}

/// A language name is one such as `zh-CN`: letters, then optional regions.
fn named_after_a_language(language: &str) -> bool {
    let mut parts = language.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&first.len()) || !first.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|part| {
        (2..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Looks a key up in a pack, keeping the manifest's own words when the pack does
/// not have it or has it empty.
pub fn say<'a>(words: Option<&'a Words>, key: &str, fallback: &'a str) -> &'a str {
    words
        .and_then(|words| words.get(key))
        .filter(|word| !word.is_empty())
        .map(String::as_str)
        .unwrap_or(fallback)
}

/// Says a settings schema in the words of a pack: the label, help, placeholder
/// and option labels of each field under `prefix`.
///
/// A section is a heading rather than a level of the tree, so its fields keep
/// the prefix they were given; a group or a repeat is a level, so its fields
/// are looked up under `fields`. That is the shape a pack writes, and getting
/// it wrong would translate a heading but not the field under it.
pub fn schema(fields: &Schema, prefix: &str, words: Option<&Words>) -> Schema {
    fields
        .iter()
        .map(|field| {
            let mut one = field.clone();
            // The key a pack writes for a field is the path to it and then what
            // is said about it: `theme.settings.look.accent.label`. A group or a
            // repeat adds `fields.` to the path, so the field inside one is
            // named under the key it has there.
            let key = format!("{prefix}{}.", field.key);
            one.label = say(words, &format!("{key}label"), &field.label).to_owned();
            one.help = say(words, &format!("{key}help"), &field.help).to_owned();
            one.placeholder =
                say(words, &format!("{key}placeholder"), &field.placeholder).to_owned();
            if !field.options.is_empty() {
                one.options = field
                    .options
                    .iter()
                    .map(|option| Choice {
                        value: option.value.clone(),
                        label: say(
                            words,
                            &format!("{key}options.{}", option.value),
                            &option.label,
                        )
                        .to_owned(),
                    })
                    .collect();
            }
            one.fields = match field.kind.as_str() {
                field_type::SECTION => schema(&field.fields, prefix, words),
                field_type::GROUP | field_type::REPEAT => {
                    schema(&field.fields, &format!("{key}fields."), words)
                }
                _ => field.fields.clone(),
            };
            one
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kite_site::schema;
    use kite_site::schema::field_type::{REPEAT, SECTION};

    fn words(text: &str) -> Words {
        parse(text, "theme paper", "i18n/en.yaml").expect("a pack parses")
    }

    #[test]
    fn a_pack_is_read_as_dotted_keys() {
        let one = words("theme:\n  title: Paper\n  settings:\n    accent:\n      label: Colour\n");
        assert_eq!(one["theme.title"], "Paper");
        assert_eq!(one["theme.settings.accent.label"], "Colour");
    }

    #[test]
    fn a_number_is_a_word_written_the_way_go_writes_it() {
        let one = words("theme:\n  columns: 2\n  ratio: 1.5\n  dark: true\n");
        assert_eq!(one["theme.columns"], "2");
        assert_eq!(one["theme.ratio"], "1.5");
        assert_eq!(one["theme.dark"], "true");
    }

    #[test]
    fn a_pack_that_names_no_language_is_refused() {
        assert!(named_after_a_language("en"));
        assert!(named_after_a_language("zh-CN"));
        assert!(named_after_a_language("pt-BR-old"));
        assert!(!named_after_a_language("english"));
        assert!(!named_after_a_language("e"));
        assert!(!named_after_a_language("zh-"));
        assert!(!named_after_a_language("zh-CN-"));
    }

    #[test]
    fn the_language_is_chosen_the_way_the_go_side_chooses_it() {
        let mut packs = Packs::default();
        for language in ["en", "zh", "zh-hk", "zh-tw"] {
            let mut words = Words::new();
            words.insert("pack".to_owned(), language.to_owned());
            packs.0.insert(language.to_owned(), words);
        }
        // The name of the pack that answered, so that the order is visible.
        let answered = |language: &str| packs.pick(language).map(|words| words["pack"].as_str());
        assert_eq!(answered("zh-tw"), Some("zh-tw"), "the region itself");
        assert_eq!(answered("zh-TW"), Some("zh-tw"), "case does not matter");
        assert_eq!(
            answered("zh-CN"),
            Some("zh"),
            "a region with no pack of its own"
        );
        assert_eq!(answered("zh"), Some("zh"));
        assert_eq!(answered("en-GB"), Some("en"));
        assert_eq!(answered("fr"), None, "a language no pack speaks");
        assert_eq!(answered(""), None);
    }

    #[test]
    fn an_empty_word_falls_back_to_the_manifest() {
        let one = words("theme:\n  title: Paper\n  description: \"\"\n");
        assert_eq!(say(Some(&one), "theme.title", "Title"), "Paper");
        assert_eq!(
            say(Some(&one), "theme.description", "Written by hand"),
            "Written by hand",
            "an empty translation is a missing one"
        );
        assert_eq!(say(None, "theme.title", "Title"), "Title");
    }

    #[test]
    fn a_section_keeps_the_prefix_and_a_group_lengthens_it() {
        let fields = vec![
            schema::Field {
                key: "look".to_owned(),
                kind: SECTION.to_owned(),
                label: "Look".to_owned(),
                fields: vec![schema::Field {
                    key: "accent".to_owned(),
                    label: "Accent".to_owned(),
                    ..schema::Field::default()
                }],
                ..schema::Field::default()
            },
            schema::Field {
                key: "nav".to_owned(),
                kind: REPEAT.to_owned(),
                label: "Links".to_owned(),
                fields: vec![schema::Field {
                    key: "label".to_owned(),
                    label: "Label".to_owned(),
                    ..schema::Field::default()
                }],
                ..schema::Field::default()
            },
        ];
        let one = words(
            "theme:\n  settings:\n    look:\n      label: Look\n    accent:\n      label: Colour\n    nav:\n      label: Links\n      fields:\n        label:\n            label: Text\n",
        );
        let said = schema(&fields, "theme.settings.", Some(&one));
        assert_eq!(said[0].label, "Look");
        assert_eq!(
            said[0].fields[0].label, "Colour",
            "a section is a heading, not a level"
        );
        assert_eq!(said[1].fields[0].label, "Text");
    }
}
