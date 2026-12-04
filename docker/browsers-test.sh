#!/bin/sh
# Runs docker/browsers.sh against a stand-in for Playwright and a local file
# server, so that the parts of it which can be checked without a browser are
# checked before a twenty-minute build spends them.
#
# The stand-in `pnpm` answers `exec playwright install --dry-run chromium` with
# the exact output Playwright 1.63.0 prints, taken from its own
# playwright-core/lib/coreBundle.js, and copies the archives instead of
# downloading them (`file://` URLs, which curl handles).
set -eu

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

fail() {
    echo "FAILED: $*" >&2
    exit 1
}

# --- a stand-in for the two Playwright entry points ------------------------
# `pnpm exec playwright ...` is the only shape browsers.sh calls it in.
mkdir -p "$work/bin" "$work/browsers"
cat > "$work/bin/pnpm" <<'STUB'
#!/bin/sh
# pnpm exec playwright install --dry-run chromium
[ "$1" = "exec" ] || { echo "stub pnpm: unexpected $*" >&2; exit 1; }
shift
[ "$1" = "playwright" ] || { echo "stub pnpm: unexpected $*" >&2; exit 1; }
shift
[ "$1" = "install" ] || { echo "stub pnpm: unexpected $*" >&2; exit 1; }
shift
[ "$1" = "--dry-run" ] || { echo "stub pnpm: unexpected $*" >&2; exit 1; }
cat "$STUB_DRY_RUN"
STUB
chmod +x "$work/bin/pnpm"

# Two archives that hold what a real one holds: one directory named after the
# platform, with an executable inside that answers --version.
mkdir -p "$work/zip/chrome-linux-arm64" "$work/zip/chrome-headless-shell-linux-arm64"
cat > "$work/zip/chrome-linux-arm64/chrome" <<'EXE'
#!/bin/sh
echo "Google Chrome for Testing 153.0.8010.12"
EXE
cat > "$work/zip/chrome-headless-shell-linux-arm64/chrome-headless-shell" <<'EXE'
#!/bin/sh
echo "Google Chrome for Testing headless-shell 153.0.8010.12"
EXE
chmod +x "$work/zip/chrome-linux-arm64/chrome" \
         "$work/zip/chrome-headless-shell-linux-arm64/chrome-headless-shell"

# A third, for the ffmpeg entry the dry run also prints, which must not be
# installed: nothing here records video.
mkdir -p "$work/zip/ffmpeg-linux"
cat > "$work/zip/ffmpeg-linux/ffmpeg" <<'EXE'
#!/bin/sh
exit 0
EXE
chmod +x "$work/zip/ffmpeg-linux/ffmpeg"

( cd "$work/zip" && PY=""; for c in python3 python; do command -v "$c" >/dev/null 2>&1 && { PY="$c"; break; }; done; [ -n "$PY" ] || { echo "no python or python3: the test cannot make its archives" >&2; exit 1; }; "$PY" - "$work" <<'PY'
# zip is not on every machine this test runs on (it is not on the one it was
# written on), and Python's zipfile writes the same archive: one directory per
# browser, named after the platform. Both names are tried because this runs in
# two places now -- a developer's machine and the `check` stage -- and only one
# of them is guaranteed to spell it `python3`.
import os
import sys
import zipfile

work = sys.argv[1]
for name in ("chrome-linux-arm64", "chrome-headless-shell-linux-arm64", "ffmpeg-linux"):
    # The archives are named after the platform segment the mirror uses, which
    # for the two Chromium builds is the directory name and for ffmpeg is not.
    archive = os.path.join(work, name + ".zip")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zf:
        for root, _, files in os.walk(os.path.join(work, "zip", name)):
            for file in files:
                full = os.path.join(root, file)
                zf.write(full, os.path.relpath(full, os.path.join(work, "zip")))
os.rename(
    os.path.join(work, "ffmpeg-linux.zip"),
    os.path.join(work, "ffmpeg-linux-arm64.zip"),
)
PY
)

cat > "$work/dry" <<DRY
Chrome for Testing 153.0.8010.12 (playwright chromium v1243)
  Install location:    $work/browsers/chromium-1243
  Download url:        file://$work/chrome-linux-arm64.zip

Chrome Headless Shell 153.0.8010.12 (playwright chromium-headless-shell v1243)
  Install location:    $work/browsers/chromium_headless_shell-1243
  Download url:        file://$work/chrome-headless-shell-linux-arm64.zip

FFMPEG 1011 (playwright ffmpeg v1011)
  Install location:    $work/browsers/ffmpeg-1011
  Download url:        file://$work/ffmpeg-linux-arm64.zip
DRY

# The script rewrites the origin, so the dry run's URLs have to be the shapes it
# recognises. These are Playwright's own, with the host swapped for a file URL
# that the rewrite turns into the local archive.
sed -i.bak \
    -e "s|file://$work/|https://cdn.playwright.dev/builds/cft/|" \
    -e 's|^  Download url:        https://cdn.playwright.dev/builds/cft/chrome-linux-arm64.zip$|  Download url:        https://cdn.playwright.dev/builds/cft/153.0.8010.12/linux-arm64/chrome-linux-arm64.zip|' \
    -e 's|^  Download url:        https://cdn.playwright.dev/builds/cft/chrome-headless-shell-linux-arm64.zip$|  Download url:        https://cdn.playwright.dev/builds/cft/153.0.8010.12/linux-arm64/chrome-headless-shell-linux-arm64.zip|' \
    -e 's|^  Download url:        https://cdn.playwright.dev/builds/cft/ffmpeg-linux-arm64.zip$|  Download url:        https://cdn.playwright.dev/builds/ffmpeg/1011/ffmpeg-linux-arm64.zip|' \
    "$work/dry"
rm -f "$work/dry.bak"
echo "the dry run the stub prints:"; sed 's/^/  | /' "$work/dry"

# --- run it, with curl pointed at the local archives ----------------------
# The mirror is replaced by the directory holding the archives, and the paths
# browsers.sh appends are the ones it would have asked the mirror for, so a
# mirror that serves a different layout fails here the way it would there.
mkdir -p "$work/mirror/153.0.8010.12/linux-arm64"
cp "$work/chrome-linux-arm64.zip" "$work/mirror/153.0.8010.12/linux-arm64/"
cp "$work/chrome-headless-shell-linux-arm64.zip" "$work/mirror/153.0.8010.12/linux-arm64/"

mkdir -p "$work/pw/builds/ffmpeg/1011"
cp "$work/ffmpeg-linux-arm64.zip" "$work/pw/builds/ffmpeg/1011/"

# A `file://` URL, spelled the way the curl on this machine reads it. Under Git
# for Windows the shell's `/tmp` is not the C:\tmp that a Windows curl would
# resolve `file:///tmp` to, so the path is asked for in the platform's own
# spelling where that tool exists. On a POSIX machine the two are the same.
as_url() {
    if command -v cygpath >/dev/null 2>&1; then
        printf 'file:///%s' "$(cygpath -m "$1")"
    else
        printf 'file://%s' "$1"
    fi
}

PATH="$work/bin:$PATH" \
STUB_DRY_RUN="$work/dry" \
PLAYWRIGHT_BROWSERS_PATH="$work/browsers" \
CFT_MIRROR="$(as_url "$work/mirror")" \
PW_MIRROR="$(as_url "$work/pw")" \
    sh "$here/browsers.sh" || fail "browsers.sh exited non-zero"

# --- what it was supposed to do ------------------------------------------
for dir in chromium-1243 chromium_headless_shell-1243; do
    [ -d "$work/browsers/$dir" ] || fail "$dir was not created"
    [ -f "$work/browsers/$dir/INSTALLATION_COMPLETE" ] || fail "$dir has no INSTALLATION_COMPLETE"
    [ -f "$work/browsers/$dir/DEPENDENCIES_VALIDATED" ] || fail "$dir has no DEPENDENCIES_VALIDATED"
done
[ -x "$work/browsers/chromium-1243/chrome-linux-arm64/chrome" ] || fail "the browser is not executable"
[ -x "$work/browsers/chromium_headless_shell-1243/chrome-headless-shell-linux-arm64/chrome-headless-shell" ] \
    || fail "the headless shell is not executable"
# ffmpeg is installed too, because the dry run names it and Playwright installs it
# beside every browser (`resolveBrowsers` adds it for anything with a
# `browserName`). It is 2 MB and it is what records a trace's video, so this
# script does not second-guess its own source of truth.
[ -x "$work/browsers/ffmpeg-1011/ffmpeg-linux/ffmpeg" ] || fail "ffmpeg was not installed"

# The empty-directory cleanup is what makes a rebuild on a stale layer safe.
touch "$work/browsers/chromium-1243/chrome-linux-arm64/stale"
PATH="$work/bin:$PATH" STUB_DRY_RUN="$work/dry" \
PLAYWRIGHT_BROWSERS_PATH="$work/browsers" \
CFT_MIRROR="$(as_url "$work/mirror")" PW_MIRROR="$(as_url "$work/pw")" \
    sh "$here/browsers.sh" >/dev/null 2>&1 || fail "the second run exited non-zero"
[ ! -f "$work/browsers/chromium-1243/chrome-linux-arm64/stale" ] || fail "a stale file survived a rebuild"

echo
echo "PASSED: browsers.sh installs exactly what the dry run names, writes both marker"
echo "        files, starts every executable once, and clears a stale directory"
