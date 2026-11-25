//! The two kinds of thing a site installs from an index: a theme or a plugin.
//!
//! They are the same idea twice — a directory under the project root, a
//! descriptor in it, a contract version, and a grant that says what a plugin may
//! do — so they are one enum here rather than a string parsed again at every
//! call site. A `"them"` typo becomes a compile error instead of a package the
//! index never lists.

/// A theme or a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Kind {
    #[default]
    Theme,
    Plugin,
}

impl Kind {
    /// The kind a path or a field names, if it names one.
    pub fn of(text: &str) -> Option<Self> {
        match text {
            "theme" => Some(Kind::Theme),
            "plugin" => Some(Kind::Plugin),
            _ => None,
        }
    }

    /// How the API and the index write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Theme => "theme",
            Kind::Plugin => "plugin",
        }
    }

    /// The directory it is installed in, relative to the project root.
    pub fn dir(self) -> &'static str {
        match self {
            Kind::Theme => crate::theme::DIR,
            Kind::Plugin => crate::plugin::DIR,
        }
    }

    /// The descriptor inside it.
    pub fn manifest(self) -> &'static str {
        match self {
            Kind::Theme => crate::theme::MANIFEST,
            Kind::Plugin => crate::plugin::MANIFEST,
        }
    }

    /// The contract a release of this kind is written to.
    pub fn api_version(self) -> &'static str {
        match self {
            Kind::Theme => kite_core::THEME_API,
            Kind::Plugin => crate::plugin::API_VERSION,
        }
    }
}

/// A theme's name is a directory under `themes/`: letters, digits, dots, `-` and
/// `_`, and never a path.
pub fn valid_theme_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
}

/// A plugin's id is lowercase words joined by `-`, as the Go side's
/// `config.ValidPluginID` has it.
pub fn valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_name_is_one_directory_and_a_plugin_id_is_lowercase_words() {
        assert!(valid_theme_name("Paper"));
        assert!(valid_theme_name("paper.2"));
        assert!(!valid_theme_name("../etc"));
        assert!(!valid_theme_name(".hidden"));
        assert!(valid_plugin_id("search"));
        assert!(valid_plugin_id("giscus-comments"));
        assert!(!valid_plugin_id("Giscus"));
        assert!(!valid_plugin_id("giscus--comments"));
        assert!(!valid_plugin_id("-giscus"));
        assert!(!valid_plugin_id(""));
    }

    #[test]
    fn a_kind_is_the_two_strings_an_index_uses() {
        assert_eq!(Kind::of("theme"), Some(Kind::Theme));
        assert_eq!(Kind::of("plugin"), Some(Kind::Plugin));
        assert_eq!(Kind::of("them"), None);
        assert_eq!(Kind::Theme.as_str(), "theme");
        assert_eq!(Kind::Plugin.dir(), "plugins");
        assert_eq!(Kind::Theme.manifest(), "theme.yaml");
    }
}
