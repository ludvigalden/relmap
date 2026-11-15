#!/bin/sh
# Starts a run of two suites, the second of which hangs, kills relmap
# outright once the first has finished, and says what the run left;
# then runs again and shows that the next run names the dead one.
set -u
ev="$1"
relmap test --evidence "$ev" >run.out 2>run.err &
pid=$!
i=0
while [ ! -f started.txt ] && [ "$i" -lt 200 ]; do
    sleep 0.1
    i=$((i + 1))
done
sleep 0.3
kill -9 "$pid"
wait "$pid" 2>/dev/null
kill "$(cat started.txt)" 2>/dev/null
run=$(ls "$ev" | head -n 1)
dir="$ev/$run"
grep -c '"type":"case"' "$dir/journal.ndjson" | sed 's/^/journal case records: /'
if grep -q '"summary"' "$dir/run.json"; then echo "run.json HAS a summary"; else echo "run.json has no summary"; fi
cp variants/quick.kdl map/slow.kdl
relmap test --evidence "$ev" >next.out 2>next.err
echo "next exit $?"
grep -c "never finished" next.err | sed 's/^/next run names unfinished runs: /'
