#!/bin/sh
# An engine that writes a megabyte to stderr and then fails without a
# verdict.
i=0
while [ "$i" -lt 16384 ]; do
    echo "boot: waiting for the stack to come up, attempt number $i ......" >&2
    i=$((i + 1))
done
echo "boot: the stack did not come up: port 18600 is taken" >&2
exit 3
