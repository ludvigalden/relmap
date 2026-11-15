#!/bin/sh
# An engine that takes a while, logging when it starts and when it
# ends, and then reports each case as passed.
name="$1"
shift
stub hold overlap.log "$name" 0.6
for case in "$@"; do
    echo "ok $case"
done
