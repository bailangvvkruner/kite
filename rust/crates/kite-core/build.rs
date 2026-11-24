//! Stamps the release identity into the crate, the way `.goreleaser.yaml` stamps
//! it into the Go binary with `-ldflags -X`.
//!
//! The point of doing it here rather than in `main.rs` is that the values must be
//! *absent by default and set only when a build says so*, so that a plain
//! `cargo build` keeps saying `dev` and a reproducible release build can set
//! them exactly. Cargo only forwards `cargo:rustc-env=` values to rustc, so
//! `option_env!` cannot read the caller's environment directly.

use std::process::Command;

/// Values a release build may set, with what a build from source reports.
const STAMPS: [(&str, &str); 3] = [
    ("KITE_VERSION", "dev"),
    ("KITE_COMMIT", "none"),
    ("KITE_DATE", "unknown"),
];

fn main() {
    for (key, fallback) in STAMPS {
        println!("cargo:rerun-if-env-changed={key}");
        let value = std::env::var(key).unwrap_or_else(|_| fallback.to_owned());
        println!("cargo:rustc-env={key}={value}");
    }

    // The toolchain string is reported in `kite version`, beside the platform,
    // in the slot where Go reports `go1.27.4`. Ask rustc rather than trusting
    // CARGO_PKG_RUST_VERSION, which is the *minimum* the crate declares.
    println!("cargo:rustc-env=KITE_RUSTC=rust{}", rustc_version());

    // Cargo sets CARGO_CFG_TARGET_OS/ARCH for build scripts only, never for the
    // crate's own rustc invocation, so the target has to be forwarded by hand.
    for (key, stamp) in [
        ("CARGO_CFG_TARGET_OS", "KITE_OS"),
        ("CARGO_CFG_TARGET_ARCH", "KITE_ARCH"),
    ] {
        let value = std::env::var(key).unwrap_or_default();
        println!("cargo:rustc-env={stamp}={value}");
    }

    println!("cargo:rerun-if-changed=build.rs");
}

fn rustc_version() -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let out = Command::new(rustc).arg("--version").output();
    out.ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            // "rustc 1.100.0 (0ef1bc386 2026-11-09)" -> "1.100.0"
            s.split_whitespace().nth(1).map(str::to_owned)
        })
        .unwrap_or_else(|| "unknown".to_owned())
}
