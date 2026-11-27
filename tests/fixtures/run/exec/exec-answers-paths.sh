# An answer file per PATH: a call under another PATH resolves for that
# PATH and leaves what the first PATH's calls resolved, so two callers
# with a PATH each (a package manager's scripts, one per package) do not
# void each other's answers in turn.
set -u
chmod +x tools/hosty
HOSTY_BIN=tools/hosty
export HOSTY_BIN
count() { wc -l < probes.log | tr -d ' '; }
mkdir -p elsewhere
relmap tools exec hosty -- first
PATH="$PWD/elsewhere:$PATH" relmap tools exec hosty -- second
seen=$(count)
relmap tools exec hosty -- third
PATH="$PWD/elsewhere:$PATH" relmap tools exec hosty -- fourth
relmap tools exec hosty -- fifth
echo "probes once each PATH had its answers: $(($(count) - seen))"
ls "$HOME/.cache/relmap/store/v1/exec" | wc -l | sed 's/^ *//; s/^/answer files: /'
