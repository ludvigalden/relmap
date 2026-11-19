#!/bin/sh
# Write a summary into every draft under changelog/changes/, as an
# author does before committing them. Run from the repository root.
set -eu
find changelog/changes -name 'draft-*.kdl' | while read -r draft; do
    sed -i.bak 's/^    summary ""$/    summary "Written by the author"/' "$draft"
    rm -f "$draft.bak"
done
