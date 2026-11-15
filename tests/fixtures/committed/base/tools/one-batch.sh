#!/bin/sh
# Runs the check under git's own trace of the commands it is given, and
# says how many of them were a cat-file batch and how many earlier
# contents the task says it read through it.
set -u
trace=$(mktemp)
said=$(mktemp)
GIT_TRACE="$trace" relmap check >/dev/null 2>"$said"
echo "check exit $?"
echo "cat-file batches: $(grep -c 'git cat-file --batch' "$trace")"
grep -o '[0-9]* changed file(s), [0-9]* with test code, [0-9]* earlier content(s) read' "$said"
rm -f "$trace" "$said"
