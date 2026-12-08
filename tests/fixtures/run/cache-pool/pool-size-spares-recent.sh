# Two worktrees in use build; the caches of one are left alone an hour.
# A later run of the other, with the store beyond its bound, evicts by
# size what was left alone, and nothing used a moment ago.
set -eu
export LOG="$PWD/builds.log" RELMAP_CACHE_SLOTS=4
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
for n in 1 2; do git worktree add -q "../wt$n"; (cd "../wt$n" && relmap run demo.build > /dev/null); done
for marker in "$store"/cache/demo.stub/*/*.owner "$store"/cache/demo.stub/*/*.checkout; do
    if grep -q "/wt1" "$marker"; then touch -d '1 hour ago' "${marker%.*}.lock"; fi
done
rm -f "$store/maintained"
(cd ../wt2 && RELMAP_STORE_MAX_SIZE=300000 relmap run demo.build > /dev/null)
echo "evicted: $(grep -c ' gc-cache ' "$store/log/events.log" || true)"
echo "evicted recent: $(grep ' gc-cache ' "$store/log/events.log" | grep -c 'used-ago' || true)"
