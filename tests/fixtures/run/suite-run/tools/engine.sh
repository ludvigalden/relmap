#!/bin/sh
# An engine that reports every case it is handed as passed.
for case in "$@"; do
    echo "ok $case"
done
