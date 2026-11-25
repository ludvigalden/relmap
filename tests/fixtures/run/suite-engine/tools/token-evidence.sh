#!/bin/sh
# Runs the suite with its evidence kept under the directory named, and
# says whether the records the engine wrote are kept masked.
relmap test --evidence "$1" >run.out 2>run.err
echo "exit $?"
run=$(ls "$1" | head -n 1)
records="$1/$run/tasks/demo.scenarios@./records"
if grep -q 'suite-t0ken' "$records"; then echo "records leak the token"; fi
if grep -q 'server answered \*\*\*' "$records"; then echo "records masked"; fi
if grep -q 'suite-t0ken' run.out run.err; then echo "report leaks the token"; fi
