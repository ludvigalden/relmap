#!/bin/sh
# What `relmap tools exec` adds to starting a tool.
#
#   sh tests/stress/exec-latency.sh BINDIR [CALLS]
#
# BINDIR holds the built `relmap` and `stub` (the fixture stub tool),
# e.g. `$CARGO_TARGET_DIR/release`. The script composes the fixture
# run/base with the layer run/exec in a directory of its own, with a
# store of its own, and times CALLS calls (default 200) of each way of
# running `stub --version`, the tool the host provides:
#
#   direct   the executable itself
#   hit      `relmap tools exec stub`, answered from the answer file
#   shim     the shim `relmap tools shims` wrote, found on PATH
#   miss     `relmap tools exec stub` with the answer file removed
#            first, so the map is read and the tool resolved (a tenth
#            of CALLS)
#
# It prints the mean of each in milliseconds and what a hit and a shim
# add to a direct call, and exits 1 when a hit adds 10 ms or more: the
# target is under 10 ms.
set -eu
bin=$1
calls=${2:-200}
here=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/relmap-exec-latency.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/home" "$work/bin"
cp -R "$here/tests/fixtures/run/base/." "$work/tree"
cp -R "$here/tests/fixtures/run/exec/." "$work/tree"
rm -rf "$work/tree/scenarios"
ln -s "$bin/relmap" "$work/bin/relmap"
ln -s "$bin/stub" "$work/bin/stub"
HOME=$work/home
XDG_CONFIG_HOME=$work/home/.config
PATH="$work/bin:$PATH"
export HOME XDG_CONFIG_HOME PATH
unset XDG_CACHE_HOME RELMAP_STORE
cd "$work/tree"
relmap tools shims --out "$work/shims" > /dev/null
relmap tools exec stub -- --version > /dev/null
answers=$(echo "$HOME"/.cache/relmap/store/v1/exec/co-*.json)

# Mean microseconds of N runs of a command.
mean() {
    n=$1
    shift
    start=$(date +%s%N)
    i=0
    while [ "$i" -lt "$n" ]; do
        "$@" > /dev/null
        i=$((i + 1))
    done
    end=$(date +%s%N)
    echo $(((end - start) / n / 1000))
}
miss() {
    rm -f "$answers"
    relmap tools exec stub -- --version
}
ms() { awk -v us="$1" 'BEGIN { printf "%.2f", us / 1000 }'; }

direct=$(mean "$calls" "$work/bin/stub" --version)
hit=$(mean "$calls" relmap tools exec stub -- --version)
shim=$(PATH="$work/shims:$PATH" mean "$calls" stub --version)
missed=$(mean $((calls / 10 + 1)) miss)
echo "direct $(ms "$direct") ms"
echo "hit    $(ms "$hit") ms  (+$(ms $((hit - direct))) ms)"
echo "shim   $(ms "$shim") ms  (+$(ms $((shim - direct))) ms)"
echo "miss   $(ms "$missed") ms"
if [ $((hit - direct)) -ge 10000 ]; then
    echo "a hit adds 10 ms or more"
    exit 1
fi
