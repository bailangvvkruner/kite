//! What every Kite crate shares: who this binary is, and which contracts it
//! speaks.
//!
//! This is `internal/buildinfo` ported field for field. The names are kept
//! rather than improved on because the Go side's values are the contract: a
//! theme declaring `kite/v1` is refused by both implementations or by neither,
//! and `kite version` has to be diffable between them byte for byte.

/// The release version, stamped at build time. `dev` for a build from source.
pub const VERSION: &str = env!("KITE_VERSION");

/// The source revision, stamped at build time. `none` for a build from source.
pub const COMMIT: &str = env!("KITE_COMMIT");

/// The commit timestamp of that revision, not the build time.
///
/// Stamping the commit time rather than the build time is what lets a tag be
/// rebuilt later and compared, which is the whole reason the value exists.
pub const DATE: &str = env!("KITE_DATE");

/// The toolchain that compiled this binary, shaped like Go's `go1.27.4`.
pub const TOOLCHAIN: &str = env!("KITE_RUSTC");

/// The theme contract version this binary implements. A theme declaring a
/// different `apiVersion` is refused rather than rendered best effort.
pub const THEME_API: &str = "kite/v1";

/// The WebAssembly host ABI version. A plugin reporting a different value is
/// refused at load time.
pub const PLUGIN_ABI: u32 = 1;

/// Changes whenever build cache keying changes, invalidating every cached
/// artifact.
pub const BUILD_ABI: u32 = 1;

/// How a site credits the Kite that built it, in its pages and its feed: Kite
/// and the version, or Kite alone for a build that has none.
pub fn generator() -> String {
    credit(VERSION)
}

fn credit(version: &str) -> String {
    match version {
        "" | "dev" => "Kite".to_owned(),
        v => format!("Kite {}", v.strip_prefix('v').unwrap_or(v)),
    }
}

/// The target OS, spelled the way Go spells `GOOS`.
pub const GOOS: &str = env!("KITE_OS");

/// The target architecture, spelled the way Go spells `GOARCH`.
///
/// Cargo says `x86_64` where Go says `amd64`, and this string is compared
/// against the Go binary's output, so the translation has to live somewhere
/// explicit rather than be discovered later as a one-line diff.
pub fn goarch() -> &'static str {
    go_arch(env!("KITE_ARCH"))
}

/// The target platform, as `kite version` reports it.
pub fn platform() -> String {
    format!("{GOOS}/{}", goarch())
}

const fn go_arch(cargo_arch: &str) -> &str {
    match cargo_arch.as_bytes() {
        b"x86_64" => "amd64",
        b"x86" => "386",
        b"aarch64" => "arm64",
        b"arm" => "arm",
        b"riscv64" => "riscv64",
        b"powerpc64" => "ppc64",
        b"loongarch64" => "loong64",
        _ => cargo_arch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A release credits itself as it is released, without the v of its tag, and
    // a build from source with no version says only Kite.
    #[test]
    fn the_generator_names_the_version() {
        for (version, want) in [
            ("dev", "Kite"),
            ("", "Kite"),
            ("0.1.9", "Kite 0.1.9"),
            ("v0.1.9", "Kite 0.1.9"),
            ("v0.1.8-3-g4d43edb-dirty", "Kite 0.1.8-3-g4d43edb-dirty"),
        ] {
            assert_eq!(credit(version), want, "version {version:?}");
        }
    }

    #[test]
    fn the_platform_is_spelled_the_way_go_spells_it() {
        assert_eq!(go_arch("x86_64"), "amd64");
        assert_eq!(go_arch("aarch64"), "arm64");
        assert_eq!(go_arch("x86"), "386");
        // Unknown architectures pass through rather than being guessed at.
        assert_eq!(go_arch("wasm32"), "wasm32");
    }
}
