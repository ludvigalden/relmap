# Collects the store as hard as it can, from outside the repository so
# the local lock keeps nothing and as another process would, then runs
# the program the build made.
set -eu
here=$PWD
(cd / && relmap store gc --older-than 0 --keep-built 0 --max-size 1B > "$here/gc.log")
"$1" > "$here/used.log"
