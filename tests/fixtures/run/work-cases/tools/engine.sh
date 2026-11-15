#!/bin/sh
# An engine that reads each case it is handed where it lies. Its first
# argument is the directory its cases are defined under; `--mirror FILE`
# names the map of a work run, one JSON object from each directory of
# work files to the repository directory it mirrors. A repository path
# is looked up through that map first, then in the repository; with
# ENGINE_IGNORES_MIRROR set, a world is looked up in the repository
# alone, as an engine would that never read the map for what a case
# names. A case is a file ROOT/ID, or the file
# case.txt of the directory ROOT/ID; it says `world NAME` and may say
# `expect TEXT`, which the world's file must then hold.
root=$1
shift
mirror=
if [ "$1" = "--mirror" ]; then
    mirror=$2
    shift 2
fi
repo=$(pwd)

resolve() {
    dir=$(dirname "$1")
    name=$(basename "$1")
    if [ -n "$mirror" ] && [ -z "$2" ]; then
        for from in $(tr ',' '\n' <"$mirror" | tr -d '{}" ' |
            awk -F: -v want="$repo/$dir" '$2 == want { print $1 }'); do
            if [ -e "$from/$name" ]; then
                echo "$from/$name"
                return
            fi
        done
    fi
    echo "$repo/$1"
}

status=0
for id in "$@"; do
    file=$(resolve "$root/$id")
    if [ -d "$file" ] || [ ! -e "$file" ]; then
        file=$(resolve "$root/$id/case.txt")
    fi
    if [ ! -f "$file" ]; then
        echo "engine: no case $id under $root" >&2
        exit 2
    fi
    world=$(sed -n 's/^world //p' "$file")
    expect=$(sed -n 's/^expect //p' "$file")
    held=$(resolve "worlds/$world.txt" "$ENGINE_IGNORES_MIRROR")
    if [ -n "$SEEN" ]; then
        echo "$id case=$file world=$held" >>"$SEEN"
    fi
    if [ -z "$expect" ] || [ "$(cat "$held" 2>/dev/null)" = "$expect" ]; then
        echo "ok $id"
    else
        echo "FAILED $id"
        status=1
    fi
done
exit $status
