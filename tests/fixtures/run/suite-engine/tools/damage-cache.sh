#!/bin/sh
# Cuts every cached listing of the case's own store short, as a full
# disk or a killed writer would leave it.
for entry in "$1"/home/.cache/relmap/store/v1/cache/relmap/discovery/*/*/*.ndjson; do
    head -c 200 "$entry" >"$entry.cut"
    mv "$entry.cut" "$entry"
done
