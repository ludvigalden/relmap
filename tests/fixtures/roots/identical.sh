# Runs one relmap command line three ways over the one repository
# repos/beta: with --root, with a --roots pattern that matches it
# alone, and with two --root that are one directory. Each must write
# the same stdout and stderr and exit alike, byte for byte.
set -u
tree=$(pwd -P)
relmap "$@" --root "$tree/repos/beta" >root.out 2>root.err
echo "$?" >root.exit
relmap "$@" --roots "$tree/repos/b*" >pattern.out 2>pattern.err
echo "$?" >pattern.exit
relmap "$@" --root "$tree/repos/beta" --root "$tree/repos/../repos/beta" >twice.out 2>twice.err
echo "$?" >twice.exit
# A tool record says how long resolving took, which no two runs share.
for out in root.out pattern.out twice.out; do
    sed 's/"seconds":[0-9.e-]*/"seconds":0/g' "$out" >"$out.levelled" && mv "$out.levelled" "$out"
done
for way in pattern twice; do
    for part in out err exit; do
        cmp "root.$part" "$way.$part" || exit 1
    done
done
echo "identical exit=$(cat root.exit) stdout=$(wc -c <root.out) stderr=$(wc -c <root.err)"
