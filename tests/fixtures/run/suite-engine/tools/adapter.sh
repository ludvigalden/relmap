#!/bin/sh
# An adapter that answers with the records a case put in
# adapter/current, whatever it reads, and writes what it was handed,
# one argument per line, to adapter-handed.txt.
cat >/dev/null
: >adapter-handed.txt
for unit in "$@"; do
    echo "$unit" >>adapter-handed.txt
done
cat adapter/current
