#!/bin/sh
# A run in which two.txt fails, kept under the directory given, and
# then the runs that answer it: one that names nothing, one that names
# the case that failed, one that names a case that passed, one that
# names a run that is not there, and one that names a run that never
# finished.
set -u
ev="$1"
echo two.txt > failing
relmap test --evidence "$ev" --only demo.scenarios >first.out 2>first.err
echo "first exit $?"
run=$(ls "$ev" | head -n 1)
rm failing
: > batches.log

relmap test --evidence "$ev" --json --confirms "$run" >unnamed.out 2>unnamed.err
echo "unnamed exit $?"
sed 's/^/unnamed ran /' batches.log
grep -o '"confirms":"[^"]*"' unnamed.out | sed "s/$run/RUN/; s/^/unnamed summary /"
latest=$(ls "$ev" | grep -v "^$run\$" | head -n 1)
if grep -q "\"confirms\": \"$run\"" "$ev/$latest/run.json"; then
    echo "unnamed run.json names the run"
fi

relmap test --evidence "$ev" --confirms "$run" --case demo.scenarios::two.txt --solo >named.out 2>named.err
echo "named exit $?"

relmap test --evidence "$ev" --confirms "$run" --case demo.scenarios::one.txt >passed.out 2>passed.err
echo "passed exit $?"
grep -o 'error\[RELMAP-REQ[0-9]*\]: demo.scenarios::one.txt has no record in the run' passed.err

relmap test --evidence "$ev" --confirms 20200101T000000Z-1-00000000 >absent.out 2>absent.err
echo "absent exit $?"
grep -o 'error\[RELMAP-REQ[0-9]*\]: no run 20200101T000000Z-1-00000000 is kept' absent.err

mkdir "$ev/unfinished"
echo '{"run_id":"unfinished"}' > "$ev/unfinished/run.json"
relmap test --evidence "$ev" --confirms unfinished >unfinished.out 2>unfinished.err
echo "unfinished exit $?"
grep -o 'error\[RELMAP-REQ[0-9]*\]: the run unfinished never finished' unfinished.err
