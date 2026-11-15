#!/bin/sh
# An engine that says it has started and runs until the file `release`
# exists, then reports each case as passed.
: > started.txt
i=0
while [ ! -f release ] && [ "$i" -lt 300 ]; do
    sleep 0.1
    i=$((i + 1))
done
for case in "$@"; do
    echo "ok $case"
done
