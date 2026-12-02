# Two worktrees in use and the main checkout each build; with the store
# under its bound, upkeep evicts nothing that its other rules keep. Each
# slot links its blob twice: counted twice, the store would seem over
# the bound (about 900 KB against 700 KB); it takes about 600 KB.
set -eu
export LOG="$PWD/builds.log" RELMAP_CACHE_SLOTS=4
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
for n in 1 2; do git worktree add -q "../wt$n"; (cd "../wt$n" && relmap run demo.build > /dev/null); done
rm -f "$store/maintained"
RELMAP_STORE_MAX_SIZE=700000 relmap run demo.build > /dev/null
echo "slots: $(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | wc -l)"
echo "checkout caches: $(find "$store/cache/demo.stub/checkout" -mindepth 1 -maxdepth 1 -type d | wc -l)"
echo "evicted: $(grep -c ' gc-cache ' "$store/log/events.log" || true)"
