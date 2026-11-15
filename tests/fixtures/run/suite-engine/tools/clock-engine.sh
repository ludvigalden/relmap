#!/bin/sh
# An engine whose cases share a clock for as long as one invocation
# lasts: a/two.case needs it unmoved, and every case moves it. Handed
# a/two.case after another case, it fails it.
out="$1"
shift
moved=0
count=0
: >"$out"
for unit in "$@"; do
    count=$((count + 1))
    echo "{\"type\":\"case-start\",\"id\":\"$unit\"}" >>"$out"
    if [ "$unit" = "a/two.case" ] && [ "$moved" = 1 ]; then
        echo "{\"type\":\"case\",\"id\":\"$unit\",\"status\":\"failed\",\"checks\":1,\"detail\":\"the clock had moved\"}" >>"$out"
    else
        echo "{\"type\":\"case\",\"id\":\"$unit\",\"status\":\"passed\",\"checks\":1}" >>"$out"
    fi
    moved=1
done
echo "{\"type\":\"end\",\"dispatched\":$count,\"terminal\":$count}" >>"$out"
