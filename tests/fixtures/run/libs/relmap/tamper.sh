# Rewrites the digest list of a release so that no archive is the one
# it names.
set -eu
list="dist/v$1/SHA256SUMS"
sed 's/^[0-9a-f]\{8\}/00000000/' "$list" > sums
mv sums "$list"
