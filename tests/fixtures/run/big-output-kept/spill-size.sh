# Runs the big output with a read limit of 1 MiB and the scratch kept,
# and prints the size of the spill file: no more than is read back.
set -eu
relmap check --output-limit 1024 --keep-scratch > /dev/null 2> err.txt || true
dir=$(sed -n 's/^note: scratch kept at //p' err.txt)
size=$(find "$dir" -name '*.stdout' -exec wc -c {} + | awk 'NR==1 {print $1}')
rm -rf "$dir"
echo "spill bytes: $size"
