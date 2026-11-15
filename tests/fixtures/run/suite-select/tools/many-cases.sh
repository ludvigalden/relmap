#!/bin/sh
# Makes 2000 cases whose ids are long enough that no one invocation
# can be handed all of them.
set -eu
long=$(printf '%0200d' 0)
mkdir -p "cases/d-$long"
i=0
while [ "$i" -lt 2000 ]; do
    echo "case $i" >"cases/d-$long/c-$long-$i.case"
    i=$((i + 1))
done
