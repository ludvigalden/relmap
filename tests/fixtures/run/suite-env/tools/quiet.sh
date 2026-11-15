#!/bin/sh
# A precondition that counts its runs and holds while nothing is noisy.
runs=0
[ -f checks.log ] && runs=$(wc -l < checks.log)
echo "check $((runs + 1))" >> checks.log
if [ -f noisy ]; then
    echo "the host is noisy" >&2
    exit 1
fi
