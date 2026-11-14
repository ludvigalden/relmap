# Leaves two scratch roots as runs that ended without cleaning up would:
# one to be swept, one marked to be kept. A link names their directory.
set -eu
parent=$(echo "$1"/tmp/relmap-scratch-*)
for name in run-1-1 run-2-2; do
    mkdir -p "$parent/$name/t0-x"
    : > "$parent/$name/lock"
    echo "pid 1" > "$parent/$name/owner"
done
: > "$parent/run-2-2/keep"
ln -s "$parent" "$1/roots"
