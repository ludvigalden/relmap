# Writes the shims of the three roots of this tree, puts their directory
# first on PATH, and runs `rt --version` by its bare name in each of the
# two nested roots: each gets the version its own map pins.
set -eu
tree=$PWD
relmap tools shims --out "$tree/shims" --root "$tree" --root "$tree/a" --root "$tree/b" > shims.out
PATH="$tree/shims:$PATH"
export PATH
echo "a: $(cd a && rt --version)"
echo "a/src: $(cd a/src && rt --version)"
echo "b: $(cd b && rt --version)"
echo "b extra: $(cd b && rt-extra --version)"
echo "top: $(rt --version)"
