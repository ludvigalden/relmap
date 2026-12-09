# A second upstream, built over upstream/ (sh second.sh MODE): files whose
# raw bytes a checkout would change (an eol attribute, ident, export-ignore),
# so the placed tree is proven to be the blobs and nothing else.
#   attrs    the files under s/
#   gitlink  attrs, and a submodule entry s/sub, which is no part of the tree
#   root     the files and top.txt at the root of the repository
#   nonutf8  attrs, and a file whose name is not UTF-8
set -e
mode=$1
rm -rf upstream
mkdir upstream
write() {
    mkdir -p "$1/d"
    printf 'one\ntwo\n' > "$1/a.kdl"
    printf 'id: $Id$\n' > "$1/d/b.txt"
    printf 'kept by raw blobs\n' > "$1/skip.txt"
    printf '*.kdl text eol=crlf\n*.txt ident\nskip.txt export-ignore\n' > "$1/.gitattributes"
}
case $mode in
root) write upstream; printf 'top\n' > upstream/top.txt ;;
*) write upstream/s; cp upstream/s/.gitattributes upstream/.gitattributes ;;
esac
[ "$mode" = nonutf8 ] && printf 'x\n' > "upstream/s/bad$(printf '\377')name"
git -C upstream init -q -b main
git -C upstream add -A
[ "$mode" = gitlink ] &&
    git -C upstream update-index --add --cacheinfo 160000,1111111111111111111111111111111111111111,s/sub
git -C upstream commit -q -m second
exit 0
