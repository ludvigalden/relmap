#!/bin/sh
# Signal-path stress test for the run verbs.
#
#   sh tests/stress/signals.sh BINDIR [RUNS] [PARALLEL]
#
# BINDIR holds the built `relmap` and `stub` (the fixture stub tool),
# e.g. `$CARGO_TARGET_DIR/release`. Each of RUNS runs (default 40, at
# most PARALLEL at once, default 8) composes the fixture run/base with
# the layer run/interrupt in a directory of its own, starts
# `relmap check` with a TMPDIR of its own, waits until the slow task has
# started, and sends it SIGINT, SIGTERM or SIGHUP after a random delay
# (half of the runs get a second signal soon after the first). Beside
# every run a sentinel process, in a process group of its own and no
# child of relmap, logs any signal it receives.
#
# Afterwards the script checks that every run exited 3, that no
# sentinel received a signal, that no process is still alive in a run's
# directory (Linux: read from /proc), and that no scratch root is left under any
# run's TMPDIR. It prints one line per failure and a summary, and exits
# 1 on any failure.
set -u
bin=$1
runs=${2:-40}
parallel=${3:-8}
here=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/relmap-signals.XXXXXX")
PATH="$bin:$PATH"
export PATH
fail=0

one() {
    n=$1
    dir=$work/run$n
    mkdir -p "$dir/tmp" "$dir/home"
    cp -R "$here/tests/fixtures/run/base/." "$dir/tree"
    cp -R "$here/tests/fixtures/run/interrupt/." "$dir/tree"
    # The sentinel: its own session and group, logging what reaches it.
    # shellcheck disable=SC2016
    setsid sh -c 'for s in INT TERM HUP; do trap "echo $s >> \"$1\"" $s; done; while :; do sleep 1; done' sentinel "$dir/sentinel.log" &
    sentinel=$!
    (
        cd "$dir/tree" || exit 1
        HOME=$dir/home TMPDIR=$dir/tmp XDG_CONFIG_HOME=$dir/home/.config \
            exec relmap check > "$dir/out" 2> "$dir/err"
    ) &
    pid=$!
    waited=0
    while [ ! -e "$dir/tree/started.marker" ] && [ $waited -lt 200 ]; do
        sleep 0.05
        waited=$((waited + 1))
    done
    case $((n % 3)) in
        0) sig=INT ;;
        1) sig=TERM ;;
        *) sig=HUP ;;
    esac
    sleep "0.$((n % 7))"
    kill -s "$sig" "$pid" 2>/dev/null
    if [ $((n % 2)) -eq 0 ]; then
        sleep 0.1
        kill -s "$sig" "$pid" 2>/dev/null
    fi
    wait "$pid"
    echo $? > "$dir/exit"
    # Give a stray child the time to show itself, then take the
    # sentinel's log before ending it (with a signal it cannot log).
    sleep 2
    touch "$dir/sentinel.log"
    cp "$dir/sentinel.log" "$dir/sentinel.seen"
    kill -s KILL "$sentinel" 2>/dev/null
}

n=0
while [ $n -lt "$runs" ]; do
    batch=0
    while [ $batch -lt "$parallel" ] && [ $n -lt "$runs" ]; do
        one $n &
        n=$((n + 1))
        batch=$((batch + 1))
    done
    wait
done

n=0
while [ $n -lt "$runs" ]; do
    dir=$work/run$n
    code=$(cat "$dir/exit" 2>/dev/null)
    if [ "$code" != 3 ]; then
        echo "run$n: exit ${code:-none}, expected 3"
        fail=1
    fi
    if [ -s "$dir/sentinel.seen" ]; then
        echo "run$n: the sentinel received $(tr '\n' ' ' < "$dir/sentinel.seen")"
        fail=1
    fi
    if [ -e "$dir/tree/late.marker" ]; then
        echo "run$n: the slow task outlived the run"
        fail=1
    fi
    left=$(find "$dir/tmp" -mindepth 2 -maxdepth 2 -name 'run-*' 2>/dev/null | wc -l)
    if [ "$left" -ne 0 ]; then
        echo "run$n: $left scratch root(s) left"
        fail=1
    fi
    n=$((n + 1))
done
# What still runs in a run's directory was started by relmap there.
alive=0
for proc in /proc/[0-9]*; do
    cwd=$(readlink "$proc/cwd" 2>/dev/null) || continue
    case $cwd in
        "$work"/*)
            echo "still alive: ${proc#/proc/} in $cwd: $(tr '\0' ' ' < "$proc/cmdline" 2>/dev/null)"
            alive=$((alive + 1))
            ;;
    esac
done
if [ "$alive" -ne 0 ]; then
    fail=1
fi
echo "signals: runs=$runs parallel=$parallel failed=$fail"
[ $fail -eq 0 ] && rm -rf "$work"
exit $fail
