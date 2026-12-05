#!/bin/sh
# Answers one question before the suite is allowed to run: does this browser
# start here?
#
# WHY. The arm64 node failed all 21 tests twice, on two different commits, and
# both times the reason was the same shape:
#
#     Received signal 11 SEGV_MAPERR 000000000000
#     FATAL:...gpu_data_manager_impl_private.cc:417] GPU process isn't usable.
#     Goodbye.
#     Error: browserType.launch: Target page, context or browser has been closed
#
# Nine of those in one run, once per launch. Not one test failed on an
# assertion: the browser never got far enough to be asked anything. Adding
# `--disable-gpu --disable-software-rasterizer` changed nothing -- the GPU
# process still crashes and still takes the launch with it -- which means the
# flags were never the fix and the shape was being read too literally.
#
# So this script does not guess. It starts the browser once, on this node, and
# prints what the kernel and the browser say about each other: the kernel
# release and its mmap randomisation, the CPU, and the browser's own
# `--version` under three different flag sets. The point is to make the next
# failure name its cause instead of needing a screenshot of a dashboard to read.
#
# `--version` is the shortest launch there is. A browser that cannot answer it
# cannot answer anything, and it fails in seconds rather than after a suite.
#
# Exit status: 0 if the browser starts with the flags the suite uses. Anything
# else stops the build here, naming what did not work, rather than spending ten
# minutes failing twenty-one tests with one cause.
set -eu

bin=${1:?usage: browsers-preflight.sh <path to chrome-headless-shell>}

echo "the kernel this runs on"
uname -a
echo "  release:        $(uname -r)"
echo "  machine:        $(uname -m)"
for knob in /proc/sys/vm/mmap_rnd_bits /proc/sys/vm/mmap_rnd_compat_bits; do
    if [ -r "$knob" ]; then
        echo "  $(basename "$knob"): $(cat "$knob")"
    fi
done
echo "  cpus:           $(nproc)"
echo "  memory:         $(awk '/MemTotal/ {printf "%d MiB\n", $2/1024}' /proc/meminfo)"
if [ -r /proc/self/status ]; then
    echo "  seccomp:        $(awk '/Seccomp:/ {print $2}' /proc/self/status)"
fi
# Whether this container may create the namespaces a sandbox needs. Read from
# the kernel's own view of itself, so it is the answer this node gives rather
# than the answer a distribution's default gives.
if [ -r /proc/sys/kernel/unprivileged_userns_clone ]; then
    echo "  userns_clone:   $(cat /proc/sys/kernel/unprivileged_userns_clone)"
fi
echo

echo "the browser"
"$bin" --version || echo "  --version failed"
echo

# Three launches, same shortest question each time. If the first fails and the
# third works, the fix is the flags; if all three fail the same way, it is the
# browser and the node, and no flag is going to help.
try() {
    label=$1
    shift
    printf '  %-28s ' "$label"
    if out=$("$bin" "$@" --version 2>&1); then
        echo "ok -- $out"
        return 0
    else
        code=$?
        echo "FAILED (exit $code)"
        echo "$out" | sed 's/^/      /'
        return 1
    fi
}

echo "can it answer --version under three flag sets?"
bare=0
try "bare" || bare=$?
nogpu=0
try "--disable-gpu" --disable-gpu || nogpu=$?
suite=0
try "the suite's own flags" \
    --no-sandbox --disable-gpu --disable-software-rasterizer || suite=$?

echo
if [ "$suite" -ne 0 ]; then
    cat >&2 <<'EOF'
the browser cannot start on this node with the flags the suite uses.

That is not a test failure and running the suite would only reproduce it
twenty-one times. The lines above are the node's kernel, its mmap
randomisation, and what the browser said; the suite needs a browser that
answers --version, and this node does not have one.
EOF
    exit 1
fi

# A pass at the shortest question is not a pass at the suite, but a failure
# here is decisive and a pass here is cheap. Said plainly so nobody reads more
# into it than it earns.
echo "the browser answers --version; the suite runs next"
