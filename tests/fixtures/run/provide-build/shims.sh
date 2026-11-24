# Writes the shims of both checkouts, puts their directory first on
# PATH, and runs demo-bin by its bare name in each, then outside every
# root, where the next demo-bin on PATH answers.
set -eu
tree=$PWD
relmap tools shims --out "$tree/shims" --root "$tree" --root "$tree/b" > shims.out
PATH="$tree/shims:$PATH:$tree/elsewhere"
export PATH
echo "top: $(demo-bin)"
echo "b: $(cd b && demo-bin)"
echo "outside: $(cd "$HOME" && demo-bin)"
