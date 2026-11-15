#!/bin/sh
# Interrupts a run whose engine ignores the request to end, and says how
# long the run took to end after the interrupt: the engine is killed
# when its action's grace is over, not before and not later.
set -u
relmap test --no-evidence --only demo.scenarios >run.out 2>run.err &
pid=$!
i=0
while [ ! -f started.txt ] && [ "$i" -lt 200 ]; do
    sleep 0.1
    i=$((i + 1))
done
sleep 0.5
began=$(date +%s)
kill -TERM "$pid"
wait "$pid"
echo "exit $?"
took=$(($(date +%s) - began))
if [ "$took" -le 3 ]; then
    echo "ended within 3 seconds"
fi
if [ "$took" -ge 7 ]; then
    echo "ended after 7 seconds or more"
fi
grep -o '; partial (interrupted); exit 3' run.err
