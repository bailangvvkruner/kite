//! A file with a byte order mark reads as the same file without one.
//!
//! Editors on Windows write one, and Go's YAML reader treats it as a signature
//! on the file rather than as part of the document. `serde_yaml` reads it as the
//! end of a document instead, so a file with two top level keys arrives as two
//! documents and is refused -- a project that builds under one implementation
//! and not the other. Every YAML file a project holds is checked here, because
//! they are all read by the same reader.

use std::path::Path;

const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// Writes `text` with a byte order mark in front of it, creating the folders it
/// names on the way.
fn write_with_bom(root: &Path, name: &str, text: &str) {
    let path = root.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("a folder to write into");
    }
    let mut bytes = BOM.to_vec();
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(&path, bytes).expect("a file to read back");
}

#[test]
fn a_config_with_a_byte_order_mark_is_the_same_config() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    write_with_bom(
        dir.path(),
        "kite.yaml",
        "site:\n  title: Marked\n  baseURL: https://example.com\nbuild:\n  pageSize: 3\n",
    );
    let config = kite_site::config::load(dir.path()).expect("a config Go reads too");
    assert_eq!(config.site.title, "Marked");
    assert_eq!(config.build.page_size, 3);
}

#[test]
fn a_front_matter_with_a_byte_order_mark_is_read() {
    // A mark before the opening `---` is the document's, not the front matter's
    // body: the file is an item with a title, not one without.
    let kind = kite_site::types::Kind {
        kind: "post".to_owned(),
        dir: "posts".to_owned(),
        layout: kite_site::types::Layout::Bundle,
        ..kite_site::types::Kind::default()
    };
    let mut bytes = BOM.to_vec();
    bytes.extend_from_slice(b"---\nid: 01J8KQ2P3R4S5T6V7W8X9YZ001\ntitle: Marked\n---\n\nbody\n");
    let item = kite_site::item::decode(
        &kind,
        "content/posts/marked",
        "content/posts/marked",
        &bytes,
    )
    .expect("an item");
    assert_eq!(item.title, "Marked");
    assert_eq!(item.id, "01J8KQ2P3R4S5T6V7W8X9YZ001");
}
