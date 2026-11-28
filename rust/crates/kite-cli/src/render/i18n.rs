//! The words a page says that are not the author's.
//!
//! A theme carries its words in `i18n/<language>.yaml`, and a site may say any
//! of them its own way in its own `i18n/`. A value is read with `{{ count }}`
//! or `{{ year }}` in it, which is the one place a page interpolates text.

use std::collections::BTreeMap;
use std::path::Path;

/// Every word a theme or a site has a translation for.
#[derive(Default)]
pub struct Words {
    text: BTreeMap<String, String>,
}

impl Words {
    /// Reads the theme's words, then the site's, for one language.
    ///
    /// A site speaks its language first and English second, and so does the
    /// theme: a key the site does not translate keeps the theme's wording
    /// rather than disappearing.
    ///
    /// `find` answers a theme's file by the name it carries inside the theme,
    /// which is a list in the binary for the built-in theme and a directory for
    /// one a site installed. Which of those it is changes nothing here: what a
    /// word says is the theme's, not the packaging's.
    pub fn load(find: impl Fn(&str) -> Option<String>, root: &Path, language: &str) -> Self {
        let mut words = Words::default();
        let mut languages = vec![language.to_owned()];
        if let Some((prefix, _)) = language.split_once('-')
            && prefix != language
        {
            languages.push(prefix.to_owned());
        }
        languages.push("en".to_owned());

        // The theme's own files are the base, English first so that a language
        // pack is a translation rather than a replacement.
        for name in ["i18n/en", "i18n/en.yaml", "en", "en.yaml"] {
            if let Some(text) = find(name) {
                words.add(&text);
            }
        }
        for language in &languages {
            for name in [format!("i18n/{language}.yaml"), format!("{language}.yaml")] {
                if let Some(text) = find(&name) {
                    words.add(&text);
                }
            }
        }
        // Then the site's, which win.
        for language in &languages {
            let path = root.join("i18n").join(format!("{language}.yaml"));
            if let Ok(text) = std::fs::read_to_string(&path) {
                words.add(&text);
            }
        }
        words
    }

    fn add(&mut self, yaml: &str) {
        let Ok(value) = serde_yaml::from_str::<serde_yaml::Value>(kite_site::yaml::strip_bom(yaml))
        else {
            // A language pack that does not parse is a page in English rather
            // than a site that will not build.
            return;
        };
        flatten("", &value, &mut self.text);
    }

    /// Whether a key is translated, which is how a theme decides between its own
    /// wording and the site's title for a listing.
    pub fn has(&self, key: &str) -> bool {
        self.text.contains_key(key)
    }

    /// One word, as written.
    pub fn text(&self, key: &str) -> String {
        self.text.get(key).cloned().unwrap_or_default()
    }

    /// One word, with `count` in it, choosing the singular when there is one.
    pub fn count(&self, key: &str, count: i64) -> String {
        let plural = if count == 1 {
            format!("{key}.one")
        } else {
            format!("{key}.other")
        };
        let text = self
            .text
            .get(&plural)
            .or_else(|| self.text.get(key))
            .cloned()
            .unwrap_or_default();
        fill(&text, count, None)
    }

    /// A word with a year in it, as a listing's heading says one.
    pub fn year(&self, key: &str, year: i64) -> String {
        let text = self.text.get(key).cloned().unwrap_or_default();
        fill(&text, year, Some(year))
    }
}

/// Puts the numbers into a word.
///
/// A value is a sentence, not a template: the only fields it may name are the
/// count and the year, so they are replaced and everything else is left alone,
/// `{{` and all.
fn fill(text: &str, count: i64, year: Option<i64>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };
        out.push_str(&rest[..start]);
        let field = after[..end].trim().trim_start_matches('.');
        match field.to_ascii_lowercase().as_str() {
            "count" => out.push_str(&count.to_string()),
            "year" => match year {
                Some(year) => out.push_str(&year.to_string()),
                None => out.push_str(&count.to_string()),
            },
            other => {
                out.push_str("{{");
                out.push_str(other);
                out.push_str("}}");
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Every leaf of a nested mapping, at the path its keys spell.
fn flatten(prefix: &str, value: &serde_yaml::Value, out: &mut BTreeMap<String, String>) {
    match value {
        serde_yaml::Value::Mapping(map) => {
            for (key, value) in map {
                let Some(key) = key.as_str() else {
                    continue;
                };
                let path = if prefix.is_empty() {
                    key.to_owned()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&path, value, out);
            }
        }
        serde_yaml::Value::String(text) => {
            out.insert(prefix.to_owned(), text.clone());
        }
        serde_yaml::Value::Number(number) => {
            out.insert(prefix.to_owned(), number.to_string());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Words {
        let mut words = Words::default();
        words.add(
            "home: Home\n\
             words:\n  one: \"{{ .Count }} word\"\n  other: \"{{ count }} words\"\n\
             year: \"{{ year }}\"\n\
             filed:\n  before: \"Filed under \"\n  after: \"\"\n",
        );
        words
    }

    #[test]
    fn a_word_is_read_at_the_path_its_keys_spell() {
        let words = words();
        assert_eq!(words.text("home"), "Home");
        assert_eq!(words.text("filed.before"), "Filed under ");
        assert!(!words.has("filed.middle"));
    }

    #[test]
    fn a_count_picks_the_singular_only_once() {
        let words = words();
        assert_eq!(words.count("words", 1), "1 word");
        assert_eq!(words.count("words", 0), "0 words");
        assert_eq!(words.count("words", 2), "2 words");
    }

    #[test]
    fn a_year_fills_the_field_it_names() {
        assert_eq!(words().year("year", 2026), "2026");
    }

    #[test]
    fn a_field_that_is_not_a_number_is_left_as_written() {
        let mut words = Words::default();
        words.add("greeting: \"hello {{ name }}\"\n");
        assert_eq!(words.text("greeting"), "hello {{ name }}");
    }
}
