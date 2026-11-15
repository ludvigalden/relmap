#!/bin/sh
# The fixture engine: writes the records a case put in records/current
# to the file it is handed first, and what else it was handed, one unit
# per line, to handed.txt.
out="$1"
shift
: >handed.txt
for unit in "$@"; do
    echo "$unit" >>handed.txt
done
if [ -f records/current ]; then
    cat records/current >"$out"
fi
if [ -f records/exit ]; then
    exit "$(cat records/exit)"
fi
