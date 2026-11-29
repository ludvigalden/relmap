# Serves a release made by release.sh the way GitHub's API serves a
# private repository's: the release by its tag under api/, listing each
# asset's id and name, and each asset by its id. Nothing is served at
# the download URLs. With a second argument, that asset is left out.
set -eu
version=$1
sh release.sh "$version"
repo="api/repos/ludvigalden/relmap/releases"
mkdir -p "$repo/tags" "$repo/assets"
id=100
list=""
for file in "dist/v$version"/*; do
    name=${file##*/}
    if [ "$name" = "${2:-}" ]; then
        continue
    fi
    id=$((id + 1))
    cp "$file" "$repo/assets/$id"
    list="$list${list:+,}{\"id\":$id,\"name\":\"$name\"}"
done
printf '{"tag_name":"v%s","assets":[%s]}\n' "$version" "$list" > "$repo/tags/v$version"
rm -r dist
