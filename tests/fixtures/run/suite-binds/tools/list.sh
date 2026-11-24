#!/bin/sh
# The fixture engine's listing: one case per file under cases, bound to
# the unit its `job` line names. A case may put a whole listing of its
# own in listings/current instead.
if [ -f listings/current ]; then
    cat listings/current
    exit 0
fi
echo '{"type":"hello","protocol":1,"engine":"fixture-engine","engine_version":"1.0","select":"case","deps":"complete"}'
n=0
for file in cases/*.case; do
    job=$(sed -n 's/^job //p' "$file")
    deps="[]"
    if [ -n "$job" ]; then
        deps="[{\"rel\":\"binds\",\"path\":\"$job\",\"role\":\"job\"}]"
    fi
    echo "{\"type\":\"case\",\"id\":\"${file#cases/}\",\"at\":{\"path\":\"$file\"},\"deps\":$deps}"
    n=$((n + 1))
done
echo "{\"type\":\"end\",\"cases\":$n,\"problems\":0}"
