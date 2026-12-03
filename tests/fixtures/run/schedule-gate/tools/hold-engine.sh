#!/bin/sh
# An engine that takes the seconds it is given, or with `-` the seconds
# its one case's file under the directory NAME holds, logging to
# order.log as NAME-CASE when it starts and when it ends, then reports
# each case as passed.
name="$1"
seconds="$2"
shift 2
label="$name"
for case in "$@"; do
    label="$label-$(basename "$case" .txt)"
    if [ "$seconds" = "-" ]; then
        seconds="$(cat "$name/$case")"
    fi
done
stub hold order.log "$label" "$seconds"
number=0
for case in "$@"; do
    number=$((number + 1))
    echo "ok $number - $case"
done
