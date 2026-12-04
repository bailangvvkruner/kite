GO       ?= go
BINARY   ?= kite
VERSION  ?= $(shell git describe --tags --always --dirty 2>/dev/null || echo dev)
COMMIT   ?= $(shell git rev-parse --short HEAD 2>/dev/null || echo none)
DATE     ?= $(shell git log -1 --format=%cI 2>/dev/null || echo unknown)
LDFLAGS  := -s -w \
	-X github.com/kite-plus/kite/internal/buildinfo.Version=$(VERSION) \
	-X github.com/kite-plus/kite/internal/buildinfo.Commit=$(COMMIT) \
	-X github.com/kite-plus/kite/internal/buildinfo.Date=$(DATE)

.PHONY: all build install test test-race cover fmt vet lint check-imports check-tidy check clean tidy web web-gen web-check e2e e2e-rust docker docker-check check-image perf rust-build rust-test rust-check parity parity-web

all: check build

PNPM ?= pnpm

# The admin is built separately because it needs Node, which a Go-only
# contributor should not have to install. web/dist is committed empty, so a
# binary built without this target compiles and reports the admin is missing.
web:
	cd web && $(PNPM) install --frozen-lockfile && $(PNPM) build

# web-gen regenerates the API client from this build's own description, so the
# types the admin compiles against cannot describe an API the server does not
# serve.
web-gen:
	cd web && $(PNPM) gen

web-check:
	cd web && $(PNPM) lint

# e2e drives the admin in Chromium against a binary built with it, each test
# on a throwaway site with a local git remote in a temporary directory. The
# binary is built in the recipe rather than through the build target, which
# make -j could run before the studio exists. The browser is downloaded once,
# into Playwright's own cache.
e2e: web
	CGO_ENABLED=0 $(GO) build -trimpath -ldflags '$(LDFLAGS)' -o bin/$(BINARY) ./cmd/kite
	cd web && $(PNPM) exec playwright install chromium
	cd web && KITE_BIN=$(CURDIR)/bin/$(BINARY) $(PNPM) e2e

# e2e-rust is the browser suite over the rust binary alone: no Go process runs,
# nothing is forwarded, and every answer -- the admin, the pages, the API -- is
# this crate's. It was a Go server with --impl=rust until the last route moved;
# now the suite is the proof that there is nothing left to forward.
e2e-rust: rust-build
	cd web && $(PNPM) exec playwright install chromium
	cd web && KITE_BIN=$(CURDIR)/$(RUST_BIN) $(PNPM) e2e

# perf times Kite against the latency targets in docs/design/architecture.md
# §29 on a generated site of 2000 posts. It takes a while and depends on the
# machine, so it is run before a release rather than as part of check.
perf:
	KITE_PERF=1 $(GO) test -count=1 -v ./internal/perf/

build:
	CGO_ENABLED=0 $(GO) build -trimpath -ldflags '$(LDFLAGS)' -o bin/$(BINARY) ./cmd/kite

install:
	CGO_ENABLED=0 $(GO) install -trimpath -ldflags '$(LDFLAGS)' ./cmd/kite

test:
	$(GO) test ./...

test-race:
	$(GO) test -race ./...

cover:
	$(GO) test -coverprofile=coverage.out ./...
	$(GO) tool cover -func=coverage.out | tail -1

fmt:
	$(GO) fmt ./...

vet:
	$(GO) vet ./...

LINT_VERSION ?= v2.13.2

lint:
	$(GO) run github.com/golangci/golangci-lint/v2/cmd/golangci-lint@$(LINT_VERSION) run ./...

check-imports:
	@sh scripts/check-imports.sh

# Compares the files before and after tidy rather than against HEAD: locally
# they often carry legitimate uncommitted edits, and diffing against the commit
# would report those as untidiness. CI never notices the difference because it
# starts from a clean checkout.
check-tidy:
	@cp go.mod .go.mod.check && cp go.sum .go.sum.check
	@$(GO) mod tidy
	@if ! cmp -s go.mod .go.mod.check || ! cmp -s go.sum .go.sum.check; then \
		rm -f .go.mod.check .go.sum.check; \
		echo "go.mod or go.sum was not tidy; tidy has fixed them in place"; \
		exit 1; \
	fi
	@rm -f .go.mod.check .go.sum.check

check: fmt vet check-imports check-tidy lint test

tidy:
	$(GO) mod tidy

IMAGE ?= kite

# The image compiles the binary and the admin itself, so this needs neither Go
# nor Node on the machine running it. The version it stamps is this checkout's,
# the same one `make build` would.
docker:
	docker build \
		--build-arg VERSION=$(VERSION) \
		--build-arg COMMIT=$(COMMIT) \
		--build-arg DATE=$(DATE) \
		-t $(IMAGE):$(VERSION) -t $(IMAGE):latest .

# docker-check is the part of `docker` that finishes in seconds and needs no
# Docker: the Dockerfile's instruction sequence, its COPY sources and the
# arguments each stage declares; .cnb.yml's job shapes and the programs its stages
# assume exist on a node; and the browser installer run against a stand-in for
# Playwright. Each covers a mistake that has already cost this project a build, so
# it belongs before the twenty-minute one rather than after it.
#
# It runs the checks the same way the pipeline does, which is to say through
# `--target check`, so that the interpreter and the packages are the ones the
# image installs. Calling the scripts directly is what made a `python3` that the
# build node does not have look like a passing check: this machine spells it
# `python`, and only `docker build` has a defined PATH.
PYTHON ?= python3

docker-check:
	$(PYTHON) docker/dockerfile-check.py
	$(PYTHON) docker/cnb-check.py
	sh docker/browsers-test.sh

# The same three checks on their own, inside the `check` stage. This is the form
# the pipeline runs and the form a change to docker/ should be verified with.
check-image:
	docker buildx build --target check .

clean:
	rm -rf bin coverage.out

# --- Rust side --------------------------------------------------------------
#
# Nothing is replaced yet. These targets exist so the two implementations can
# be built and diffed from one command, and so that `make check` keeps working
# for a contributor with only Go installed: a second toolchain must not become a
# requirement for fixing a typo in a template.

RUST     ?= cargo
RUST_DIR ?= rust
RUST_BIN ?= $(RUST_DIR)/target/release/kite
RUST_INDEX_BIN ?= $(RUST_DIR)/target/release/kite-index
RUST_SITE_BIN ?= $(RUST_DIR)/target/release/kite-site

# The stamps are the same ones `build` passes through ldflags, so the two
# binaries cannot differ merely by having been built at different times.
rust-build:
	cd $(RUST_DIR) && \
		KITE_VERSION=$(VERSION) KITE_COMMIT=$(COMMIT) KITE_DATE=$(DATE) \
		$(RUST) build --release

rust-test:
	cd $(RUST_DIR) && $(RUST) test

rust-check:
	cd $(RUST_DIR) && $(RUST) fmt --check
	cd $(RUST_DIR) && $(RUST) clippy --all-targets -- -D warnings
	cd $(RUST_DIR) && $(RUST) test

# parity runs the same commands against both binaries and diffs stdout, stderr
# and exit codes. The only difference allowed is the name of the toolchain.
# See docs/rust/LLM_HANDOFF.md.
parity: build rust-build
	KITE_GO_BIN=$(CURDIR)/bin/$(BINARY) KITE_RUST_BIN=$(CURDIR)/$(RUST_BIN) \
		$(GO) test -count=1 -run Parity ./internal/cli/
	KITE_RUST_INDEX_BIN=$(CURDIR)/$(RUST_INDEX_BIN) \
		$(GO) test -count=1 -run 'TestTheRust' ./internal/index/
	KITE_RUST_SITE_BIN=$(CURDIR)/$(RUST_SITE_BIN) \
		$(GO) test -count=1 -run 'TestTheRust' ./internal/config/ ./internal/store/file/
	KITE_RUST_BIN=$(CURDIR)/$(RUST_BIN) \
		$(GO) test -count=1 -run 'TestTheRust' ./web/
	# The handover: one route at a time, the Go server may hand the API to the
	# Rust binary and a caller must not be able to tell where a route lives.
	KITE_GO_BIN=$(CURDIR)/bin/$(BINARY) KITE_RUST_BIN=$(CURDIR)/$(RUST_BIN) \
		$(GO) test -count=1 -run 'TestTheRust|TestParity' ./internal/cli/
	KITE_RUST_BIN=$(CURDIR)/$(RUST_BIN) \
		$(GO) test -count=1 -run 'TestTheRust' ./internal/serve/

# parity-web compares the admin as a browser sees it: status, redirect target,
# cache headers, content type and body bytes, path by path. Both binaries embed
# web/dist at compile time, so a build with no admin would make every path a 501.
# The fixture is staged before the build and removed afterwards, including when
# the test fails; a real admin, if one is present, is compared instead.
parity-web:
	@set -e; \
	restore() { rm -rf web/dist; git checkout -- web/dist 2>/dev/null || true; }; \
	if [ -f web/dist/index.html ]; then \
		echo "comparing the admin already in web/dist"; \
	else \
		trap restore EXIT; \
		mkdir -p web/dist/assets; \
		printf '<!doctype html><title>kite</title>\n' > web/dist/index.html; \
		printf 'console.log("admin");\n' > web/dist/assets/app-abc123.js; \
		printf 'body{color:#111}\n' > web/dist/assets/app-abc123.css; \
		printf '<svg xmlns="http://www.w3.org/2000/svg"></svg>\n' > web/dist/favicon.svg; \
		printf 'User-agent: *\n' > web/dist/robots.txt; \
	fi; \
	$(MAKE) build rust-build; \
	KITE_RUST_BIN=$(CURDIR)/$(RUST_BIN) \
		$(GO) test -count=1 -run TestTheRustServerServesTheSameAdmin ./web/
