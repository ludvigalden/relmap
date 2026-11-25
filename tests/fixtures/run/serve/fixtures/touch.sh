#!/bin/sh
# Moves the modification time of every served entry's share/table under
# the store $1, its bytes left as they are.
for file in "$1"/entries/served/*/*/*/share/table; do
    touch -d '2001-01-01 00:00:00' "$file"
done
