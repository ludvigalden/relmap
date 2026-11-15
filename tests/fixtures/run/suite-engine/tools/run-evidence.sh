#!/bin/sh
# Runs the suite with its evidence kept under the directory named, and
# prints what the tree holds of the discovery and of the batch's
# records.
relmap test --evidence "$1" >run.out 2>run.err
echo "exit $?"
run=$(ls "$1" | head -n 1)
echo "discovery stderr: $(cat "$1/$run/discover/demo.scenarios/stderr")"
echo "records kept: $(($(wc -l <"$1/$run/tasks/demo.scenarios@./records")))"
tail -n 1 "$1/$run/tasks/demo.scenarios@./records"
