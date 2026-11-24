//! The shape of `kite version`, held still.
//!
//! These assertions restate the Go side's output on purpose. They are the
//! cheapest place to notice that a stamp, a constant or a field name moved, and
//! they run without a Go toolchain or a sibling checkout.

use std::process::Command;

use kite_core as b;

fn kite(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_kite"))
        .args(args)
        .output()
        .expect("the test binary can run itself");
    assert!(
        out.status.success(),
        "kite {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("output is utf-8")
}

#[test]
fn text_reports_identity_then_the_contracts() {
    let out = kite(&["version"]);
    let mut lines = out.lines();
    let first = lines.next().expect("a first line");
    let second = lines.next().expect("a second line");
    assert!(lines.next().is_none(), "nothing after the contracts line");

    let head = format!("kite {} ({}, {}) ", b::VERSION, b::COMMIT, b::DATE);
    assert!(
        first.starts_with(&head),
        "first line starts with {head:?}, got {first:?}"
    );
    // The tail is "<toolchain> <goos>/<goarch>", so the toolchain is the
    // second-to-last token.
    let tail: Vec<&str> = first[head.len()..].split(' ').collect();
    assert_eq!(tail.len(), 2, "toolchain and platform, got {tail:?}");
    assert_eq!(tail[0], b::TOOLCHAIN);
    assert!(tail[1].contains('/'), "platform is goos/goarch: {tail:?}");

    assert_eq!(second, "theme api kite/v1, plugin abi 1");
}

#[test]
fn json_reports_the_same_fields_go_reports() {
    let out = kite(&["version", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&out).expect("valid json");
    let object = value.as_object().expect("an object");

    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "buildABI",
            "commit",
            "date",
            "go",
            "platform",
            "pluginABI",
            "themeAPI",
            "version"
        ],
        "the JSON keys are the Go binary's keys"
    );

    // Go's encoder ends the document with exactly one newline.
    assert!(out.ends_with("}\n"), "one trailing newline: {out:?}");
    assert!(!out.ends_with("}\n\n"), "and no more than one: {out:?}");
}

#[test]
fn no_subcommand_prints_help_and_succeeds() {
    let out = kite(&[]);
    assert!(out.contains("Usage:"), "help text: {out:?}");
}
