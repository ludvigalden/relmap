#!/bin/sh
# Changes the bytes of every served entry's share/table under the store
# $1 and puts its size and modification time back, as an edit that
# meant to hide would: only the change time, which no ordinary process
# can set, still moves. Fails unless size and time are what they were.
for file in "$1"/entries/served/*/*/*/share/table; do
    cp -p "$file" "$file.was"
    tr 'a-z' 'A-Z' < "$file.was" > "$file"
    touch -r "$file.was" "$file"
    [ "$(wc -c < "$file")" = "$(wc -c < "$file.was")" ] || exit 1
    [ "$file" -nt "$file.was" ] && exit 1
    [ "$file" -ot "$file.was" ] && exit 1
    cmp -s "$file" "$file.was" && exit 1
    rm "$file.was"
done
