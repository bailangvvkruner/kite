#!/bin/sh
# Puts the browsers Playwright asks for where Playwright looks, fetched from a
# mirror that carries both architectures, and then checks that the two agree.
#
# WHY NOT `playwright install chromium`. Because it cannot finish here, and the
# reason is measured rather than assumed:
#
#   * `cdn.playwright.dev` answers with a 307 to `storage.googleapis.com`, and
#     that transfer runs at 37 KB/s from this region -- ninety minutes for the
#     196 MB x86_64 browser, and the browser is only half of what it fetches.
#   * the near mirror of Playwright's CDN, `cdn.npmmirror.com/binaries/
#     playwright/`, has `builds/cft/153.0.8010.12/linux64/` and NO
#     `linux-arm64/` at all (nor under 148, 151 or 152; 159 has it). It can serve
#     one architecture and not the other.
#   * Google's own bucket, which is where the CDN redirects to, is mirrored at
#     `cdn.npmmirror.com/binaries/chrome-for-testing/<version>/<platform>/`, and
#     that carries both, at the same `Content-Length` as upstream for all four
#     files. Its paths are Playwright's with `builds/cft/` removed.
#
# Nothing about the browser changes: Chrome for Testing is the browser Playwright
# downloads, whichever origin answers.
#
# WHY THE LIST COMES FROM `--dry-run`. `playwright install --dry-run chromium`
# prints, for each browser it would install, the directory it would use and the
# URL it would fetch -- without downloading. That is the registry's own answer to
# both questions (`readDescriptors` and `_downloadURLs` in
# playwright-core/lib/coreBundle.js), so nothing here has to know how a revision
# becomes a directory name or how a version becomes an archive name. A rewrite of
# the origin is the whole of this script's opinion; if Playwright ever renames a
# file or moves a browser, the URL follows and the check at the end notices.
#
# THE TWO MARKER FILES ARE NOT DECORATION.
#
#   INSTALLATION_COMPLETE  Playwright writes it after unpacking a browser and
#                          treats a directory without one as half-downloaded: it
#                          deletes such a directory on the next install and
#                          refuses to launch from it. Written after `unzip`.
#   DEPENDENCIES_VALIDATED stops every launch from re-running `ldd` over the
#                          browser's libraries. Written only after the executable
#                          has started and answered `--version`, which is the
#                          check that matters: a download of the wrong
#                          architecture, or one missing a library, stops the
#                          build here, naming the file, instead of failing a test
#                          later at `page.goto`.
set -eu

: "${PLAYWRIGHT_BROWSERS_PATH:?PLAYWRIGHT_BROWSERS_PATH must name the browser cache}"
cft="${CFT_MIRROR:-https://storage.googleapis.com/chrome-for-testing-public}"
pw="${PW_MIRROR:-https://cdn.npmmirror.com/binaries/playwright}"
unset PLAYWRIGHT_DOWNLOAD_HOST PLAYWRIGHT_CHROMIUM_DOWNLOAD_HOST

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

echo "asking Playwright what it would install"
pnpm exec playwright install --dry-run chromium > "$work/dry" 2>&1 || {
    cat "$work/dry" >&2
    exit 1
}
sed 's/^/  /' "$work/dry"

# One record per browser: the directory it would install into, then the URL it
# would fetch. Both are printed on lines of their own, in that order, which is
# what makes them pair up.
awk '
  /^  Install location:/ {
      location = $0
      sub(/^  Install location: */, "", location)
  }
  /^  Download url:/ {
      url = $0
      sub(/^  Download url: */, "", url)
      if (location != "") print location "\t" url
      location = ""
  }
' "$work/dry" > "$work/table"

if [ ! -s "$work/table" ]; then
    echo "the dry run named no browsers; its output is above" >&2
    exit 1
fi

tab=$(printf '\t')
installed=0
while IFS="$tab" read -r location url; do
    # The origin is the only thing rewritten. A path this does not recognise is
    # a path this script has no mirror for, and guessing one would be worse than
    # stopping: it would install something, and the check at the end would pass
    # on a file that is not the browser Playwright asked for.
    case "$url" in
        */builds/cft/*) source="$cft/${url#*/builds/cft/}" ;;
        */builds/ffmpeg/*) source="$pw/builds/ffmpeg/${url#*/builds/ffmpeg/}" ;;
        *)
            echo "no mirror is configured for $url" >&2
            exit 1
            ;;
    esac

    echo "fetching $source"
    echo "       to $location"
    curl -fsSL --retry 3 --retry-delay 2 -o "$work/browser.zip" "$source"

    mkdir -p "$location"
    # Emptied first: a rebuild on top of a stale layer must not leave two
    # versions of one browser in one directory.
    rm -rf "${location:?}"/* 2>/dev/null || true
    # The archive holds one directory named after the platform -- for example
    # `chrome-linux64/chrome` or `chrome-headless-shell-linux-arm64/` -- which is
    # what Playwright's own extractor produces and what its executable paths
    # expect, so it is unpacked whole rather than flattened.
    unzip -q -o "$work/browser.zip" -d "$location"
    rm -f "$work/browser.zip"
    chmod +x "$location"/*/chrome "$location"/*/chrome-headless-shell 2>/dev/null || true
    : > "$location/INSTALLATION_COMPLETE"
    installed=$((installed + 1))
done < "$work/table"

echo "unpacked $installed browser(s) into $PLAYWRIGHT_BROWSERS_PATH"

# Every executable is started once. This turns "the download succeeded" into "the
# browser runs", and `--version` is the shortest way to ask: it loads every
# library the browser needs on the way in, so a missing one is reported here.
checked=0
for exe in "$PLAYWRIGHT_BROWSERS_PATH"/chromium-*/*/chrome \
           "$PLAYWRIGHT_BROWSERS_PATH"/chromium_headless_shell-*/*/chrome-headless-shell; do
    [ -x "$exe" ] || continue
    echo "checking $exe"
    "$exe" --version
    : > "$(dirname "$(dirname "$exe")")/DEPENDENCIES_VALIDATED"
    checked=$((checked + 1))
done

if [ "$checked" -eq 0 ]; then
    echo "nothing runnable was unpacked into $PLAYWRIGHT_BROWSERS_PATH" >&2
    exit 1
fi
echo "$checked browser executable(s) started and answered --version"

# And the check that matters most: every directory Playwright said it would use
# is a directory this script filled. If the two ever disagree, the tests would
# fail at the first page load with a message about a browser that is not
# installed, and the cause would be here rather than there.
missing=0
while IFS= read -r location; do
    case "$location" in
        "$PLAYWRIGHT_BROWSERS_PATH"/*) ;;
        *) continue ;;
    esac
    if [ ! -f "$location/INSTALLATION_COMPLETE" ]; then
        echo "Playwright looks in $location, which this script did not fill" >&2
        missing=$((missing + 1))
    fi
done <<EOF
$(sed -n 's/^  Install location: *//p' "$work/dry")
EOF
if [ "$missing" -ne 0 ]; then
    exit 1
fi
echo "every browser Playwright asks for is where Playwright looks"
