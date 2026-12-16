# Makes a release of kdlith under dist/ the way relmap's release build
# does: one archive per target holding `kdlith`, the core library and
# its header at its top level, and the sha256sum list of the archives.
set -eu
version=$1
out="dist/v$version"
mkdir -p "$out" payload
printf '#!/bin/sh\necho "kdlith %s+g0123456789ab"\n' "$version" >payload/kdlith
chmod +x payload/kdlith
printf 'core library\n' >payload/libkdlith.so
cp payload/libkdlith.so payload/libkdlith.dylib
printf 'unsigned int kdlith_version(void);\n' >payload/kdlith.h
for triple in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-apple-darwin aarch64-apple-darwin; do
    case "$triple" in
    *-apple-darwin) library=libkdlith.dylib ;;
    *) library=libkdlith.so ;;
    esac
    tar -C payload -czf "$out/kdlith-$version-$triple.tar.gz" kdlith "$library" kdlith.h
done
if command -v sha256sum >/dev/null; then
    (cd "$out" && sha256sum kdlith-*.tar.gz >SHA256SUMS)
else
    (cd "$out" && shasum -a 256 kdlith-*.tar.gz >SHA256SUMS)
fi
