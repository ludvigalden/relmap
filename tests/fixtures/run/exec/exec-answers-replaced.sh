# A host executable replaced in place after its answer was kept is
# resolved again: a version the pin refuses is not run, and once the
# file holds a version the pin allows, that version runs.
set -u
chmod +x tools/hosty
HOSTY_BIN=tools/hosty
export HOSTY_BIN
count() { wc -l < probes.log | tr -d ' '; }
relmap tools exec hosty -- first
relmap tools exec hosty -- second
echo "probes before the swap: $(count)"
sed 's/hosty 1.0/hosty 2.0.0/; s/hosty ran/hosty two ran/' tools/hosty > tools/hosty.new
chmod +x tools/hosty.new
mv tools/hosty.new tools/hosty
relmap tools exec hosty -- third
echo "swapped to 2.0.0: exit $?"
sed 's/hosty 2.0.0/hosty 1.0/; s/hosty two ran/hosty one again ran/' tools/hosty > tools/hosty.new
chmod +x tools/hosty.new
mv tools/hosty.new tools/hosty
relmap tools exec hosty -- fourth
echo "probes after the swaps: $(count)"
