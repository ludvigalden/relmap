#!/bin/sh
# Runs the suite with its evidence kept under ev/ outside the tree and
# says what the tree of that run holds.
set -u
ev="$1"
shift
relmap test --evidence "$ev" "$@" >run.out 2>run.err
echo "exit $?"
run=$(ls "$ev" | head -n 1)
dir="$ev/$run"
case "$dir" in
    "$PWD"/*) echo "evidence INSIDE the repository" ;;
    *) echo "evidence outside the repository" ;;
esac
for file in run.json journal.ndjson selection.ndjson tasks/demo.scenarios@./cases.in tasks/demo.scenarios@./stdout tasks/demo.scenarios@./stderr; do
    if [ -f "$dir/$file" ]; then echo "holds $file"; else echo "LACKS $file"; fi
done
grep -q '"summary"' "$dir/run.json" && echo "run.json has a summary"
grep -c '"type":"case"' "$dir/journal.ndjson" | sed 's/^/journal case records: /'
grep -c '"type":"summary"' "$dir/journal.ndjson" | sed 's/^/journal summary records: /'
sed -n 1p "$dir/tasks/demo.scenarios@./cases.in"
wc -c <"$dir/tasks/demo.scenarios@./stderr" | tr -d ' ' | sed 's/^/stderr bytes: /'
grep -c "port 18600 is taken" run.err | sed 's/^/the report quotes the engine: /'
stat -c 'mode %a' "$dir"
