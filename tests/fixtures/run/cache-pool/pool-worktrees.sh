# Six worktrees of one repository build in turn, under a pool of two
# slots; all six go, and a run in the main checkout keeps the store to
# its bound: no cache is left of a removed worktree, and the store's
# files weigh no more than the bound.
set -eu
export LOG="$PWD/builds.log" RELMAP_CACHE_SLOTS=2
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
for n in 1 2 3 4 5 6; do
    git worktree add -q "../wt$n"
    (cd "../wt$n" && relmap run demo.build > /dev/null)
done
sed "s/rp-[0-9a-f]*-[0-9a-f]*-/rp-/" "$LOG"
echo "slots: $(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | wc -l)"
echo "checkout caches: $(find "$store/cache/demo.stub/checkout" -mindepth 1 -maxdepth 1 -type d | wc -l)"
for n in 1 2 3 4 5 6; do git worktree remove --force "../wt$n"; done
# Upkeep runs at most once per five minutes: the case does not wait.
rm -f "$store/maintained"
RELMAP_STORE_MAX_SIZE=250000 relmap run demo.build > /dev/null
echo "after: slots $(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | wc -l)"
echo "after: checkout caches $(find "$store/cache/demo.stub/checkout" -mindepth 1 -maxdepth 1 -type d | wc -l)"
for marker in "$store"/cache/demo.stub/*/*.checkout "$store"/cache/demo.stub/*/*.owner; do
    if grep -q "/wt[0-9]" "$marker"; then echo "left for a removed worktree: $marker"; fi
done
bytes=$(find "$store" -type f -printf '%i %s\n' | sort -u | awk '{ s += $2 } END { print s + 0 }')
if [ "$bytes" -le 250000 ]; then echo "within the bound"; else echo "over the bound: $bytes"; fi
grep -o 'gc-cache [^ ]* bytes=[0-9]* reason=[a-z-]*' "$store/log/events.log" | sed 's/ bytes=[0-9]*//; s|/rp-[0-9a-f-]*|/rp-SLOT|; s|/co-[0-9a-f]*|/co-KEY|' | sort | uniq -c | sed 's/^ *//'
