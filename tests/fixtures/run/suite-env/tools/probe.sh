#!/bin/sh
# A probe that says it ran, and holds unless the file `down` names it.
echo "$1" >> probes.log
if [ -f down ] && grep -qx "$1" down; then
    echo "$1 is not reachable" >&2
    exit 1
fi
echo "$1 is up"
