# The answer file: a second call in an untouched checkout resolves
# nothing (the tool's version probe is not run again), and editing a
# pin file voids it.
set -u
chmod +x tools/hosty
HOSTY_BIN=tools/hosty
export HOSTY_BIN
count() { wc -l < probes.log | tr -d ' '; }
relmap tools exec hosty -- first
first=$(count)
relmap tools exec hosty -- second
relmap tools exec hosty -- third
echo "probes after the first call: $(($(count) - first))"
echo "hosty=2.0.0" > hosty.pin
relmap tools exec hosty -- fourth
echo "pin edited: exit $?"
echo "hosty=1.0" > hosty.pin
relmap tools exec hosty -- fifth
if [ "$(count)" -gt "$first" ]; then echo "resolved again after the edits"; fi
relmap tools exec rt -- --version
echo "rt=3.2.0" > rt.pin
relmap tools exec rt -- --version
