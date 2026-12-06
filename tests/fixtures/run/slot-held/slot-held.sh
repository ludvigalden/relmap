# The build ends before the program it made runs: the run still holds
# the slot, so a collection meanwhile leaves it (busy), and the store,
# kept over its bound by it, says so.
set -eu
store="$HOME/.cache/relmap/store/v1"
git init -q -b main && git add -A && git commit -q -m base
relmap run demo.use > /dev/null
cat used.log
grep -e '^busy cache' -e 'over the bound' gc.log | sed 's|/rp-[0-9a-f-]*|/rp-SLOT|; s/bytes=[0-9]*/bytes=N/'
grep -o ' over-limit store ' "$store/log/events.log" | head -1
