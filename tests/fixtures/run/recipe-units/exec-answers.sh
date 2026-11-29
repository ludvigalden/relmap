# The answer of a tool built from the repository's files: a second call
# in an untouched checkout neither keys the recipe again nor probes the
# tool, an edited input is built and run, and a file added to the unit
# voids what was kept.
set -u
cp variants/unit.kdl map/repo.kdl
APP_PROBES=$PWD/probes.log
export APP_PROBES
: > probes.log
count() { wc -l < probes.log | tr -d ' '; }
relmap tools exec app
first=$(count)
relmap tools exec app
relmap tools exec app
echo "probes after the first call: $(($(count) - first))"
store=${RELMAP_STORE:-$HOME/.cache/relmap/store}
if grep -q '"answers":{"app":{' "$store"/v1/exec/*.json; then echo "answer kept for app"; fi
cp variants/lib-b.rs lib/src/lib.rs
relmap tools exec app
edited=$(count)
if [ "$edited" -gt "$first" ]; then echo "resolved again after the edit"; fi
relmap tools exec app
echo "probes after the edit was resolved: $(($(count) - edited))"
mkdir lib/src/extra
echo '// more' > lib/src/extra/more.rs
relmap tools exec app > /dev/null
if [ "$(count)" -gt "$edited" ]; then echo "resolved again after a file was added"; fi
relmap tools path app --json | grep -o '"inputs":{"files":[0-9]*'
