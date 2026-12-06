# Rewrites the local lock's demo.fs entry as a relmap that took the
# store entry leading PATH for a host tool wrote it: the host path into
# the entry, and nothing a recipe records.
set -eu
exe=$(relmap tools path demo.fs | sed -n 's/^exe fs .* path //p')
lock=map.local/tools.lock.kdl
entry=$(grep '^    tool "demo.fs"' "$lock" | sed 's/ provenance=.*//')
{
    sed -n '1,/^lock {$/p' "$lock"
    printf '%s provenance="host:%s"\n}\n' "$entry" "$exe"
} > "$lock.new"
mv "$lock.new" "$lock"
