#!/bin/sh
# Runs one selected case with its evidence kept outside the tree, and
# prints the selection file its batch was handed and whether the digest
# in it is the one the summary names.
set -u
ev="$1"
shift
relmap test --evidence "$ev" --json "$@" >run.out 2>run.err
echo "exit $?"
run=$(ls "$ev" | head -n 1)
file="$ev/$run/tasks/demo.scenarios@./cases.in"
sed 's/"selection":"[^"]*"/"selection":"DIGEST"/' "$file"
handed=$(sed -n 's/.*"selection":"\([^"]*\)".*/\1/p' "$file" | head -n 1)
named=$(sed -n 's/.*"selection_id":"\([^"]*\)".*/\1/p' run.out | head -n 1)
if [ -n "$handed" ] && [ "$handed" = "$named" ]; then
    echo "the selection file names the summary's selection"
else
    echo "DIFFERENT selection: file $handed, summary $named"
fi
