# Writes the shims of the three roots of this tree, the two nested ones
# named by a pattern, and runs `rt --version` in each: the pattern names
# the roots a repeated --root names. A pattern that is none is refused
# before anything is written.
set -eu
tree=$PWD
relmap tools shims --out "$tree/shims" --root "$tree" --roots "$tree/*" > shims.out
PATH="$tree/shims:$PATH"
export PATH
echo "a: $(cd a && rt --version)"
echo "b: $(cd b && rt --version)"
echo "top: $(rt --version)"
if relmap tools shims --out "$tree/other" --roots "*/relative" 2> refused.err; then
    echo "relative pattern: accepted"
else
    echo "relative pattern: exit $?"
fi
test ! -e "$tree/other" && echo "nothing written"
