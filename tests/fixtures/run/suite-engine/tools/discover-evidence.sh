#!/bin/sh
# Runs a discovery with its evidence kept under the directory named,
# and prints what the evidence tree holds of it.
relmap discover --evidence "$1" >run.out 2>run.err
echo "exit $?"
run=$(ls "$1" | head -n 1)
echo "stderr: $(cat "$1/$run/discover/demo.scenarios/stderr")"
echo "stdout lines: $(($(wc -l <"$1/$run/discover/demo.scenarios/stdout")))"
grep -c '"type": "summary"' "$1/$run/run.json"
