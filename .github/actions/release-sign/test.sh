#!/usr/bin/env bash
# Runs sign.sh over a sample release with a key the test makes: the
# manifest and its signature, checked with openssl, and what sign.sh
# must refuse.
#
#   .github/actions/release-sign/test.sh
#
# Prints one line per case and exits nonzero when one fails.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

openssl genpkey -algorithm ed25519 -out "$work/key.pem" 2>/dev/null
openssl pkey -in "$work/key.pem" -pubout -out "$work/pub.pem"
openssl genpkey -algorithm rsa -pkeyopt rsa_keygen_bits:2048 -out "$work/rsa.pem" 2>/dev/null

decision() { # decision NAME...
  printf '%s\n' "$@" | jq -R . | jq -sc '{tag: "v1.2.3", components: [{publish: [{files: [.[] | {name: .}]}]}]}'
}
full="$(decision b.tar.gz a.tar.gz release-manifest release-manifest.sig)"

fresh() {
  rm -rf "$work/files" "$work/out"
  mkdir -p "$work/files"
  echo alpha >"$work/files/a.tar.gz"
  echo beta >"$work/files/b.tar.gz"
  rm -rf "$work/sums"
  mkdir -p "$work/sums/0"
  (cd "$work/files" && sha256sum a.tar.gz b.tar.gz) >"$work/sums/0/SHA256SUMS"
}
sign() { # sign DECISION KEYFILE
  GITHUB_REPOSITORY=acme/tool INPUT_RELEASE="$1" INPUT_FILES="$work/files" INPUT_OUT="$work/out" \
    INPUT_SUMS="$work/sums" \
    INPUT_KEY="$([ -z "$2" ] || cat "$2")" "$here/sign.sh" >"$work/said" 2>&1
}
case_() { # case_ NAME COMMAND...
  local name="$1"
  shift
  if "$@"; then echo "ok   $name"; else
    echo "FAIL $name"
    cat "$work/said"
    failures=$((failures + 1))
  fi
}
refused() { # refused WORDS DECISION KEYFILE
  ! sign "$2" "$3" && grep -qF "$1" "$work/said" && [ ! -e "$work/out/release-manifest.sig" ]
}

manifest() {
  fresh
  sign "$full" "$work/key.pem" &&
    printf 'relmap-release-manifest 1\nrepo acme/tool\ntag v1.2.3\n%s\n%s\n' \
      "$(cd "$work/files" && sha256sum a.tar.gz)" "$(cd "$work/files" && sha256sum b.tar.gz)" |
    cmp -s - "$work/out/release-manifest"
}
case_ "the manifest names the repository, the tag and every file's digest" manifest
case_ "its signature verifies with the public half" openssl pkeyutl -verify -pubin -inkey "$work/pub.pem" \
  -rawin -in "$work/out/release-manifest" -sigfile "$work/out/release-manifest.sig"
no_key_said() { ! grep -qF "$(sed -n 2p "$work/key.pem")" "$work/said"; }
case_ "the private key is not in what it says" no_key_said

fresh
case_ "no key" refused "no signing key" "$full" ""
case_ "a key that is no Ed25519 key" refused "not an Ed25519 private key" "$full" "$work/rsa.pem"
case_ "a release that declares no signature" refused "names no file release-manifest.sig" \
  "$(decision a.tar.gz b.tar.gz release-manifest)" "$work/key.pem"
case_ "a file of the release that was not built" refused "c.tar.gz" \
  "$(decision a.tar.gz b.tar.gz c.tar.gz release-manifest release-manifest.sig)" "$work/key.pem"
echo extra >"$work/files/extra"
case_ "a file the release does not name" refused "extra" "$full" "$work/key.pem"
fresh
echo planted >"$work/files/a.tar.gz"
case_ "a file that is not the one the build summed" refused "not the file the build job summed" "$full" "$work/key.pem"
fresh
echo mine >"$work/files/release-manifest"
case_ "a manifest the build wrote" refused "release-manifest" "$full" "$work/key.pem"
fresh
rm "$work/files/a.tar.gz"
ln -s "$work/key.pem" "$work/files/a.tar.gz"
case_ "a link among the files" refused "not a regular file" "$full" "$work/key.pem"

[ "$failures" = 0 ] || {
  echo "$failures case(s) failed"
  exit 1
}
