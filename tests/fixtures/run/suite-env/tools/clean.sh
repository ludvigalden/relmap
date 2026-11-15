#!/bin/sh
# A clean check: it says it ran, and holds while nothing is left behind.
echo "clean" >> cleans.log
if [ -f residue ]; then
    echo "residue is still there" >&2
    exit 1
fi
