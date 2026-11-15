#!/bin/sh
# Plans one selection twice, and once more after the case files were
# made again in another order, and says whether the three plans are one:
# the same plan id, the same batches, the same cases in each.
set -u
plan() {
    relmap plan test --json --with slow 2>/dev/null
}
id() {
    grep -o '"plan_id":"[^"]*"' "$1"
}
batches() {
    grep '"type":"task"' "$1" | grep -o '"id":"[^"]*"\|"batch":{[^}]*}[^}]*}'
}
plan > first.json
plan > second.json
mkdir again
for name in two three one; do
    cp "cases/$name.txt" again/
done
rm -r cases
mv again cases
plan > third.json
id first.json | sed 's/"plan_id":"blake3:[0-9a-f]*"/a plan id is named/'
batches first.json | grep -c '"id"' | sed 's/^/batches: /'
if [ "$(id first.json)" = "$(id second.json)" ]; then
    echo "planned twice: one plan id"
fi
if [ "$(id first.json)" = "$(id third.json)" ]; then
    echo "made in another order: one plan id"
fi
if [ "$(batches first.json)" = "$(batches second.json)" ] && [ "$(batches first.json)" = "$(batches third.json)" ]; then
    echo "the same batches and cases each time"
fi
