# With the shim directory first on PATH: outside every root, and in a
# root whose map does not provide the name, a shim runs the next
# executable of that name on PATH; with none it fails, exit 3. Inside a
# root that provides the name, a tool that cannot be had fails, though
# another executable of that name is on PATH.
set -u
tree=$PWD
relmap tools shims --out "$tree/shims" --root "$tree" --root "$tree/a" > shims.out || exit 1
mkdir -p "$tree/other"
printf '#!/bin/sh\necho "the other hosty"\n' > "$tree/other/hosty"
chmod +x "$tree/other/hosty"
PATH="$tree/shims:$PATH:$tree/other"
export PATH
echo "outside: $(cd "$HOME" && stub --version)"
echo "outside: $(cd "$HOME" && hosty)"
echo "root without it: $(cd a && stub --version)"
echo "root without it, again: $(cd a && stub --version)"
(cd "$HOME" && rt --version)
echo "outside, no other: exit $?"
hosty
echo "root that provides it: exit $?"
# A root whose map does not read: the shim cannot tell what it pins, so
# it says so and runs the next executable of that name on PATH; `tools
# exec` itself still refuses.
cp -r a broken
printf 'repo broken {\n    no-such-node\n}\n' > broken/map/root.kdl
echo "unread map: $(cd broken && hosty)"
(cd broken && relmap tools exec hosty)
echo "unread map, exec: exit $?"
# The same, under cargo (it sets CARGO_PKG_NAME for a compiler) or inside
# another shim: the shim's stderr is what cargo keeps in a unit's
# fingerprint and replays on every later build, so it says nothing there;
# the map's diagnostics go to a log in the state directory, replaced at
# each reading.
XDG_STATE_HOME="$tree/state"
export XDG_STATE_HOME
(cd broken && CARGO_PKG_NAME=unit hosty 2> cargo.err > cargo.out)
echo "under cargo: $(cat broken/cargo.out)"
echo "under cargo, stderr bytes: $(wc -c < broken/cargo.err | tr -d ' ')"
(cd broken && RELMAP_SHIM_DEPTH=1 hosty 2> nested.err > nested.out)
echo "nested: $(cat broken/nested.out)"
echo "nested, stderr bytes: $(wc -c < broken/nested.err | tr -d ' ')"
echo "log: $(grep -c 'no-such-node' "$XDG_STATE_HOME/relmap/shim-diagnostics.log")"
(cd broken && hosty 2> top.err > /dev/null)
echo "top level: $(grep -c 'does not read' broken/top.err)"
