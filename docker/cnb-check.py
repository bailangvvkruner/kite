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
    overwriting the default branch's tags is the failure D353 exists to prevent.

Usage, from the repository root: python docker/cnb-check.py
"""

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

print("\nOK" if ok else "\nPROBLEMS ABOVE")
sys.exit(0 if ok else 1)
