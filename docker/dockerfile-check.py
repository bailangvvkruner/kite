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
    # ...or binds one as a loop variable, with `while read -r name`.
    #
    # Left out of this set, `find ... | while read -r file; do cat "$file"; done`
    # reads as a build argument that was never declared, and the checker rejects
    # a layer that is correct. A checker that is wrong about correct input is
    # worse than no checker: it teaches the reader to add an ARG that means
    # nothing, or to stop reading its output.
    for match in re.finditer(
            r"\bread\b(?:\s+-[A-Za-z]+)*\s+([A-Za-z_][A-Za-z0-9_]*)", body):
        stage.shell.add(match.group(1))
    # `read` with no name stores the line in REPLY, so a `read` without a name
    # is still a declaration of one variable.
    for match in re.finditer(r"\bread\b(?:\s+-[A-Za-z]+)*\s*(?:;|\||$)", body):
        stage.shell.add("REPLY")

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

# --- the files the build reaches for outside `rust/` -------------------------
#
# These are resolved by the compiler and by build.rs, not by the builder, so a
# path that leaves `rust/` is invisible to every `COPY` source check above: the
# COPY is `rust/`, and the missing file is inside it as far as the Dockerfile can
# tell. That is how the image build got all the way to compiling kite-index and
# then died with `couldn't read crates/kite-index/src/../../../../internal/index/schema.sql`,
# five minutes in, on a file that exists in every checkout.
#
# So resolve them here instead, the way the kernel would: `rust/` becomes /src,
# so a path is normalised against the image rather than counted by hand.
#
#   /src/crates/kite-index/src/../../../../internal/... -> /internal/...
#   /src/crates/kite-cli/../../../web/dist              -> /web/dist
#
# and a COPY destination is read the same way, relative to the WORKDIR in force:
#
#   COPY internal/ ../internal/    -> /internal     ok
#   COPY ...       ./web/dist      -> /src/web/dist not /web/dist -- and this one
#                                                  builds fine and ships a binary
#                                                  with no admin
#
# That last line is the reason this check covers web/dist now instead of skipping
# it. Every path gets the same treatment: work out where it lands, work out where
# the COPY lands it, and require the two to agree.
EMBED = re.compile(r'include_(?:str|bytes)!\s*\(\s*"([^"]+)"')
# `env!("CARGO_MANIFEST_DIR")` then `.join("...")`, quotes and closing parens
# included, since a looser pattern silently matches nothing and reads as "no
# paths leave rust/, which is the one answer that must never be wrong.
BUILD_RS = re.compile(
    r'env!\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*\)?\s*\.join\(\s*"([^"]+)"'
)
IMAGE_ROOT = "/src"  # the WORKDIR the `rust/` tree is copied into


def image_path(relative_to_src, extra):
    """Where a path lands in the image, `..` included."""
    return os.path.normpath(os.path.join(IMAGE_ROOT, relative_to_src, extra)).replace("\\", "/")


# Every directory some COPY lands, as an absolute image path, per stage.
#
# Per stage matters: the check stage has `COPY . ./`, which puts the whole
# repository at /src and would appear to cover every path below it. It is a
# different stage; its filesystem never reaches the build. Reading the COPYs
# stage-blind is how `COPY ... ./web/dist` first passed this check.
stage_of = {}
index = -1
for number, body in instructions:
    if body.split()[0].upper() == "FROM":
        index += 1
    stage_of[number] = index

landed = {}
for number, body in instructions:
    text = " ".join(body.split())
    if not re.match(r"(?i)^COPY\s", text):
        continue
    rest = text[4:].strip()
    while True:
        flag = re.match(r"--from=\S+\s+", rest)
        if not flag:
            break
        rest = rest[flag.end() :].strip()
    try:
        parts = shlex.split(rest)
    except ValueError:
        parts = rest.split()
    if len(parts) >= 2:
        landed.setdefault(stage_of[number], set()).add(image_path("", parts[-1]))


if os.path.isdir("rust/crates"):
    repo = os.path.abspath(".")
    rust_root = os.path.join(repo, "rust", "crates")
    # The stage the Rust tree is built in is the one that copies it in, and the
    # paths below are only meaningful there.
    rust_stages = {
        stage_of[number]
        for number, body in instructions
        if re.match(r"(?i)^COPY\s+rust/\s", " ".join(body.split()))
    }
    if len(rust_stages) != 1:
        problems.append(
            f"expected exactly one stage to COPY rust/, found {sorted(rust_stages)}"
        )
    rust_stage = rust_stages.pop() if len(rust_stages) == 1 else None
    here = landed.get(rust_stage, set())
    seen = set()
    for root, dirs, files in os.walk(rust_root):
        dirs[:] = [d for d in dirs if d != "target"]
        for name in sorted(files):
            if not name.endswith(".rs"):
                continue
            path = os.path.join(root, name)
            try:
                source = open(path, encoding="utf-8").read()
            except UnicodeDecodeError:
                continue
            found = [m.group(1) for m in EMBED.finditer(source)]
            # build.rs joins the path in pieces, so read the literal it joins.
            # A build.rs path is a directory it walks, not a file either macro
            # is given, and that is why a missing one is quiet -- see below.
            walked = [m.group(1) for m in BUILD_RS.finditer(source)]
            found += walked
            for rel in found:
                from_build_rs = rel in walked
                target = os.path.normpath(os.path.join(root, rel))
                if not os.path.exists(target) and not from_build_rs:
                    # A missing `include_str!` target is a hard error, so this is
                    # a broken build context.
                    problems.append(
                        f"{os.path.relpath(path, repo)} reaches for a file that is not in "
                        f"the tree: {rel}"
                    )
                    continue
                if target.startswith(rust_root + os.sep):
                    continue
                # Where it lands once `rust/` is /src. `rust/` itself is /src, so
                # the base is the repository, not `rust/crates` -- a path from
                # `crates/<crate>/src` and one from `crates/<crate>` differ by a
                # level, which is exactly the mistake `./web/dist` was.
                inside = os.path.relpath(root, os.path.join(rust_root, "..")).replace(
                    "\\", "/"
                )
                lands_at = image_path(inside, rel)
                # build.rs names a directory (`web/dist`) and `include_str!` names
                # a file. Both are satisfied by a COPY that lands the path itself
                # or a parent of it, so ask for the directory either way.
                directory = lands_at if from_build_rs else lands_at.rsplit("/", 1)[0]
                if (directory, rel) in seen:
                    continue
                seen.add((directory, rel))
                # A COPY may land a parent of the directory that holds the file:
                # `COPY themes/ ../themes/` covers /themes/default/theme.yaml.
                covered = any(
                    directory == where or directory.startswith(where.rstrip("/") + "/")
                    for where in here
                )
                if covered:
                    continue
                if from_build_rs and not os.path.exists(target):
                    # Not a build failure, and that is the whole point of D377:
                    # `collect()` reads an unreadable directory as an empty one,
                    # so the crate compiles and ships without the admin -- an
                    # eleven-megabyte-lighter binary that says `this build has no
                    # admin` on stderr and keeps serving. A COPY that lands the
                    # directory is the only thing that makes it true, so say the
                    # COPY is what is missing, not the files.
                    problems.append(
                        f"{os.path.relpath(path, repo)} walks {rel}, and no COPY puts "
                        f"anything at {directory}: the build would silently embed "
                        f"nothing there."
                    )
                else:
                    problems.append(
                        f"{os.path.relpath(path, repo)} reaches {rel}, which "
                        f"`rust/` being /src resolves to {lands_at}. No COPY lands "
                        f"{directory} there."
                    )

if problems:
    print("\nproblems:")
    for problem in problems:
        print(f"  {problem}")
    sys.exit(1)

print("\nno problems")
print("pre-FROM ARGs:", sorted(pre_from))
print("variables read:", sorted(v for v in variables if v in BUILTIN or len(v) > 3)[:40])
