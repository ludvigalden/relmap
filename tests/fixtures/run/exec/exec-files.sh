# Starting a tool reads the map and not the repository: the directories
# a call reads are counted by their access time, which a listing sets
# where it is older than the change to the directory. A check, which
# does list them, shows that this file system keeps the times.
set -eu
mkdir many
i=0
while [ "$i" -lt 40 ]; do
    mkdir "many/d$i"
    echo "file $i" > "many/d$i/note.txt"
    i=$((i + 1))
done
read_by() {
    what=$1
    shift
    touch -a -t 200001010000 many/d*
    "$@" > out.log 2>&1 || true
    # The listing of a directory itself (-d) reads nothing in it.
    echo "$what: $(ls -ldu many/d* | grep -vc ' 2000 ')"
}
read_by "a check" relmap check
read_by "the first call" relmap tools exec rt-extra -- --version
cat out.log
read_by "the second call" relmap tools exec rt-extra -- --version
echo "rt=3.2.0" > rt.pin
read_by "after a pin changed" relmap tools exec rt-extra -- --version
cat out.log
read_by "the shims" relmap tools shims --out shims
read_by "a shim, its name unknown" relmap tools exec --shim nothing-has-it -- x
# Two tools declare the name and only one is in use: which one, the
# files say, once for each such name while its answer stands.
read_by "a name two tools declare" relmap tools exec stub -- --version
read_by "another such name" relmap tools exec rt -- --version
cat out.log
