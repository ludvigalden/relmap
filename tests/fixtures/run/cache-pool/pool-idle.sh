# A slot of a checkout that is still there, left unused a while, is lent
# to a new worktree rather than a new slot made, though the pool of three
# has room.
set -eu
export LOG="$PWD/builds.log" RELMAP_CACHE_SLOTS=3
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
for n in 1 2 3; do git worktree add -q "../wt$n"; done
(cd ../wt1 && relmap run demo.build > /dev/null)
(cd ../wt2 && relmap run demo.build > /dev/null)
echo "in use: slots $(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | wc -l)"
touch -d '1 hour ago' "$store"/cache/demo.stub/target/rp-*.lock
(cd ../wt3 && relmap run demo.build > /dev/null)
echo "idle: slots $(find "$store/cache/demo.stub/target" -mindepth 1 -maxdepth 1 -type d | wc -l)"
sed "s/rp-[0-9a-f]*-[0-9a-f]*-/rp-/" "$LOG"
