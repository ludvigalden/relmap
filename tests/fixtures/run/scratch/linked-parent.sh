# Puts a link where the shared parent of the scratch roots would be,
# naming a directory that holds what looks like a dead run's root.
set -eu
mkdir -p "$1/elsewhere/run-9-9/t0-x" "$1/tmp"
: > "$1/elsewhere/run-9-9/lock"
echo "pid 1" > "$1/elsewhere/run-9-9/owner"
chmod 755 "$1/elsewhere"
ln -s "$1/elsewhere" "$1/tmp/relmap-scratch-$(id -u)"
