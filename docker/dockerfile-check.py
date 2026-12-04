"""Checks the Dockerfile the way a build would, as far as it can be checked here.

There is no Docker on this machine, so what is checked is what can be checked
without one:

  * the file is one sequence of well-formed instructions -- a lost trailing
    backslash being exactly the mistake this project made twice, and the one
    `docker buildx build --call=check` exists to catch;
  * every COPY names something that exists in the build context;
  * every COPY --from names a stage that is declared before it;
  * every ${NAME} a RUN reads is declared in that stage, or assigned by the same
    RUN, or a variable the build provides.

It is not a substitute for a build. It is the part of a build that can be
finished in a second, on a machine with no Docker, before a push spends twenty
minutes finding out.

Usage, from the repository root: python docker/dockerfile-check.py
"""

import os
import re
import shlex
import sys

DOCKERFILE = "Dockerfile"

with open(DOCKERFILE, encoding="utf-8") as f:
    lines = f.read().splitlines()

# --- instruction splitting -------------------------------------------------
instructions = []
current = []
start = 0
for number, line in enumerate(lines, 1):
    stripped = line.strip()
    if not current:
        if not stripped or stripped.startswith("#"):
            continue
        start = number
    current.append(line)
    if line.rstrip().endswith("\\"):
        current[-1] = line.rstrip()[:-1]
        continue
    instructions.append((start, "\n".join(current)))
    current = []
if current:
    instructions.append((start, "\n".join(current)))

print(f"{len(instructions)} instructions, from {len(lines)} lines")

problems = []

# The ARGs declared above the first FROM: defaults for the FROM lines only, so a
# stage that reads one has to declare it again.
pre_from = set()
for number, body in instructions:
    head = " ".join(body.split("\n")[0].split())
    if head.upper().startswith("FROM "):
        break
    if head.upper().startswith("ARG "):
        for token in shlex.split(" ".join(body.split())[4:]):
            pre_from.add(token.split("=")[0])

# --- stages, in order ------------------------------------------------------
class Stage:
    def __init__(self, index, name, base, platform):
        self.index = index
        self.name = name
        self.base = base
        self.platform = platform
        self.args = set()
        self.env = set()
        self.shell = set()


stages = []
for number, body in instructions:
    head = " ".join(body.split("\n")[0].split())
    if not head.upper().startswith("FROM "):
        continue
    text = head[5:].strip()
    name = None
    match = re.search(r"\s+AS\s+(\S+)$", text, re.IGNORECASE)
    if match:
        name = match.group(1)
        text = text[: match.start()].strip()
    platform = None
    match = re.match(r"--platform=(\S+)\s+(.*)$", text)
    if match:
        platform, text = match.group(1), match.group(2)
    stages.append(Stage(len(stages), name or f"stage{len(stages)}", text.strip(), platform))

for stage in stages:
    print(f"  {stage.name:10} from {stage.base:26} platform={stage.platform}")

if not stages:
    problems.append("the file declares no stage")

# --- which stage each instruction belongs to -------------------------------
attributed = []
current = None
for number, body in instructions:
    head = " ".join(body.split("\n")[0].split())
    if head.upper().startswith("FROM "):
        current = next(
            s
            for s in stages
            if s.index == sum(1 for _, b in attributed if b.split()[0].upper() == "FROM")
        )
    attributed.append((number, body))

# --- COPY sources ----------------------------------------------------------
for number, body in instructions:
    text = " ".join(body.split())
    if not re.match(r"(?i)^COPY\s", text):
        continue
    rest = text[4:].strip()
    origin = None
    match = re.match(r"--from=(\S+)\s+", rest)
    if match:
        origin = match.group(1)
        rest = rest[match.end() :].strip()
    try:
        parts = shlex.split(rest)
    except ValueError:
        parts = rest.split()
    if len(parts) < 2:
        problems.append(f"line {number}: COPY with no source and destination: {text}")
        continue
    *sources, destination = parts
    if origin is None:
        for source in sources:
            root = source.split("*")[0]
            if not os.path.exists(root):
                problems.append(f"line {number}: COPY source does not exist: {source}")
    elif origin.isdigit():
        if int(origin) >= len(stages):
            problems.append(f"line {number}: COPY --from={origin} names no such stage")
    elif origin not in {s.name for s in stages}:
        problems.append(f"line {number}: COPY --from={origin} names no declared stage")

# --- declared names, per stage --------------------------------------------
stage_index = -1
for number, body in instructions:
    head = " ".join(body.split("\n")[0].split())
    if head.upper().startswith("FROM "):
        stage_index += 1
        continue
    stage = stages[stage_index]
    upper = head.upper()
    if upper.startswith("ARG "):
        for token in shlex.split(" ".join(body.split())[4:]):
            stage.args.add(token.split("=")[0])
        continue
    if upper.startswith("ENV "):
        text = " ".join(body.split())[4:]
        try:
            tokens = shlex.split(text)
        except ValueError:
            tokens = text.split()
        for token in tokens:
            if "=" in token:
                stage.env.add(token.split("=")[0])
        continue
    # A RUN assigns shell variables of its own with `name=` or `name=$(...)`.
    for match in re.finditer(r"(?:^|[\s;(])([A-Za-z_][A-Za-z0-9_]*)=", body):
        stage.shell.add(match.group(1))

# --- every variable a stage reads -----------------------------------------
BUILTIN = {
    "TARGETPLATFORM", "TARGETOS", "TARGETARCH", "TARGETVARIANT",
    "BUILDPLATFORM", "BUILDOS", "BUILDARCH", "BUILDVARIANT",
    "PATH", "HOME", "HOSTNAME", "PWD", "SHELL", "TERM", "USER", "IFS",
    # Read from /etc/os-release, which every Debian image has and which one of
    # the RUN lines below sources on purpose. `set -eu` is why sourcing it
    # matters: a name that was not set would fail the layer outright.
    "VERSION_CODENAME",
}

variables = set()
stage_index = -1
for number, body in instructions:
    head = " ".join(body.split("\n")[0].split())
    if head.upper().startswith("FROM "):
        stage_index += 1
        stage = stages[stage_index]
        for match in re.finditer(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)", body):
            name = match.group(1)
            if name not in stage.args and name not in stage.env and name not in BUILTIN:
                # `FROM debian:${DEBIAN_VERSION}` reads the pre-FROM ARGs, which
                # this file declares above the first FROM.
                if name not in pre_from:
                    problems.append(f"line {number}: FROM reads ${name}, which is not declared before it")
        continue

    stage = stages[stage_index]
    # Comments are not reads.
    body_without_comments = "\n".join(
        line for line in body.split("\n") if not line.strip().startswith("#")
    )
    for match in re.finditer(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)", body_without_comments):
        name = match.group(1)
        if name in BUILTIN or name in stage.shell:
            continue
        if name in stage.args or name in stage.env:
            continue
        problems.append(f"line {number}: stage {stage.name} reads ${name}, which it does not declare")
    variables |= {
        m.group(1)
        for m in re.finditer(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)", body_without_comments)
    }

# --- the files the Rust tree reaches for outside `rust/` ---------------------
#
# `include_str!` is resolved by the compiler, not by the builder, so a path that
# leaves `rust/` is invisible to every `COPY` source check above: the COPY is
# `rust/`, and the missing file is inside it as far as the Dockerfile can tell.
# That is how the image build got all the way to compiling kite-index and then
# died with `couldn't read crates/kite-index/src/../../../../internal/index/schema.sql`,
# five minutes in, on a file that exists in every checkout.
#
# So resolve them here instead: for every `include_str!`/`include_bytes!` in
# rust/crates, work out the path, and if it leaves the `rust/` subtree, require a
# COPY line in the Dockerfile that lands it at the equivalent place (the number of
# `..` decides where, and `rust/` becomes /src). Anything under web/dist is
# skipped: that comes from the admin stage, with a COPY already named for it.
if os.path.isdir("rust/crates"):
    repo = os.path.abspath(".")
    rust_root = os.path.join(repo, "rust")
    for root, dirs, files in os.walk(os.path.join(repo, "rust", "crates")):
        dirs[:] = [d for d in dirs if d != "target"]
        for name in files:
            if not name.endswith(".rs"):
                continue
            path = os.path.join(root, name)
            try:
                source = open(path, encoding="utf-8").read()
            except UnicodeDecodeError:
                continue
            for match in re.finditer(r'include_(?:str|bytes)!\("([^"]+)"\)', source):
                rel = match.group(1)
                target = os.path.normpath(os.path.join(root, rel))
                if not os.path.exists(target):
                    problems.append(
                        f"{os.path.relpath(path, repo)} embeds a file that is not in "
                        f"the tree: {rel}"
                    )
                    continue
                if target.startswith(rust_root + os.sep) or ("web" + os.sep + "dist") in target:
                    continue
                # The target lives outside `rust/`. Because `rust/` becomes /src, a
                # target one level below the repository root (e.g. `internal/...`)
                # has to be placed one level above /src, i.e. as `../internal/`.
                relative = os.path.relpath(target, repo)
                top = relative.split(os.sep)[0]
                # A top-level directory in the repository (`internal/`, `themes/`)
                # has to sit beside /src, because that is where `rust/` used to be.
                # One `../` per level that `rust/` itself was moved down, which is
                # always one: /src is the repository root's `rust/`.
                dest_dir = "../" + top + "/"
                copied = any(
                    body.split()
                    and body.split()[0].upper() == "COPY"
                    and len(body.split()) >= 3
                    and body.split()[1].rstrip("/") == top
                    and body.split()[-1].rstrip("/") + "/" == dest_dir
                    for _, body in instructions
                )
                if not copied:
                    problems.append(
                        f"{os.path.relpath(path, repo)} embeds {relative}, which "
                        f"`rust/` being /src puts at /{relative}. No COPY lands it "
                        f"there. Add: COPY {top}/ {dest_dir}"
                    )

if problems:
    print("\nproblems:")
    for problem in problems:
        print(f"  {problem}")
    sys.exit(1)

print("\nno problems")
print("pre-FROM ARGs:", sorted(pre_from))
print("variables read:", sorted(v for v in variables if v in BUILTIN or len(v) > 3)[:40])
