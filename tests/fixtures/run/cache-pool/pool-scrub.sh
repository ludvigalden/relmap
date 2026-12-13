# A slot cargo cached a map diagnostic in (a shim wrote it to rustc's
# stderr while the map could not be read) is scrubbed the next time it
# is lent, once per relmap version: the poisoned output files go, the
# clean ones stay, and a diagnostic cached after that is left alone.
set -eu
export LOG="$PWD/builds.log"
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
relmap run demo.build > /dev/null
slot=$(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | head -1)
fp="$slot/debug/build/app/h/fingerprint"
poison() {
    printf '%s\n' 'error[KDLITH-REF001]: cannot read the map' '  --> map/git.kdl:22:12' > "$fp/output-lib-app"
    printf '%s\n' 'relmap: map/run.kdl: broken' > "$slot/debug/build/dep/h/fingerprint/output-lib-dep"
    printf '%s\n' '{"$message_type":"unused_extern","unused_extern_names":[]}' > "$fp/output-lib-clean"
}
state() {
    for f in app dep; do
        if [ -e "$slot/debug/build/$f/h/fingerprint/output-lib-$f" ]; then echo "$1 $f=cached"; else echo "$1 $f=gone"; fi
    done
    if [ -e "$fp/output-lib-clean" ]; then echo "$1 clean=kept"; else echo "$1 clean=gone"; fi
}
poison
state before
relmap run demo.build > /dev/null
state scrubbed
echo "stamp: $(cat "$slot.scrubbed")" | sed 's/[0-9][0-9.]*/VERSION/'
poison
relmap run demo.build > /dev/null
state again
rm "$slot.scrubbed"
relmap run demo.build > /dev/null
state next-version
grep -o 'cache-lend .* scrubbed=[0-9]*' "$store/log/events.log" | sed 's/.* //' | sort | uniq -c | sed 's/^ *//'
