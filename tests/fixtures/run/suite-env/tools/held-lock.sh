#!/bin/sh
# Starts a run whose engine holds on until it is released, and while it
# is going starts a second run of the same suite: in this checkout, or
# in a copy of it at the directory given. Says what the second run came
# to, whether it waited, and whom it named as the holder.
set -u
other="${1:-.}"
if [ "$other" != . ]; then
    mkdir -p "$other"
    cp -R cases plain map tools "$other"/
    : > "$other/release"
fi
relmap test --no-evidence --only demo.scenarios >first.out 2>first.err &
first=$!
i=0
while [ ! -f started.txt ] && [ "$i" -lt 200 ]; do
    sleep 0.1
    i=$((i + 1))
done
began=$(date +%s)
(cd "$other" && relmap test --json --no-evidence --only demo.scenarios) >second.out 2>second.err
echo "second exit $?"
if [ $(($(date +%s) - began)) -lt 10 ]; then
    echo "second did not wait"
fi
if grep -q "is held by pid $first running demo.scenarios@. in" second.out; then
    echo "second names the holder"
fi
if grep -q "keeps out other relmap runs of this user, nothing else" second.out; then
    echo "second states what a lock does not keep out"
fi
grep -o 'error\[RELMAP-EXE[0-9]*\]' second.err | sort -u
grep -o '"status":"not-run","reason":"[a-z-]*"' second.out | sort -u
: > release
wait "$first"
echo "first exit $?"
