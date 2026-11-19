# Makes a release under dist/ the way the release workflow does: one
# archive per target holding `relmap` at its top level, and the
# sha256sum list of the archives.
set -eu
version=$1
out="dist/v$version"
mkdir -p "$out"
chmod +x payload/relmap
for triple in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-apple-darwin aarch64-apple-darwin; do
    tar -C payload -czf "$out/relmap-$version-$triple.tar.gz" relmap
done
if command -v sha256sum > /dev/null; then
    (cd "$out" && sha256sum relmap-*.tar.gz > SHA256SUMS)
else
    (cd "$out" && shasum -a 256 relmap-*.tar.gz > SHA256SUMS)
fi
