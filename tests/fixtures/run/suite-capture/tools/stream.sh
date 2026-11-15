#!/bin/sh
# Runs relmap with the arguments it is handed and --json, and says how
# many records of each type the stream holds and of which type the last
# one is: a case can tell that a task was reported once and that the
# stream ends in its one summary.
relmap "$@" --json --no-evidence 2>/dev/null >stream.ndjson
echo "exit $?"
for type in task case suite summary; do
    echo "$type $(grep -c "^{\"type\":\"$type\"" stream.ndjson)"
done
echo "last $(tail -n 1 stream.ndjson | cut -c 1-17)"
