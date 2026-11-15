#!/bin/sh
# Stands in for a build: makes out/ from src/, as a compiler makes
# programs from sources, and names what it made one JSON line each. It
# adds a line to built.txt each time it runs, so a case can tell how
# often the build was started. A case can make it fail, or leave the
# lister out of what it names.
runs=0
if [ -f built.txt ]; then
    runs=$(wc -l <built.txt)
fi
echo "build $((runs + 1))" >>built.txt
if [ -f src/broken ]; then
    echo "src/list.sh does not compile" >&2
    exit 1
fi
mkdir -p out
cp src/list.sh out/list
chmod +x out/list
cp src/table out/table
cp src/engine.sh out/engine
artifact() {
    echo "{\"reason\":\"artifact\",\"target\":{\"name\":\"$1\"},\"executable\":\"$2\"}"
}
artifact lister out/list
artifact table out/table
artifact engine out/engine
