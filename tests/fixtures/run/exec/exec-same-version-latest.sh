# Two tools that follow one upstream are listed again together, whichever
# listing comes due first, so a release never leaves them apart.
set -u
cp variants/same-latest.kdl map/same-latest.kdl
git init -q upstream
git -C upstream commit -q --allow-empty -m one
git -C upstream tag v1.0.0
due() {
    for file in $(find "$HOME" -path "*/versions/*" -name "*$1*.json"); do
        sed 's/"checked":[0-9]*/"checked":1/' "$file" > "$file.new"
        mv "$file.new" "$file"
        echo "$1 is due"
    done
}
echo "start: $(relmap tools path duo | cut -d' ' -f 1-6)"
git -C upstream tag v2.0.0
due duo-a
echo "after a: $(relmap tools path duo 2>&1 | cut -d' ' -f 1-6)"
git -C upstream tag v3.0.0
due duo-b
echo "after b: $(relmap tools path duo 2>&1 | cut -d' ' -f 1-6)"
git -C upstream tag v4.0.0
due duo-b
relmap tools path demo.duo-b > /dev/null 2>&1
echo "after b alone: $(relmap tools path duo 2>&1 | cut -d' ' -f 1-6)"
