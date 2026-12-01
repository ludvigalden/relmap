#!/bin/sh
# An engine that takes the seconds it is given, logging to order.log
# when it starts and when it ends, then reports each case: as failed
# where the file `failing` names it, else as passed.
name="$1"
seconds="$2"
shift 2
stub hold order.log "$name" "$seconds"
code=0
for case in "$@"; do
    if [ -f failing ] && grep -qx "$case" failing; then
        echo "FAILED $case"
        code=1
    else
        echo "ok $case"
    fi
done
exit "$code"
