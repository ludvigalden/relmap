#!/bin/sh
# An engine that takes its first seconds where its tool's cache holds
# nothing of its own yet and its second once it does, logging to
# order.log when it starts and when it ends; it leaves its file in the
# cache, then reports each case as passed.
name="$1"
cold="$2"
warm="$3"
shift 3
if [ -e "$DEMO_WORK/$name" ]; then
    seconds="$warm"
else
    seconds="$cold"
fi
stub hold order.log "$name" "$seconds"
touch "$DEMO_WORK/$name"
for case in "$@"; do
    echo "ok $case"
done
