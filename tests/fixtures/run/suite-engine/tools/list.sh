#!/bin/sh
# The discovery of the fixture engine: prints the listing a case put in
# listing/current, and adds a line to spawned.txt each time it runs, so
# a case can tell whether, and how often, a discovery was started. A
# second run prints listing/second where a case put one. A case can
# also make it slow, fail, or write a file of the tree.
runs=0
if [ -f spawned.txt ]; then
    runs=$(wc -l <spawned.txt)
fi
runs=$((runs + 1))
echo "run $runs" >>spawned.txt
if [ -f listing/sleep ]; then
    sleep "$(cat listing/sleep)"
fi
if [ -f listing/writes ]; then
    echo "written by the discovery" >"$(cat listing/writes)"
fi
if [ -f listing/second ] && [ "$runs" -gt 1 ]; then
    cat listing/second
else
    cat listing/current
fi
echo "listed for protocols ${RELMAP_CASES_PROTOCOLS:-unset}" >&2
if [ -f listing/exit ]; then
    exit "$(cat listing/exit)"
fi
