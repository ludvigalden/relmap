# With the shim directory first on PATH, the host's stub is still the
# executable the store finds: `tools doctor`, the lock and a task's own
# program never name the shim.
set -eu
tree=$PWD
relmap tools shims --out "$tree/shims" > shims.out
PATH="$tree/shims:$PATH"
export PATH
echo "first on PATH: $(command -v stub)"
relmap tools doctor
relmap tools install > install.out
relmap tools list
relmap check > check.out 2>&1 && echo "check passed"
