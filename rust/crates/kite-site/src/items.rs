//! The items dump: one project's content tree, as text.
//!
//! Every question the dump answers is a question the renderer, the admin and
//! the index all ask separately later: which files are items, what an item is
//! called, where it lives, what its front matter said, and which bytes it is.
//! Fixing the answers here means the endpoint work downstream is only plumbing.
//!
//! Lines are sorted, one `path token` per line, so that a difference lands on
//! the line that explains it rather than on the whole file.

use std::path::Path;

use serde_yaml::Value;

use crate::config::Config;
use crate::dump::quoted;
use crate::item::Item;
use crate::scan;
use crate::types;

/// The first line of every dump, so that a file of this shape says what it is.
pub const HEADER: &str = "kite-site-items v1";

/// Reads a project and renders its items.
pub fn render(root: &Path, config: &Config) -> Result<String, crate::config::ConfigError> {
    let kinds = types::kinds(config)?;
    let (entries, problems) = scan::scan(root, &kinds);

    let mut lines = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        item_lines(&mut lines, &format!("items[{i}]"), &entry.item);
    }
    for (i, problem) in problems.iter().enumerate() {
        // The reason is each side's own prose; that the file could not be read
        // is the part both sides can agree on.
        lines.push((
            format!("problems[{i}].path"),
            format!("s{}", quoted(&problem.path)),
        ));
    }
    lines.sort();

    let mut out = String::with_capacity(
        64 + lines
            .iter()
            .map(|(p, t)| p.len() + t.len() + 2)
            .sum::<usize>(),
    );
    out.push_str(HEADER);
    out.push('\n');
    for (path, token) in lines {
        out.push_str(&path);
        out.push(' ');
        out.push_str(&token);
        out.push('\n');
    }
    Ok(out)
}

fn item_lines(lines: &mut Vec<(String, String)>, at: &str, item: &Item) {
    let mut out: Vec<(String, String)> =
        Vec::with_capacity(24 + item.meta.len() * 2 + item.aliases.len());
    let mut put = |path: String, token: String| out.push((path, token));

    put(format!("{at}.path"), format!("s{}", quoted(&item.path)));
    put(
        format!("{at}.locator"),
        format!("s{}", quoted(&item.locator)),
    );
    put(format!("{at}.kind"), format!("s{}", quoted(&item.kind)));
    put(format!("{at}.id"), format!("s{}", quoted(&item.id)));
    put(format!("{at}.slug"), format!("s{}", quoted(&item.slug)));
    put(format!("{at}.title"), format!("s{}", quoted(&item.title)));
    put(format!("{at}.status"), format!("s{}", quoted(&item.status)));
    put(format!("{at}.locale"), format!("s{}", quoted(&item.locale)));
    put(
        format!("{at}.revision"),
        format!("s{}", quoted(&item.revision)),
    );
    put(format!("{at}.body_len"), format!("i{}", item.body.len()));
    put(format!("{at}.created_at"), format!("i{}", item.created_at));
    put(format!("{at}.updated_at"), format!("i{}", item.updated_at));
    put(format!("{at}.published_at"), time_token(item.published_at));
    put(format!("{at}.deleted_at"), time_token(item.deleted_at));

    put(format!("{at}.aliases"), format!("i{}", item.aliases.len()));
    for (i, alias) in item.aliases.iter().enumerate() {
        put(format!("{at}.aliases[{i}]"), format!("s{}", quoted(alias)));
    }

    put(
        format!("{at}.taxonomies"),
        format!("i{}", item.taxonomies.len()),
    );
    for (i, (name, terms)) in item.taxonomies.iter().enumerate() {
        put(
            format!("{at}.taxonomies[{i}].name"),
            format!("s{}", quoted(name)),
        );
        put(
            format!("{at}.taxonomies[{i}].terms"),
            format!("i{}", terms.len()),
        );
        for (j, term) in terms.iter().enumerate() {
            put(
                format!("{at}.taxonomies[{i}].terms[{j}]"),
                format!("s{}", quoted(term)),
            );
        }
    }

    put(format!("{at}.meta"), format!("i{}", item.meta.len()));
    for (i, (key, value)) in item.meta.iter().enumerate() {
        put(format!("{at}.meta[{i}].key"), format!("s{}", quoted(key)));
        put(format!("{at}.meta[{i}].value"), value_token(value));
    }

    drop(put);
    lines.extend(out);
}

fn time_token(seconds: Option<i64>) -> String {
    match seconds {
        Some(seconds) => format!("i{seconds}"),
        None => "~".to_owned(),
    }
}

/// A value in one token, so that a meta value spanning several lines or several
/// levels stays on the line that names it.
///
/// A mapping prints its keys sorted: two mappings with the same entries are the
/// same mapping, and the order a YAML file happened to write them in is the
/// file's business, not the item's.
pub fn value_token(value: &Value) -> String {
    match value {
        Value::Null => "~".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => format!("i{i}"),
            (None, Some(_)) => "f*".to_owned(),
            _ => format!("n{}", n),
        },
        Value::String(s) => format!("s{}", quoted(s)),
        Value::Sequence(items) => {
            let inner: Vec<String> = items.iter().map(value_token).collect();
            format!("q[{}]", inner.join(","))
        }
        Value::Mapping(map) => {
            let mut entries: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}={}", value_token(k), value_token(v)))
                .collect();
            entries.sort();
            format!("m{{{}}}", entries.join(","))
        }
        Value::Tagged(tagged) => format!(
            "t!{}={}",
            quoted(&tagged.tag.to_string()),
            value_token(&tagged.value)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn render_of(files: &[(&str, &str)]) -> String {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("kite-site-items-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, text) in files {
            let full = root.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }
        let config: Config = serde_yaml::from_str("site:\n  title: T\n").expect("parses");
        let text = render(&root, &config).expect("renders");
        let _ = fs::remove_dir_all(root);
        text
    }

    #[test]
    fn the_dump_says_what_it_is_and_its_lines_are_sorted() {
        let text = render_of(&[("content/posts/a/index.md", "---\nid: a\n---\n")]);
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(HEADER));
        let paths: Vec<&str> = lines.map(|l| l.split(' ').next().unwrap()).collect();
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted);
    }

    #[test]
    fn an_item_says_who_it_is_and_where_it_lives() {
        let text = render_of(&[(
            "content/posts/hello/index.md",
            "---\nid: p1\ntitle: Hello\n---\nBody\n",
        )]);
        assert!(text.contains(r#"items[0].id s"p1""#), "{text}");
        assert!(
            text.contains(r#"items[0].locator s"content/posts/hello""#),
            "{text}"
        );
        assert!(text.contains(r#"items[0].title s"Hello""#), "{text}");
        assert!(text.contains("items[0].body_len i4"), "{text}");
    }

    #[test]
    fn a_file_that_will_not_be_read_is_named_without_its_wording() {
        let text = render_of(&[("content/posts/a/index.md", "---\nid: a\n")]);
        assert!(
            text.contains(r#"problems[0].path s"content/posts/a/index.md""#),
            "{text}"
        );
        assert!(
            !text.contains("delimiter"),
            "the reason is each side's own prose: {text}"
        );
    }

    #[test]
    fn a_meta_value_is_one_token_whatever_its_shape() {
        let text = render_of(&[(
            "content/posts/a/index.md",
            "---\nid: a\ncover: /a.png\npinned: true\nweight: 3\nparams: {b: 1, a: 2}\nlist: [x, 2]\n---\n",
        )]);
        assert!(text.contains(r#"items[0].meta[0].key s"cover""#), "{text}");
        assert!(
            text.contains(r#"items[0].meta[0].value s"/a.png""#),
            "{text}"
        );
        assert!(
            text.contains(r#"items[0].meta[1].value q[s"x",i2]"#),
            "{text}"
        );
        assert!(
            text.contains(r#"items[0].meta[2].value m{s"a"=i2,s"b"=i1}"#),
            "{text}"
        );
        assert!(text.contains(r#"items[0].meta[3].value true"#), "{text}");
        assert!(text.contains(r#"items[0].meta[4].value i3"#), "{text}");
    }
}
