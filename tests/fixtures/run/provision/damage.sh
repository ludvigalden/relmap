# Damages the executable of every installed entry of the tool named.
set -eu
for bin in "$1"/home/.cache/relmap/store/v1/entries/"$2"/*/*/*/bin/*; do
    echo damaged >> "$bin"
done
