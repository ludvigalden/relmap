#!/bin/sh
# Add the commit given as $1 to the change record notify-quiet-hours,
# as an author does when a later commit carries the same change. The
# record stays where it was, which `relmap changes place` then corrects.
# Run from the repository root.
set -eu
record=changelog/changes/2026/10/21/notify-quiet-hours.kdl
sed -i.bak '$d' "$record"
rm -f "$record.bak"
printf '    commit "%s"\n}\n' "$1" >>"$record"
