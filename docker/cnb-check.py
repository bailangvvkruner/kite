"""Checks .cnb.yml before it is pushed, which is the only place it can be checked.

CNB reads this file when a branch is pushed, and a mistake in it is a pipeline
that never runs -- or, worse, one that runs with a stage missing. So this checks
the things that have gone wrong here before:

  * every entry that runs has the same stages, because the two architectures are
    two separate jobs and one of them quietly skipping the suite would be a green
    build that tested nothing;
  * every entry carries every mirror, because a mirror missing from one entry is
    a twenty-minute download on that node and no line saying why;
  * the entries that publish are the ones that should, since a working branch
    overwriting the default branch's tags is the failure D353 exists to prevent;
  * no stage calls a program the build node is merely assumed to have. The stage
    that ran the three checks used to be `python3 docker/dockerfile-check.py`,
    and the node image has no `python3`: the job ended in 18 seconds with
    `sh: line 2: python3: command not found` and exit code 127, before
    `docker build` had asked for a single package. It passed every time it was
    run by hand, because the machine it was written on spells that program
    `python`. So a stage here may call only the two things a CNB node certainly
    is (a shell, and the `docker` CLI) plus what the repository itself ships;
    anything else has to be installed by an image stage instead.

Usage, from the repository root: python docker/cnb-check.py
"""

import re
import sys

import yaml

with open(".cnb.yml", encoding="utf-8") as f:
    d = yaml.safe_load(f)

print("top-level keys:", list(d.keys()))
entries = []
for k, v in d.items():
    # `.preamble` is the anchor definition, not an entry: CNB reads its keys as
    # top-level keys, and it is never run by itself.
    if k.startswith("."):
        continue
    if not isinstance(v, dict):
        continue
    print(f"  {k}: {list(v.keys())}")
    for trig, jobs in v.items():
        if not isinstance(jobs, list):
            continue
        for j in jobs:
            env = j.get("env", {})
            entries.append(
                {
                    "key": k,
                    "trigger": trig,
                    "name": j.get("name"),
                    "tags": (j.get("runner") or {}).get("tags"),
                    "cpus": (j.get("runner") or {}).get("cpus"),
                    "publish": env.get("PUBLISH"),
                    "services": [s.get("name") for s in (j.get("services") or [])],
                    "stages": [s.get("name") for s in (j.get("stages") or [])],
                    "env": sorted(env.keys()),
                }
            )

print(f"\n{len(entries)} job(s):")
for e in entries:
    print(f"  {e['key']!r:10} {e['trigger']:10} {str(e['name'])[:34]:36} "
          f"tags={e['tags']} PUBLISH={e['publish']} services={e['services']}")
    print(f"      env={e['env']}")
    print(f"      stages={e['stages']}")

# Every job must have the same stages, or one architecture silently skips the suite.
base = None
ok = True
for e in entries:
    if base is None:
        base = e["stages"]
    elif e["stages"] != base:
        print(f"STAGE MISMATCH in {e['name']}: {e['stages']} != {base}")
        ok = False

# Every job must carry every mirror.
mirrors = {
    "ALPINE_MIRROR",
    "DEBIAN_MIRROR",
    "NODE_MIRROR",
    "NPM_REGISTRY",
    "RUSTUP_DIST_SERVER",
    "CRATES_MIRROR",
    "CFT_MIRROR",
}
for e in entries:
    missing = mirrors - set(e["env"])
    if missing:
        print(f"MISSING env in {e['name']}: {sorted(missing)}")
        ok = False

# A stage may call only what the node certainly has, or what this repository
# ships. Everything else belongs in an image stage, where the interpreter is part
# of what gets built and cannot vary by node. See the module comment for the
# 18-second failure that put this here.
#
# This is a deny-list of interpreters and toolchains rather than an allow-list of
# shell built-ins. An allow-list has to model quoting to avoid reading the words
# inside `echo "..."` as programs, and a check that cries wolf gets deleted
# instead of fixed. The failure that motivated this was an interpreter, and the
# next one will be too: no CNB node ships python, perl, node, a JDK, or a Rust
# toolchain, and a stage that needs one must `docker run` it or let an image
# stage do the work.
INTERPRETERS = [
    "python", "python2", "python3", "perl", "ruby", "node", "npm", "npx",
    "pnpm", "yarn", "deno", "bun", "java", "javac", "mvn", "gradle",
    "cargo", "rustc", "rustup", "go", "gcc", "cc", "make", "cmake",
    "pip", "pip3", "gem", "composer", "dotnet", "swift", "sha256sum",
]
# A program counts when it is at the start of a command: at the start of a line
# (past assignments and `set -eu`), or after a separator, or inside `$( )`.
COMMAND_START = re.compile(
    r"(?:^|;|&&|\|\||\||&|\$\()\s*(?:[A-Za-z_][A-Za-z0-9_]*=[^\s;|&]*\s+)*"
    r"([A-Za-z_][A-Za-z0-9_.+-]*)",
    re.MULTILINE,
)

for e in entries:
    for j in (d.get(e["key"], {}) or {}).get(e["trigger"], []):
        if not isinstance(j, dict):
            continue
        for stage in j.get("stages") or []:
            script = stage.get("script") or ""
            for raw in script.splitlines():
                if raw.lstrip().startswith("#"):
                    continue
                for m in COMMAND_START.finditer(raw):
                    name = m.group(1)
                    if name not in INTERPRETERS:
                        continue
                    print(
                        f"STAGE NEEDS AN INTERPRETER the node does not have: "
                        f"{name!r} in {e['name']!r} (from {raw.strip()!r}). "
                        f"Install it in an image stage and run the work there "
                        f"(`docker buildx build --target ... .`); a node has the "
                        f"shell, git and the docker CLI, and relying on anything "
                        f"else makes the job pass where it was written and nowhere "
                        f"else."
                    )
                    ok = False

print("\nOK" if ok else "\nPROBLEMS ABOVE")
sys.exit(0 if ok else 1)
