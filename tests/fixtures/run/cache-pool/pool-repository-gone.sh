# A repository that is gone takes its pool with it: a build in another
# repository's checkout removes the gone one's slot and pool files.
set -eu
export LOG="$PWD/builds.log"
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
mkdir other && cp -r map build.sh other/
(cd other && git init -q -b main && git add -A && git commit -q -m other && relmap run demo.build > /dev/null)
relmap run demo.build > /dev/null
echo "pools: $(find "$store/cache/demo.stub/target" -maxdepth 1 -name '*.pool' | wc -l)"
rm -rf other
rm -f "$store/maintained"
relmap run demo.build > /dev/null
echo "after: pools $(find "$store/cache/demo.stub/target" -maxdepth 1 -name '*.pool' | wc -l)"
echo "after: slots $(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | wc -l)"
grep -o 'gc-cache [^ ]* bytes=[0-9]* reason=[a-z-]*' "$store/log/events.log" | sed 's/ bytes=[0-9]*//; s|/rp-[0-9a-f-]*|/rp-SLOT|; s|/co-[0-9a-f]*|/co-KEY|' | sort | uniq -c | sed 's/^ *//'
