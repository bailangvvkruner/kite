//! Where an item's bytes live, and what its slug is made of.
//!
//! The rules are the ones a project's files are addressed by, so they are part
//! of the byte contract: a slug typed by hand, a bundle's directory, and the
//! index.md inside it all have to come out the same on both sides or a save
//! writes to a file the other implementation would never find.

use crate::scan::{BUNDLE_INDEX, CONTENT_DIR};
use crate::types::{Kind, Layout};

/// The only source extension recognized today.
const MARKDOWN_EXT: &str = ".md";

/// The slug an item takes when its title yields none.
pub const UNTITLED: &str = "untitled";

/// Turns a title into a URL fragment.
///
/// Letters and digits of any script are kept, so a CJK title yields a readable
/// slug rather than an empty one. Everything else collapses to a single dash,
/// and a dash never stands at either end.
pub fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_dash = true;
    for ch in text.trim().chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

/// Where a new item's bytes belong.
///
/// The bundle directory name is derived from the slug once, at creation time,
/// and then never changes: slug, path and URL are independent, so renaming a
/// slug must not move files.
pub fn locator_for(kind: &Kind, key: &str) -> String {
    let dir = format!("{CONTENT_DIR}/{}", kind.dir);
    match kind.layout {
        Layout::Bundle => format!("{dir}/{key}"),
        _ => format!("{dir}/{key}{MARKDOWN_EXT}"),
    }
}

/// The markdown file inside a locator, relative to the project root and slash
/// separated.
pub fn source_path(kind: &Kind, locator: &str) -> String {
    match is_bundle(kind, locator) {
        true => format!("{locator}/{BUNDLE_INDEX}"),
        false => locator.to_owned(),
    }
}

/// Whether a filename is a content source file.
pub fn is_markdown(name: &str) -> bool {
    name.as_bytes()
        .last_chunk::<3>()
        .is_some_and(|tail| tail.eq_ignore_ascii_case(MARKDOWN_EXT.as_bytes()))
}

/// Whether an item is kept as a bundle.
///
/// A type that keeps its items in bundles may still hold single files, as Hugo
/// sites write most posts, and a single file's locator is the file itself.
pub fn is_bundle(kind: &Kind, locator: &str) -> bool {
    kind.layout == Layout::Bundle && !is_markdown(locator)
}

/// The directory an item's own files live in, when it has one.
///
/// A single file has no folder, so the files an author drops on it go among
/// the site's own rather than beside the page -- which is why the answer here
/// is an option rather than an empty path.
pub fn media_dir(kind: &Kind, locator: &str) -> Option<String> {
    is_bundle(kind, locator).then(|| locator.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post() -> Kind {
        Kind {
            kind: "post".to_owned(),
            dir: "posts".to_owned(),
            layout: Layout::Bundle,
            ..Kind::default()
        }
    }

    fn page() -> Kind {
        Kind {
            kind: "page".to_owned(),
            dir: "pages".to_owned(),
            layout: Layout::Single,
            ..Kind::default()
        }
    }

    #[test]
    fn a_title_becomes_a_slug_the_way_a_url_wants_it() {
        for (title, slug) in [
            ("A new post", "a-new-post"),
            ("  Padded  ", "padded"),
            ("A very: odd #title", "a-very-odd-title"),
            ("Hello, World!", "hello-world"),
            ("", ""),
            ("   ", ""),
            ("---", ""),
            ("Two  spaces", "two-spaces"),
            ("MiXeD Case", "mixed-case"),
            ("Numbers 42", "numbers-42"),
            ("中文标题", "中文标题"),
            ("Ünïcode Àccents", "ünïcode-àccents"),
            ("a/b/c", "a-b-c"),
            ("dots.and.dashes", "dots-and-dashes"),
        ] {
            assert_eq!(slugify(title), slug, "{title}");
        }
    }

    #[test]
    fn a_bundle_lives_in_a_directory_and_a_single_file_is_one() {
        assert_eq!(locator_for(&post(), "a-post"), "content/posts/a-post");
        assert_eq!(
            source_path(&post(), "content/posts/a-post"),
            "content/posts/a-post/index.md"
        );
        assert_eq!(locator_for(&page(), "about"), "content/pages/about.md");
        assert_eq!(
            source_path(&page(), "content/pages/about.md"),
            "content/pages/about.md"
        );
    }

    #[test]
    fn a_bundle_type_may_still_hold_a_single_file() {
        // Hugo sites write most posts as one file, and the locator is the file.
        let locator = "content/posts/one-file.md";
        assert!(!is_bundle(&post(), locator));
        assert_eq!(source_path(&post(), locator), locator);
        assert_eq!(
            source_path(&post(), "content/posts/one.md/INDEX.MD"),
            "content/posts/one.md/INDEX.MD"
        );
    }

    #[test]
    fn markdown_is_recognized_by_its_extension_whatever_the_case() {
        for name in ["a.md", "a.MD", "a.Md", "探针b.md", "探针b.MD"] {
            assert!(is_markdown(name), "{name}");
        }
        for name in [
            "a.txt",
            "md",
            ".mdx",
            "a.md.bak",
            "",
            "content/posts/探针b",
            "content/posts/编辑探针",
            "中文1",
            "中文12",
        ] {
            assert!(!is_markdown(name), "{name}");
        }
    }
}
