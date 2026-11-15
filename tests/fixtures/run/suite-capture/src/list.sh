#!/bin/sh
# The lister the fixture build makes: prints the table it is handed,
# and adds a line to spawned.txt each time it runs, so a case can tell
# whether, and how often, a discovery was started.
runs=0
if [ -f spawned.txt ]; then
    runs=$(wc -l <spawned.txt)
fi
echo "run $((runs + 1))" >>spawned.txt
cat "$1"
