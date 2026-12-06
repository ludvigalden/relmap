# Runs relmap with the arguments, the directory of demo.fs's store entry
# first on PATH, as a task's PATH is led by the entry of its tool.
set -eu
exe=$(relmap tools path demo.fs | sed -n 's/^exe fs .* path //p')
PATH=${exe%/*}:$PATH
export PATH
exec relmap "$@"
