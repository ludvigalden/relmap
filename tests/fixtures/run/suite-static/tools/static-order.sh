#!/bin/sh
# Lists the cases, makes the same tree again in another order (the
# directories recreated last to first, the manifest's blocks reversed),
# lists again and compares the two listings byte for byte.
set -eu
relmap list cases >before.out
for dir in corpus/dirs/alpha corpus/dirs/beta corpus/marked/one corpus/marked/group corpus/tools/one corpus/tools/two; do
    mv "$dir" "$dir.moved"
done
for dir in corpus/tools/two corpus/tools/one corpus/marked/group corpus/marked/one corpus/dirs/beta corpus/dirs/alpha; do
    mkdir "$dir"
    cp -R "$dir.moved/." "$dir/"
    rm -rf "$dir.moved"
done
cp variants/cases-reordered.txt corpus/lines/cases.txt
relmap list cases >after.out
if cmp -s before.out after.out; then
    echo "same listing: $(wc -l <after.out | tr -d ' ') lines"
else
    echo "DIFFERS"
    diff before.out after.out || true
    exit 1
fi
