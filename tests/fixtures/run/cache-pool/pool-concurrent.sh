# Three worktrees build at once under a pool of two slots: no slot is
# held by two of them at once, the third is lent one once it is free,
# and the pool stays at two.
set -eu
export LOG="$PWD/holds.log" RELMAP_CACHE_SLOTS=2
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
for n in 1 2 3; do git worktree add -q "../wt$n"; done
for n in 1 2 3; do (cd "../wt$n" && relmap run demo.hold > /dev/null) & done
wait
echo "holds: $(wc -l < "$LOG")"
echo "collisions: $(grep -c COLLISION "$LOG" || true)"
echo "slots: $(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | wc -l)"
