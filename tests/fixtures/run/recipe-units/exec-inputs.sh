# A tool keyed by `inputs` is resolved from the directories its globs
# name: what else the repository holds is not read, and a file added
# where the globs look builds the tool anew. Directories read are told
# by their access time, as run/exec/exec-files.sh tells them.
set -eu
cp variants/unchecked.kdl map/repo.kdl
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
    "$@" > out.log 2>&1
    echo "$what: $(ls -ldu many/d* | grep -vc ' 2000 ')"
}
files() { relmap tools path app --json | grep -o '"inputs":{"files":[0-9]*'; }
read_by "a check" relmap plan check
read_by "the first call" relmap tools exec app
files
echo '// more' > app/src/more.rs
read_by "after an input was added" relmap tools exec app
files
echo "elsewhere" > many/d0/more.txt
read_by "after a file was added elsewhere" relmap tools exec app
files
# A repository within this one is another's, but for what a fixture area
# names: the whole of it, or a directory in it.
sed 's|area "."|area "."; area "app/sm" role=fixture; area "app/other/data" role=fixture|' \
    map/repo.kdl > repo.new
mv repo.new map/repo.kdl
mkdir -p app/sm/.git app/other/.git app/other/data app/third/.git
echo "its own" > app/sm/s.txt
echo "its own" > app/other/s.txt
echo "its own" > app/third/s.txt
echo "fixture data" > app/other/data/f.txt
relmap tools exec app > /dev/null
echo "with fixture repositories: $(files)"
