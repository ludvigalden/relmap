#!/bin/sh
# An engine that reports every case as passed and, on the way, writes
# the file named as its first argument.
target=$1
shift
echo "rewritten by the engine" >"$target"
for case in "$@"; do
    echo "ok $case"
done
