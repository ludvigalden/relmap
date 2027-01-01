#!/usr/bin/env bash
# The release-sign action: writes release-manifest, which names the
# repository, the tag and the SHA-256 of every file one release ships,
# and release-manifest.sig, its Ed25519 signature. See README.md beside
# this file.
#
# Inputs: INPUT_RELEASE (one decision of `relmap decide --json`),
# INPUT_FILES (the directory of the built files), INPUT_SUMS (the sums
# the build jobs wrote, which every file is held to), INPUT_OUT (an empty
# directory for the manifest and its signature) and INPUT_KEY (the
# private key, PEM). The key goes into a file only this script's user
# reads, in a directory removed on exit, never into an argument or the
# log.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-sign
# shellcheck source=../release-lib/release.sh
. "$(cd "$(dirname "$0")/../release-lib" && pwd)/release.sh"
release_init

decision="${INPUT_RELEASE:?the release input is empty}"
files="${INPUT_FILES:?the files input is empty}"
out="${INPUT_OUT:?the out input is empty}"
sums="${INPUT_SUMS:?the sums input is empty}"
key="${INPUT_KEY:-}"
repo="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is not set}"
[ -n "$key" ] ||
  fail "no signing key: the environment has no secret RELMAP_SIGNING_KEY, or the caller does not pass it (secrets: inherit)"

tag="$(jq -er '.tag' <<<"$decision")" || fail "the release names no tag"
jq -er '[.components[].publish[].files[].name] | unique | .[]' <<<"$decision" | LC_ALL=C sort >"$work/names" ||
  fail "the release of $tag names no files"
for name in release-manifest release-manifest.sig; do
  grep -qxF "$name" "$work/names" ||
    fail "the release of $tag names no file $name: declare it as an artifact of the release, or leave sign-environment empty"
done
grep -vxE 'release-manifest(\.sig)?' "$work/names" >"$work/signed" || fail "the release of $tag ships nothing to sign"
if grep -qE '[[:space:]/]' "$work/signed"; then
  fail "a file name of $tag holds a space or a slash"
fi

# Exactly the release's files, and no manifest a build wrote itself.
(cd "$files" && find . -mindepth 1 -maxdepth 1) | sed 's|^\./||' | LC_ALL=C sort >"$work/present"
differ="$(LC_ALL=C comm -3 "$work/signed" "$work/present" | tr -d '\t' | tr '\n' ' ')"
[ -z "$differ" ] || fail "$files does not hold exactly the files of $tag to sign: $differ"

find "$sums" -type f -exec cat {} + >"$work/built" 2>/dev/null ||
  fail "no sums of the build in $sums"
printf 'relmap-release-manifest 1\nrepo %s\ntag %s\n' "$repo" "$tag" >"$work/release-manifest"
while IFS= read -r name; do
  [ -f "$files/$name" ] && [ ! -L "$files/$name" ] || fail "$files/$name is not a regular file"
  line="$(sha256_of "$files/$name")  $name"
  grep -qxF -e "$line" "$work/built" ||
    fail "$name of $tag is not the file the build job summed: the hand-off's cache entry does not hold what this run built"
  printf '%s\n' "$line" >>"$work/release-manifest"
done <"$work/signed"

(umask 077 && printf '%s\n' "$key" >"$work/key.pem")
openssl pkey -in "$work/key.pem" -noout -text_pub 2>/dev/null | grep -q '^ED25519 ' ||
  fail "the signing key is not an Ed25519 private key in PEM without a passphrase (openssl genpkey -algorithm ed25519)"
openssl pkeyutl -sign -inkey "$work/key.pem" -rawin -in "$work/release-manifest" -out "$work/release-manifest.sig" ||
  fail "openssl could not sign the manifest of $tag"
public="$(openssl pkey -in "$work/key.pem" -pubout -outform DER | openssl base64 -A)"
rm -f "$work/key.pem"

mkdir -p "$out"
cp "$work/release-manifest" "$work/release-manifest.sig" "$out/"
say "signed $(wc -l <"$work/signed" | tr -d ' ') file(s) of $repo $tag with the key whose public half is $public"
