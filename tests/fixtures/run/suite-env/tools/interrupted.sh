#!/bin/sh
# Starts a test run of the three timed suites and interrupts it once its
# first engine has started: a run that never finished green.
relmap test --only demo.first --only demo.second --only demo.third --max-tools 1 \
    >interrupted.out 2>interrupted.err &
run=$!
i=0
while ! grep -q start order.log 2>/dev/null && [ "$i" -lt 100 ]; do
    sleep 0.1
    i=$((i + 1))
done
kill -INT "$run"
wait "$run"
echo "interrupted exit $?" >interrupted.exit
