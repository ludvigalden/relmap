#!/bin/sh
# Counts the commits a suite's cases are filed under in the discovery
# cache of the case's own store.
found=$(find "$1/home/.cache/relmap" -path '*/base/*.ndjson' 2>/dev/null | wc -l)
echo "commits filed: $((found))"
