# A self-contained Kite server.
#
# This is the only Dockerfile: it builds the Rust binary from rust/, because
# that is the implementation the repository ships now. The Go one it replaced
# compiled cmd/kite; both were multi-stage with the admin built first, so the
# shape is the same and the reasons are recorded in place.
#
# Stages, and what uses them:
#
#   admin   the studio, built from web/ (Node)          plain `docker build .`
#   build   the server, compiled for this platform      plain `docker build .`
#   e2e     the same server, driven in a browser        `--target e2e`
#   (last)  the image that ships
#
# Build and runtime are both debian:bookworm-slim. The binary is linked against
# the same glibc it runs on -- there is no second toolchain between compiling
# and running, and nothing is emulated.
#
# WHY DEBIAN AND NOT ALPINE (D370). The browser suite in web/e2e runs inside this
# image. Running it outside would need a Rust toolchain, Node, pnpm and a
# Chromium download on the build node -- four more things to install, each with
# its own mirror question -- and it would then test a binary the image does not
# contain. Chromium for Linux is built against glibc; running it on Alpine means
# `gcompat` plus the whole glibc dependency set, a translation layer underneath
# the thing being tested, which is exactly what a test must not have. Debian
# brings glibc, apt's Chromium dependencies and a Rust toolchain from one
# distribution.
#
# The runtime stage carries what the binary needs and nothing else: git, because
# `kite` shells out to it in three places that matter in a container (`build`
# records the head, `init` makes the first commit, `publish` commits content);
# curl, for the healthcheck; tzdata, because dates are rendered in a zone; and
# certificates, so `publish` can push over https. Everything else kite runs is
# the kernel, plus `xdg-open` only when `serve --open` is asked for, which a
# container never does. None of the browser's libraries are here: the suite runs
# in the `e2e` stage, whose output does not reach this one, so a server asked
# only to serve does not carry them.
#
# Every version below is pinned for the reason it is pinned everywhere else in
# this repository: the same commit should produce the same image next year.
# DEBIAN_VERSION is a release and not `latest`; NODE_VERSION must match
# web/.nvmrc, which is 22.19.0.

ARG DEBIAN_VERSION=bookworm-slim
ARG NODE_VERSION=22.19.0
ARG PNPM_VERSION=10.11.1
# The toolchain the lock file already resolves to. It was 1.90.0, and that pin was
# mine, not the project's: rust/Cargo.toml declares no `rust-version`, and the
# machine this was developed on runs 1.100.1 -- which is why `cargo build
# --release --locked` succeeded there and failed in the image with
# `notify-types@2.3.1 requires rustc 1.91`. `notify` asks for 1.88, but its
# `notify-types` dependency floated to 2.3.1, so the tree needs more than the
# direct dependency states and only an actual build says how much. Pinning a
# version below what the lock resolves to is not a pin; it is a build that has
# never been run (D375).
ARG RUST_VERSION=1.100.1

# Where the network fetches from. A build on a fast network can leave these at
# the official hosts; the node this runs on cannot, and each is measured.
#
#   * one package install spent 977 seconds and was then killed for printing
#     nothing for ten minutes, on a native node with no emulation;
#   * a `.crate` from `static.crates.io` arrived at 65 KB/s while the same crate
#     from `rsproxy.cn` arrived at 2.2 MB/s, and this tree has 451 of them;
#   * Chromium from `cdn.playwright.dev` arrives at 37 KB/s -- ninety minutes for
#     the 196 MB Linux build -- and the mirror of that CDN has no arm64 browser.
#
# Mirrors are build settings, not properties of the product: nothing about the
# resulting image depends on them, and an empty value means "the official host",
# so the recipe still works from outside the mainland.
ARG DEBIAN_MIRROR=https://mirrors.cloud.tencent.com/debian
ARG NODE_MIRROR=https://mirrors.cloud.tencent.com/nodejs-release
ARG NPM_REGISTRY=https://registry.npmmirror.com
ARG RUSTUP_DIST_SERVER=https://rsproxy.cn
ARG CRATES_MIRROR=https://rsproxy.cn/index
# The Chrome for Testing builds, mirrored. A different path from Playwright's own
# because measured: `cdn.npmmirror.com/binaries/playwright/builds/cft/` carries
# the x86_64 browser and no arm64 one, while
# `cdn.npmmirror.com/binaries/chrome-for-testing/` carries both, at the same
# Content-Length as Google's bucket. docker/browsers.sh says the rest.
ARG CFT_MIRROR=https://cdn.npmmirror.com/binaries/chrome-for-testing

# The installer the three Node-bearing stages share, so that they cannot end up
# with three ideas of which Node is pinned. It is a file because `RUN . file` is
# how a shell script gets to set up a stage.
#
# A `check` stage before all of them, so that the three checks needing no Docker
# run somewhere with a known interpreter instead of on the build node. They used
# to run as a step in .cnb.yml, as `python3 docker/dockerfile-check.py`, and the
# node image has no `python3` at all: the step died in 0.1s with exit code 127 and
# the job was over in 18 seconds, before `docker build` had asked for a single
# package. Nothing here was wrong except that its interpreter lived in the
# developer's PATH and not in the node's.
#
# `--target check` is what a caller runs when they want only the fast part, and
# the default target below is unchanged, so `docker build .` still builds the
# image. PyYAML comes from the distribution rather than pip: cnb-check.py parses
# the pipeline file, and a wheel index would be one more mirror to be wrong about.
#
# `curl` is not redundant with the browsers-test context: browsers.sh downloads
# the archives, and the test points it at `file://` URLs instead, so the tool has
# to be here even though nothing goes over the network. debian-slim does not ship
# it, and leaving it out would have failed the stage a second after the first
# bug was fixed. `unzip` is there for the same reason: browsers.sh unpacks with
# it, and the base image has neither. Both were found by listing the commands
# browsers.sh actually calls rather than by running it and reading the error,
# which is the only way to find the second one before the first is fixed.
FROM debian:${DEBIAN_VERSION} AS check
ARG DEBIAN_MIRROR=https://mirrors.cloud.tencent.com/debian
RUN set -eu; \
    if [ -n "$DEBIAN_MIRROR" ]; then \
      suite="$(. /etc/os-release && echo "$VERSION_CODENAME")"; \
      printf 'deb %s %s main\ndeb %s-security %s-security main\ndeb %s %s-updates main\n' \
        "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" \
        > /etc/apt/sources.list; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends ca-certificates curl python3 python3-yaml unzip; \
    rm -rf /var/lib/apt/lists/*
WORKDIR /src
# The whole context, not just the files the checks read. `dockerfile-check.py`
# verifies that every `COPY` in this file names a source that exists, so from a
# tree holding only `docker/` it correctly reported thirteen missing sources and
# failed the stage -- the checker was right and its position was wrong. Copying
# the context is also the more honest test: it is the same set of files the
# twenty-minute build will see, filtered by the same .dockerignore.
COPY . ./
RUN set -eu; \
    python3 docker/dockerfile-check.py; \
    python3 docker/cnb-check.py; \
    sh docker/browsers-test.sh; \
    echo "the Dockerfile, .cnb.yml and the browser installer all check out"

FROM debian:${DEBIAN_VERSION} AS node
COPY docker/node.sh /usr/local/lib/kite/node.sh

# The admin is compiled into the binary, so it has to exist first. Its own stage
# keeps Node out of the other two.
#
# Not pinned to $BUILDPLATFORM. It was, on the theory that the bundle is the same
# bytes everywhere and should be built once -- but that holds only when one
# machine builds both targets, and this one does not: each architecture is built
# on a node of its own (D356), where $BUILDPLATFORM and $TARGETPLATFORM are the
# same thing. The pin bought nothing there and would quietly produce the wrong
# thing under emulation, where `pnpm install` has already hung once. Unpinned,
# the stage runs natively either way.
FROM node AS admin
# Every stage repeats the defaults rather than inheriting them: an ARG declared
# before the first FROM is a default for the FROM lines only, so a stage that does
# not declare one again gets an empty string and silently falls back to the
# official host. A plain `docker build .` with no arguments should be the fast
# path here, not the slow one.
ARG DEBIAN_MIRROR=https://mirrors.cloud.tencent.com/debian
ARG NODE_VERSION=22.19.0
ARG PNPM_VERSION=10.11.1
ARG NODE_MIRROR=https://mirrors.cloud.tencent.com/nodejs-release
ARG NPM_REGISTRY=https://registry.npmmirror.com

ENV NODE_VERSION=${NODE_VERSION} \
    PNPM_VERSION=${PNPM_VERSION} \
    NODE_MIRROR=${NODE_MIRROR} \
    NPM_REGISTRY=${NPM_REGISTRY}

RUN set -eu; \
    if [ -n "$DEBIAN_MIRROR" ]; then \
      suite="$(. /etc/os-release && echo "$VERSION_CODENAME")"; \
      printf 'deb %s %s main\ndeb %s-security %s-security main\ndeb %s %s-updates main\n' \
        "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" \
        > /etc/apt/sources.list; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends ca-certificates curl unzip xz-utils; \
    rm -rf /var/lib/apt/lists/*; \
    . /usr/local/lib/kite/node.sh; \
    install_node

WORKDIR /src/web
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm build

# The Rust build. This stage deliberately does NOT pin --platform=$BUILDPLATFORM,
# and the reason has changed since it was written.
#
# When it was written the build ran on one x86 machine and reached arm64 through
# buildx emulation; a musl cross-compile needs an aarch64-linux-musl-gcc that
# Alpine's build-base does not carry, so pulling a whole cross toolchain in to
# avoid QEMU looked like the worse trade, and running the target platform's rustc
# natively under emulation meant zstd-sys and turso_core compiled with the same
# cc that links them.
#
# Emulation turned out to be unusable rather than merely slow: the arm64 half
# printed nothing for ten minutes while a package install worked, and the build
# platform kills a silent stage. So the image is now built on a node of each
# architecture (D356), where this stage needs no emulation at all -- and keeping
# it unpinned is what makes that work, because the compiler that runs is the one
# native to the node rather than the one native to some other machine.
FROM node AS build
ARG TARGETPLATFORM
ARG DEBIAN_MIRROR=https://mirrors.cloud.tencent.com/debian
ARG RUST_VERSION=1.100.1
ARG RUSTUP_DIST_SERVER=https://rsproxy.cn
ARG CRATES_MIRROR=https://rsproxy.cn/index

ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH \
    DEBIAN_FRONTEND=noninteractive \
    RUSTUP_DIST_SERVER=${RUSTUP_DIST_SERVER}

# Point apt at a mirror that answers, then fetch the index. The `-security` suite
# is on the same host with the suite name inserted before it, which is how the
# distribution's own sources.list spells it; every line is derived from
# DEBIAN_MIRROR, so an empty value leaves the distribution's own host in place.
#
# `apt-get update` is not silenced. A step that fails silently is what turned a
# missing mirror into "no such package: build-essential" with no line saying why.
RUN set -eu; \
    if [ -n "$DEBIAN_MIRROR" ]; then \
      suite="$(. /etc/os-release && echo "$VERSION_CODENAME")"; \
      printf 'deb %s %s main\ndeb %s-security %s-security main\ndeb %s %s-updates main\n' \
        "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" \
        > /etc/apt/sources.list; \
    fi; \
    cat /etc/apt/sources.list; \
    apt-get update

# build-essential is gcc, make and the glibc headers: exactly what zstd-sys and
# libsqlite3-sys (rusqlite bundled) need, since both compile C. cmake is for the crates that probe for
# it. pkg-config, libssl-dev and zlib1g-dev are for the -sys crates that look for
# headers -- without them a build fails late with a message about a header
# instead of about a missing package. git is here, and in the runtime stage,
# because the suite runs in this one: `kite` shells out to git for `init`,
# `build` and `publish`, and the suite does all three. unzip is for the browser in
# the `e2e` stage, which inherits this layer rather than installing it again.
RUN set -eu; \
    apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        cmake \
        curl \
        git \
        libssl-dev \
        perl \
        pkg-config \
        unzip \
        xz-utils \
        zlib1g-dev; \
    rm -rf /var/lib/apt/lists/*

# Rust from rustup, pinned to RUST_VERSION, from a mirror of the release channel
# named by RUSTUP_DIST_SERVER.
#
# WHY THERE IS NO libclang HERE, AND WHY THAT IS FINE. The dependency tree pulls
# in `bindgen` (turso_sdk_kit is its build-dependency), and `bindgen` pulls in
# `clang-sys`, whose build script panics when it cannot find a libclang to link
# against -- with a message naming `LIBCLANG_PATH`, which reads like a missing
# package this image should install. It should not. `bindgen`'s own default
# feature list includes `runtime`, which maps to `clang-sys/runtime`, and in that
# mode clang-sys loads libclang with `libloading` at run time rather than linking
# to it at build time. Verified both ways on this repository's own lock file:
#
#   clang-sys feature "libloading"     <- bindgen feature "runtime"
#   clang-sys feature "runtime"          <- turso_sdk_kit (build-dependency)
#
# A one-crate probe with `bindgen = "0.69.5"` compiles here with no libclang
# installed and no `llvm-config` on PATH (it prints a warning about the latter and
# finishes); the same probe with `default-features = false` panics in
# clang-sys's build script. So the warning below is expected and the fix for a
# genuine failure would be to stop binding generation from running at all, not to
# install an LLVM toolchain this image has no other use for.
#
# The crate registry is redirected through a `source.crates-io` replacement
# rather than `CARGO_REGISTRIES_CRATES_IO_INDEX`, because the latter renames the
# source and `Cargo.lock` names
# `registry+https://github.com/rust-lang/crates.io-index` in 451 places -- a
# rename is a lockfile rewrite, a replacement is not.
#
# `sparse+` is not decoration. Without it cargo reads the replacement as a *git*
# index and asks for it with git's protocol; rsproxy answers 404 and the error
# reads "failed to receive HTTP 200 response: got 404; class=Net (12)", naming
# neither the URL it was unhappy about nor the scheme it assumed. Measured both
# ways with this repository's own `cargo fetch --locked`: as a bare URL it fails
# in twelve seconds, with `sparse+` the same 451 crates arrive in forty-five.
RUN set -eu; \
    mkdir -p "$CARGO_HOME"; \
    if [ -n "$CRATES_MIRROR" ]; then \
      printf '[source.crates-io]\nreplace-with = "mirror"\n\n[source.mirror]\nregistry = "sparse+%s/"\n' \
        "$CRATES_MIRROR" > "$CARGO_HOME/config.toml"; \
      cat "$CARGO_HOME/config.toml"; \
    fi; \
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
      sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}" --no-modify-path; \
    rustc -vV; cargo -V

WORKDIR /src
# The manifests alone first: dependencies change far less often than the code
# does, and this layer is then reused across builds. The empty stubs exist only
# so `cargo fetch` has something to resolve against.
COPY rust/Cargo.toml rust/Cargo.lock ./
COPY rust/crates/kite-core/Cargo.toml crates/kite-core/
COPY rust/crates/kite-site/Cargo.toml crates/kite-site/
COPY rust/crates/kite-index/Cargo.toml crates/kite-index/
COPY rust/crates/kite-cli/Cargo.toml crates/kite-cli/
RUN mkdir -p crates/kite-core/src crates/kite-site/src \
             crates/kite-index/src crates/kite-cli/src && \
    : > crates/kite-core/src/lib.rs && \
    : > crates/kite-site/src/lib.rs && \
    : > crates/kite-index/src/lib.rs && \
    printf 'fn main() {}\n' > crates/kite-cli/src/main.rs && \
    cargo fetch --locked

COPY rust/ ./
# build.rs generates the embedded studio from ../../../web/dist relative to
# crates/kite-cli. Three `..` from /src/crates/kite-cli is `/`, not `/src`, so
# that path is /web/dist here -- the admin stage's output, one level above the
# tree rather than inside it. Copying it to ./web/dist instead leaves build.rs
# with no directory at all, and the build then succeeds while quietly producing
# a binary with no admin: the e2e suite is what notices, twenty-one times, with
# `element(s) not found` and one line of the server's own log saying
# `this build has no admin`. The size tells the same story: 38.7 MB without it
# against 50.1 MB with.
COPY --from=admin /src/web/dist ../web/dist
# The Rust tree reaches back out of `rust/` for files from the repository root.
# Each is embedded with include_str! at a path four levels up from a crate's src
# directory: src -> <crate> -> crates -> /src, and the fourth `..` lands on the
# filesystem root. So the targets are siblings of /src, not children of it:
#
#   crates/kite-index/src/../../../../internal/index/schema.sql -> /internal
#   crates/kite-cli/src/../../../../themes/default/theme.yaml   -> /themes
#
# In a checkout this works because `rust/`, `internal/` and `themes/` are
# siblings. Here `rust/` becomes /src, so its siblings have to be recreated at /.
# That is why the destinations are `../internal/` and `../themes/` and not
# `./internal/`: the latter would put them one level too deep and the build would
# fail with `couldn't read ...`, which is exactly how this was found.
#
# The admin is the same case one level shallower: build.rs reaches it with three
# `..`, the includes above with four, so it too lives at / and not at /src/web.
# Only the includes fail loudly; the admin is an empty list instead of an error,
# which is why it took a browser suite to catch it.
#
# The list is not decoration. There are exactly three such paths in the tree
# (grep `include_str!` in rust/crates, ignoring the generated web/dist ones) and
# a fourth will fail the build the same way, so it belongs here.
COPY internal/ ../internal/
COPY themes/ ../themes/

# Stamped rather than read from the repository: .git is not in the build context,
# and an image should know what it is without carrying history.
ARG VERSION=dev
ARG COMMIT=none
ARG DATE=unknown

# The release profile in rust/Cargo.toml sets opt-level = "s", lto = true,
# codegen-units = 1, panic = "abort", strip = true and debug = false. The image
# keeps them: the binary is copied into a runtime stage with no debugger.
#
# No --target: this stage runs the target platform's own rustc, so the host
# triple is already the one the runtime stage needs. Passing --target would only
# add a path to a second std.
# The admin is embedded as data, so a build without it is a successful build of
# a smaller program -- not an error anywhere in cargo. This asks the binary
# itself, because `kite serve` prints `this build has no admin` and keeps
# serving, which is how twenty-one browser tests came to be the thing that
# noticed. `kite-route` is the studio's own module name and appears only in the
# files build.rs embeds, so a binary without the admin does not contain it.
RUN set -eu; \
    echo "building on $(rustc -vV | grep host)"; \
    KITE_VERSION="$VERSION" KITE_COMMIT="$COMMIT" KITE_DATE="$DATE" \
    cargo build --release --locked -p kite-cli; \
    mkdir -p /out; \
    cp target/release/kite /out/kite; \
    ls -l /out/kite; \
    if ! grep -qa 'kite-route' /out/kite; then \
      echo 'the binary has no admin embedded -- the studio COPY did not land' >&2; \
      exit 1; \
    fi; \
    echo 'the admin is embedded'

# The browser suite, in a target of its own: a test suite is not part of the
# product, so `docker build .` builds the server and `docker build --target e2e .`
# builds the server and then drives it in a browser.
#
# Everything a browser needs is installed here rather than in `build`, so the
# shipped image carries none of it.
#
# The suite drives `/src/target/release/kite` -- the binary this very image is
# made from, studio and all -- because KITE_BIN is set. Without it,
# web/e2e/global-setup.ts would rebuild both, and the suite could pass against a
# bundle newer or older than the binary under test.
#
# `CI=1` is Playwright's own switch for one retry and no `forbidOnly`; the line
# reporter because a build log is read as text; two workers on a four-core node
# because playwright.config.ts records what a merely busy machine did to a
# parallel run.
FROM build AS e2e
ARG DEBIAN_MIRROR=https://mirrors.cloud.tencent.com/debian
ARG NODE_VERSION=22.19.0
ARG PNPM_VERSION=10.11.1
ARG NODE_MIRROR=https://mirrors.cloud.tencent.com/nodejs-release
ARG NPM_REGISTRY=https://registry.npmmirror.com
ARG CFT_MIRROR=https://cdn.npmmirror.com/binaries/chrome-for-testing

ENV CI=1 \
    KITE_BIN=/src/target/release/kite \
    NODE_VERSION=${NODE_VERSION} \
    PNPM_VERSION=${PNPM_VERSION} \
    NODE_MIRROR=${NODE_MIRROR} \
    NPM_REGISTRY=${NPM_REGISTRY} \
    CFT_MIRROR=${CFT_MIRROR} \
    PLAYWRIGHT_BROWSERS_PATH=/ms-playwright

# The browser's own libraries, from Playwright's own list for a Debian Chromium
# (playwright-core/lib/coreBundle.js, `nativeDeps` under `debian12-x64`, which
# arm64 shares) answered by apt rather than by `playwright install --with-deps`,
# which would run apt for us but expects a package manager the shipped image does
# not have. It is `libasound2` and not `libasound2t64`: that is the bookworm name,
# and the t64 rename belongs to trixie.
RUN set -eu; \
    if [ -n "$DEBIAN_MIRROR" ]; then \
      suite="$(. /etc/os-release && echo "$VERSION_CODENAME")"; \
      printf 'deb %s %s main\ndeb %s-security %s-security main\ndeb %s %s-updates main\n' \
        "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" \
        > /etc/apt/sources.list; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
        fonts-liberation \
        fonts-noto-color-emoji \
        fonts-wqy-zenhei \
        libasound2 \
        libatk-bridge2.0-0 \
        libatk1.0-0 \
        libatspi2.0-0 \
        libcairo2 \
        libcups2 \
        libdbus-1-3 \
        libdrm2 \
        libfontconfig1 \
        libfreetype6 \
        libgbm1 \
        libglib2.0-0 \
        libnspr4 \
        libnss3 \
        libpango-1.0-0 \
        libx11-6 \
        libxcb-shm0 \
        libxcb1 \
        libxcomposite1 \
        libxdamage1 \
        libxext6 \
        libxfixes3 \
        libxkbcommon0 \
        libxrandr2; \
    rm -rf /var/lib/apt/lists/*

RUN . /usr/local/lib/kite/node.sh && install_node

WORKDIR /src/web
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile

# The browsers, from the mirror that has both architectures. See
# docker/browsers.sh: Playwright's own CDN is too slow from here and its mirror
# has no arm64 build, so the Chrome for Testing files are fetched from the mirror
# that does and unpacked where Playwright says it looks. What it installs is
# Chromium, the headless shell the suite actually launches, and the 2 MB ffmpeg
# that Playwright puts beside every browser -- no Firefox, no WebKit, and
# nothing that is not in the dry run's own list.
#
# `docker/browsers-test.sh` runs this against a stand-in for Playwright, so the
# parsing and the layout are checked without a twenty-minute build.
COPY docker/browsers.sh /usr/local/lib/kite/browsers.sh
RUN sh -eu /usr/local/lib/kite/browsers.sh

# Only the test sources: the studio the suite talks to is the one compiled into
# the binary above, and copying web/src here would suggest otherwise.
COPY web/e2e ./e2e
COPY web/playwright.config.ts ./
# And the browser is asked whether it can run on this node before the suite is
# asked anything at all. See docker/browsers-preflight.mjs: the arm64 node failed
# all 21 tests with `GPU process launch failed: error_code=1002` at launch -- no
# assertion, no page, just a browser that never came up. The preflight launches
# it for real, once per candidate flag set, and writes whichever set worked to
# /tmp/kite-browser-args.json for playwright.config.ts to read. A node where
# nothing works stops the build here, in seconds, with the kernel and every
# answer printed -- instead of reproducing one crash twenty-one times.
#
# Copied beside playwright.config.ts rather than into /usr/local/lib, because
# Node resolves `import "@playwright/test"` from the file's own directory
# upwards: from /usr/local/lib there is no node_modules and the import would
# fail before the first browser was launched.
COPY docker/browsers-preflight.mjs ./
RUN node ./browsers-preflight.mjs
# The browser suite, against the binary this image would publish.
#
# One worker. The node this runs on has four cores, and the suite starts a real
# `kite serve` and a real Chromium per test: at two workers the site watcher of
# one test is starved by the browser of the other, and a change written to disk
# reaches the index after the ten second deadline the suite allows it. S73
# measured exactly this on a desktop (13 passed / 8 failed at four workers, 21
# passed at one) and called it the machine rather than the code -- at four
# cores this image is that machine, so the number here is one and the reason is
# written down instead of being retried away.
#
# KITE_WATCH_LOG is what makes a failing run say what the watcher was handed.
# Without it the log of a failure shows a server that started and an index that
# did not move, which is the same shape whether the watcher was never attached,
# was attached and handed nothing, or was handed the write and dropped it in the
# filter. With it every notification is named, with its kind and its paths, and
# the one that is missing is the answer. It costs two relaxed loads per event on
# a server that is not being asked, and it is set here rather than in the code
# because a production server should not narrate.
# A run leaves Playwright's own record of what the page looked like when a wait
# gave up: test-results/.../error-context.md. `--reporter=line` prints an
# assertion and a stack, which says a locator was not found and nothing about
# what was there instead. The build log truncates at 100 KB and eats the
# beginning, so these have to be printed by the step that produced them -- once
# the build is over the container is gone.
#
# Printed on success too, because a test that failed and passed on retry leaves
# its first attempt's snapshot behind, and that is the only description of an
# intermittent failure anyone will get. The exit code is the suite's own, kept
# in `code` before anything else runs, so the printing can never turn a red run
# green.
RUN set -eu; \
    test -x "$KITE_BIN"; \
    code=0; \
    KITE_WATCH_LOG=1 pnpm exec playwright test --reporter=line --workers=1 || code=$?; \
    snapshots="$(find test-results -name error-context.md 2>/dev/null | wc -l)"; \
    echo "the suite left $snapshots page snapshot(s) under test-results (exit $code)"; \
    find test-results -name error-context.md 2>/dev/null | sort | \
      while read -r file; do \
        echo "----- $file"; \
        cat "$file"; \
        echo; \
      done; \
    test "$code" -eq 0; \
    echo "the browser suite passed against $KITE_BIN"


# The runtime image.
#
# Debian installs git from the distribution, which is the whole difference
# between this stage and the busybox one it replaced: no compiled git, no second
# copy of it, and the same 1717 uid, so a volume an older container created is
# still owned by the user that runs now.
FROM debian:${DEBIAN_VERSION}
ARG DEBIAN_MIRROR=https://mirrors.cloud.tencent.com/debian

ENV DEBIAN_FRONTEND=noninteractive

RUN set -eu; \
    if [ -n "$DEBIAN_MIRROR" ]; then \
      suite="$(. /etc/os-release && echo "$VERSION_CODENAME")"; \
      printf 'deb %s %s main\ndeb %s-security %s-security main\ndeb %s %s-updates main\n' \
        "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" "$DEBIAN_MIRROR" "$suite" \
        > /etc/apt/sources.list; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        git \
        tzdata; \
    rm -rf /var/lib/apt/lists/*; \
    # Printed rather than assumed: `publish` is half a kite without git, and the
    # line `git --exec-path` prints is the one that says whether a second copy is
    # there when it should not be.
    git --version; \
    git --exec-path

COPY --from=build /out/kite /usr/local/bin/kite
COPY docker/entrypoint.sh /usr/local/bin/kite-entrypoint

# An unprivileged user, made with useradd now that there is a package manager to
# make it with. 1717 is what every published image has used, so a volume created
# by an older container is still owned by the user that runs now.
RUN set -eu; \
    groupadd --gid 1717 kite; \
    useradd --uid 1717 --gid 1717 --home-dir /data --shell /bin/sh --create-home kite; \
    mkdir -p /data; \
    chown 1717:1717 /data; \
    chmod +x /usr/local/bin/kite /usr/local/bin/kite-entrypoint

WORKDIR /data
VOLUME /data
# Numeric, so a runtime the passwd file does not describe still resolves it.
USER 1717:1717
EXPOSE 1717

# curl, because the image already has it and busybox's wget is gone. It asks for
# the site, which answers whether or not the studio is mounted and whether this
# server has been claimed.
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
    CMD curl -fsS -o /dev/null http://127.0.0.1:1717/ || exit 1

ENTRYPOINT ["kite-entrypoint"]
CMD ["serve"]
