# A tool whose only candidate is a relmap shim: HOSTY_BIN names the shim
# that stands for hosty, directly and through a link from outside the
# shim directory. Each attempt fails at once with relmap's error, and
# none runs relmap again in a loop.
set -u
tree=$PWD
relmap tools shims --out "$tree/shims" > shims.out
# Written as relmap writes a shim, so its depth count stops a loop even
# where nothing else would.
cat > "$tree/shims/hosty" <<'SHIM'
#!/bin/sh
RELMAP_SHIM_DEPTH=$((${RELMAP_SHIM_DEPTH:-0} + 1))
export RELMAP_SHIM_DEPTH
exec relmap tools exec --shim hosty -- "$@"
SHIM
chmod +x "$tree/shims/hosty"
ln -s "$tree/shims/hosty" "$tree/hosty-link"
HOSTY_BIN="$tree/shims/hosty"
export HOSTY_BIN
relmap tools exec --shim hosty -- --version 2> exec.err
echo "exec: exit $?"
"$tree/shims/hosty" --version 2> shim.err
echo "shim: exit $?"
HOSTY_BIN="$tree/hosty-link" relmap tools exec hosty -- --version 2> link.err
echo "link: exit $?"
cat exec.err shim.err link.err
