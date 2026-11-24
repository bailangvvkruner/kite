//! `kite version`, byte for byte what `internal/cli/commands.go` prints.

use std::process::ExitCode;

use kite_core as b;
use serde_json::Value;

pub fn run(json: bool) -> ExitCode {
    if json {
        println!("{}", to_json());
    } else {
        // "kite %s (%s, %s) %s %s\n" on the Go side, in the same order.
        println!(
            "kite {} ({}, {}) {} {}",
            b::VERSION,
            b::COMMIT,
            b::DATE,
            b::TOOLCHAIN,
            b::platform()
        );
        println!("theme api {}, plugin abi {}", b::THEME_API, b::PLUGIN_ABI);
    }
    ExitCode::SUCCESS
}

/// The JSON shape Go emits for this command.
///
/// Two things are copied rather than corrected. Keys are written in sorted
/// order because Go encodes a `map[string]any`, which sorts. And the toolchain
/// sits under the key `go` even though this binary was built by rustc: the key
/// is the contract and a consumer reads `.go` regardless of implementation,
/// while the value is one of the fields a golden diff normalises.
fn to_json() -> String {
    let mut info = serde_json::Map::new();
    info.insert("buildABI".to_owned(), Value::from(b::BUILD_ABI));
    info.insert("commit".to_owned(), Value::from(b::COMMIT));
    info.insert("date".to_owned(), Value::from(b::DATE));
    info.insert("go".to_owned(), Value::from(b::TOOLCHAIN));
    info.insert("platform".to_owned(), Value::from(b::platform()));
    info.insert("pluginABI".to_owned(), Value::from(b::PLUGIN_ABI));
    info.insert("themeAPI".to_owned(), Value::from(b::THEME_API));
    info.insert("version".to_owned(), Value::from(b::VERSION));

    // A single trailing newline, as Go's json.Encoder writes.
    serde_json::to_string_pretty(&Value::Object(info))
        .expect("version info is trivially serialisable")
}
