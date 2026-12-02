# Builds as cargo does into the slot it is lent: a unit of the
# checkout's own sources (named relative to the workspace) and one of a
# registry crate, each with its fingerprint. Logs whether each
# fingerprint was there before, then adds BYTES to the slot (linked
# twice, as cargo links what it hands out) and to the checkout's cache.
set -eu
t=$STUB_TARGET
seen() { if [ -d "$t/debug/build/$1/h/fingerprint" ]; then echo kept; else echo none; fi; }
echo "$(basename "$PWD") slot=$(basename "$t") app=$(seen app) dep=$(seen dep)" >> "$LOG"
for unit in app dep; do
    mkdir -p "$t/debug/build/$unit/h/out" "$t/debug/build/$unit/h/fingerprint"
    : > "$t/debug/build/$unit/h/fingerprint/lib-$unit.json"
done
echo "$t/debug/build/app/h/out/libapp-h.rmeta: src/lib.rs" > "$t/debug/build/app/h/out/app-h.d"
echo "$t/debug/build/dep/h/out/libdep-h.rmeta: /cargo/registry/src/index/dep-1.0/src/lib.rs" \
    > "$t/debug/build/dep/h/out/dep-h.d"
head -c "${BYTES:-100000}" /dev/zero > "$t/debug/blob"
# cargo hands an artifact out as a second link to the copy it built.
ln -f "$t/debug/blob" "$t/debug/blob-out"
head -c "${BYTES:-100000}" /dev/zero > "$STUB_CO_CACHE/blob"
