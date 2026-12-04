# A self-contained Kite server.
#
# This is the only Dockerfile: it builds the Rust binary from rust/, because
# that is the implementation the repository ships now. The Go one it replaced
# compiled cmd/kite; both were multi-stage with the admin built first, so the
# shape is the same and the reasons are recorded in place.
#
# Build stage: alpine:latest. Runtime stage: busybox:musl. Both are musl, so the
# binary is linked against the same libc it runs on -- there is no second
# toolchain between compiling and running.
#
# What busybox costs, said here rather than discovered later: it carries no
# package manager and no git, and `kite` shells out to git in three places that
# matter in a container -- `build` records the head, `init` makes the first
# commit, `publish` commits content. So this image builds git from source in its
# own stage and copies the one binary in. Everything else kite runs is the
# kernel, plus `xdg-open` only when `serve --open` is asked for, which a
# container never does.
#
# Both versions below are pinned for the reason they are pinned everywhere else
# in this repository: the same commit should produce the same image next year.
# RUST_VERSION must match rust-toolchain.toml if one is added; NODE_VERSION
# must match web/.nvmrc, which is 22.19.0.

ARG ALPINE_VERSION=latest
ARG BUSYBOX_VERSION=musl
ARG NODE_VERSION=22.19.0
ARG RUST_VERSION=1.90.0
ARG GIT_VERSION=2.47.1

# Where `apk` fetches from. Empty means the distribution's own CDN, which is what
# a build on a fast network should use. It exists because the network this image
# is built on is not fast: a build in CNB spent 977 seconds inside one `apk add`
# and was killed for printing nothing for ten minutes, at package 15 of 51, on a
# native node with no emulation involved. A mirror is a build setting, not a
# property of the product, so nothing about the resulting image depends on it.
# Where `apk` fetches from, as a space-separated list of candidates that is tried
# in order, with the distribution's own CDN last because it is the only one known
# to answer. Empty means only the distribution's own CDN, which is what a build
# on a fast network should use.
#
# This exists because a build spent 977 seconds inside one `apk add` and was then
# killed for printing nothing for ten minutes, at package 15 of 51, on a native
# node with no emulation involved -- the CDN is simply slow from where that build
# ran. A mirror is a build setting, not a property of the product, so nothing
# about the resulting image depends on it.
ARG ALPINE_MIRRORS=

# The same list for both Alpine stages. `apk update` decides: a candidate that
# cannot serve its index is skipped and the next is tried, so a mirror that is
# unreachable from one network does not turn into "no such package: build-base"
# on another. The distribution's own repositories are the fallback and are never
# removed.

# The admin is compiled into the binary, so it has to exist first. Its own stage
# keeps Node out of the other two. It is the same bytes for every platform, so
# it is built once, on the machine running the build: under emulation pnpm
# install can hang.
FROM --platform=$BUILDPLATFORM node:${NODE_VERSION}-alpine AS admin
WORKDIR /src/web
COPY web/package.json web/pnpm-lock.yaml ./
RUN corepack enable && pnpm install --frozen-lockfile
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
# printed nothing for ten minutes while `apk add` worked, and the build platform
# kills a silent stage. So the image is now built on a node of each architecture
# (D356), where this stage needs no emulation at all -- and keeping it unpinned
# is what makes that work, because the compiler that runs is the one native to
# the node rather than the one native to some other machine.
FROM alpine:${ALPINE_VERSION} AS build
ARG TARGETPLATFORM
ARG ALPINE_MIRRORS

# Try each candidate in turn and keep the first whose index fetches. The branch
# is read out of the repositories file apk already has rather than written down,
# so a bumped ALPINE_VERSION does not need this edited too.
RUN set -eu; \
    branch="$(sed -n 's#.*/alpine/\(v[0-9][0-9.]*\)/main#\1#p' /etc/apk/repositories | head -n1)"; \
    for mirror in $ALPINE_MIRRORS; do \
        printf '%s/%s/main\n%s/%s/community\n' "$mirror" "$branch" "$mirror" "$branch" > /etc/apk/repositories; \
        echo "trying $mirror ($branch)"; \
        if apk update >/dev/null 2>&1; then \
            echo "apk fetches from $mirror ($branch)"; \
            cat /etc/apk/repositories; \
            exit 0; \
        fi; \
        echo "$mirror did not answer; trying the next"; \
    done; \
    echo "no mirror answered, keeping the distribution's own repositories"; \
    printf '%s/alpine/%s/main\n%s/alpine/%s/community\n' \
        "https://dl-cdn.alpinelinux.org" "$branch" "https://dl-cdn.alpinelinux.org" "$branch" \
        > /etc/apk/repositories; \
    cat /etc/apk/repositories

# build-base is musl-gcc, make and the musl headers: exactly what zstd-sys and
# turso_core need, since both compile C. cmake is for the crates that probe for
# it. pkgconf, openssl-dev and zlib-dev are for the -sys crates that look for
# headers -- without them a build fails late with a message about a header
# instead of about a missing package.
#
# tzdata and ca-certificates are not for the build: they are copied into the
# runtime stage, which has no package manager to install them with.
RUN apk add --no-cache \
        build-base \
        ca-certificates \
        cmake \
        curl \
        git \
        perl \
        pkgconf \
        openssl-dev \
        tzdata \
        zlib-dev

ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH

ARG RUST_VERSION
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
    sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}"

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
# crates/kite-cli, which is /src/web/dist here -- the admin stage's output.
COPY --from=admin /src/web/dist ./web/dist

# Stamped rather than read from the repository: .git is not in the build
# context, and an image should know what it is without carrying history.
ARG VERSION=dev
ARG COMMIT=none
ARG DATE=unknown

# The release profile in rust/Cargo.toml sets strip = "symbols" and debug =
# false. The image keeps them: a stripped binary is 3 MB smaller and this one is
# copied into a runtime stage that has no debugger in it anyway.
# No --target: this stage runs the target platform's own rustc, so the host
# triple it was bootstrapped for is already the musl one the runtime stage
# needs. Passing --target would only add a path to a second std.
RUN set -eu; \
    echo "building on $(rustc -vV | grep host)"; \
    KITE_VERSION="$VERSION" KITE_COMMIT="$COMMIT" KITE_DATE="$DATE" \
    cargo build --release --locked -p kite-cli; \
    mkdir -p /out; \
    cp target/release/kite /out/kite; \
    ls -l /out/kite

# git, built statically so the runtime stage needs no package manager. Alpine's
# own git is dynamically linked against musl and the libraries it pulls in; the
# entire point of this stage is one file that busybox can run.
#
# Deliberately NOT --platform=$BUILDPLATFORM. That flag was a real mistake:
# git was compiled once for the runner's own architecture and then
# COPY'd into a runtime stage built for TARGETPLATFORM, so the arm64 image
# would have carried an amd64 (or the reverse) executable. A stage whose output
# is copied into the final image has to be built for that image's platform; the
# only stage that may be pinned to BUILDPLATFORM is one whose output never
# leaves the builder. Under QEMU this costs a few minutes, and the alternative
# costs a wrong binary in half the published images.
FROM alpine:${ALPINE_VERSION} AS gitsrc
ARG GIT_VERSION
ARG ALPINE_MIRRORS

RUN set -eu; \
    branch="$(sed -n 's#.*/alpine/\(v[0-9][0-9.]*\)/main#\1#p' /etc/apk/repositories | head -n1)"; \
    for mirror in $ALPINE_MIRRORS; do \
        printf '%s/%s/main\n%s/%s/community\n' "$mirror" "$branch" "$mirror" "$branch" > /etc/apk/repositories; \
        echo "trying $mirror ($branch)"; \
        if apk update >/dev/null 2>&1; then \
            echo "apk fetches from $mirror ($branch)"; \
            exit 0; \
        fi; \
        echo "$mirror did not answer; trying the next"; \
    done; \
    echo "no mirror answered, keeping the distribution's own repositories"; \
    printf '%s/alpine/%s/main\n%s/alpine/%s/community\n' \
        "https://dl-cdn.alpinelinux.org" "$branch" "https://dl-cdn.alpinelinux.org" "$branch" \
        > /etc/apk/repositories; \
    cat /etc/apk/repositories
# zlib-static, deliberately. git links zlib unconditionally (`EXTLIBS += -lz`,
# and there is no NO_ZLIB), and `build-base` brings only the shared libz, so
# `LDFLAGS=-static` cannot resolve it and the link fails with exit code 2 --
# which is what happened: the first real image build got this far and stopped
# here, forty-two seconds in, and the error read `make ... did not complete
# successfully` with no line of the compiler's own.
RUN apk add --no-cache build-base curl tar zlib-static && \
    curl -sSfL "https://github.com/git/git/archive/refs/tags/v${GIT_VERSION}.tar.gz" | \
        tar -xz -C / && \
    mv "/git-${GIT_VERSION}" /git
WORKDIR /git
# The link flags are how a musl build becomes one file: -static on the link, and
# -Os for size. NO_OPENSSL and NO_CURL keep libssl and libcurl out of a binary
# that must stand alone; NO_EXPAT drops the other shared dependency git would
# otherwise pull in. zlib stays, because git cannot do without it, and it is the
# static archive that `zlib-static` provides.
#
# NO_REGEX=NeedsStartEnd because musl's regex does not implement REG_STARTEND
# and git refuses to build without it:
#
#   git-compat-util.h:1386:2: error: #error "Git requires REG_STARTEND support.
#   Compile with NO_REGEX=NeedsStartEnd"
#
# -std=gnu17 because Alpine 15 is gcc 15, whose default is C23
# (`__STDC_VERSION__ 202311L`) and in C23 `thread_local` is a keyword -- so
# git 2.47.1's `struct thread_local { ... }` in builtin/index-pack.c stops
# being a struct declaration and becomes a syntax error:
#
#   builtin/index-pack.c:97:8: error: expected '{' before 'thread_local'
#
# Both were found by running this recipe in alpine:latest on a real machine
# rather than guessing: thirteen compiler errors, of which these two causes
# explain all of them.
#
# No `| tail` here. In /bin/sh the exit status of a pipeline is the status of
# its last command, so `make ... | tail -n 20` reports whatever `tail` thought
# and a failed build reads as a successful one -- the failure then arrives from
# `make install`, twenty lines of the real error having been thrown away. The
# log is long and that is fine; a build log that lies about its result is not.
RUN set -eu; \
    make -j"$(nproc)" \
        NO_REGEX=NeedsStartEnd \
        NO_TCLTK=1 NO_GETTEXT=1 NO_PERL=1 NO_PYTHON=1 NO_EXPAT=1 \
        NO_OPENSSL=1 NO_CURL=1 NO_INSTALL_HARDLINKS=1 \
        prefix="/usr/local" \
        CFLAGS="-Os -std=gnu17" LDFLAGS="-static" \
        all; \
    make \
        NO_REGEX=NeedsStartEnd \
        NO_TCLTK=1 NO_GETTEXT=1 NO_PERL=1 NO_PYTHON=1 NO_EXPAT=1 \
        NO_OPENSSL=1 NO_CURL=1 NO_INSTALL_HARDLINKS=1 \
        prefix="/usr/local" \
        CFLAGS="-Os -std=gnu17" LDFLAGS="-static" \
        install; \
    ls -l /usr/local/bin/git

FROM busybox:${BUSYBOX_VERSION}

# busybox:musl has no passwd file and no apk, so the user is made by writing
# /etc/passwd directly rather than by adduser -- busybox's adduser would itself
# need the file to exist first.
COPY --from=build /usr/share/zoneinfo /usr/share/zoneinfo
COPY --from=build /out/kite /usr/local/bin/kite
COPY --from=gitsrc /usr/local/bin/git /usr/local/bin/git
COPY --from=gitsrc /usr/local/libexec/git-core /usr/local/libexec/git-core
COPY docker/entrypoint.sh /usr/local/bin/kite-entrypoint
# ca-certificates, so `publish` can push over https. Copied from the build stage
# because busybox has no package manager to install them with.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt

# busybox:musl has no /etc/passwd entry for an unprivileged user and no apk to
# make one with, so the file is written directly. The numeric USER below is what
# matters at run time; these lines make `id` and `whoami` agree with it inside a
# shell.
RUN set -eu; \
    mkdir -p /data; \
    grep -q '^kite:' /etc/passwd || printf 'kite:x:1717:1717:kite:/data:/bin/sh\n' >> /etc/passwd; \
    grep -q '^kite:' /etc/group  || printf 'kite:x:1717:\n' >> /etc/group; \
    chmod +x /usr/local/bin/kite /usr/local/bin/kite-entrypoint /usr/local/bin/git

WORKDIR /data
VOLUME /data
# Numeric, so a runtime the passwd file does not describe still resolves it.
USER 1717:1717
EXPOSE 1717

# busybox's own wget, so the healthcheck needs nothing installed. It asks for the
# site, which answers whether or not the studio is mounted and whether this
# server has been claimed.
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
    CMD wget -q -O /dev/null http://127.0.0.1:1717/ || exit 1

ENTRYPOINT ["kite-entrypoint"]
CMD ["serve"]
