#!/usr/bin/env bash
# Runs sign.sh over a sample release with a key the test makes: the
# manifest and its signature, checked with openssl, what sign.sh must
# refuse, and what a run's attempts hand it.
#
#   .github/actions/release-sign/test.sh
#
# Prints one line per case and exits nonzero when one fails.
# The workflow's ${{ }} expressions are matched as text, single-quoted.
# shellcheck disable=SC2016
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

# --- a run's attempts (the names relmap.yml gives them) ---
# The Actions cache and artifacts as directories: an entry is written once,
# an artifact is replaced. The keys and names are the workflow's own lines.
yml="$here/../../workflows/relmap.yml"
files_sh="$here/../release-files/files.sh"
key="$(sed -n 's/^ *key: \(relmap-files-.*\)$/\1/p' "$yml" | sort -u)"
sums_name="$(sed -n "s/.*format('\(relmap-sums-[^']*\)', needs\.plan\.outputs\.attempt, matrix\.slot, matrix\.release\.line, matrix\.release\.version).*/\1/p" "$yml")"
sums_pattern="$(sed -n 's/^ *pattern: \(relmap-sums-.*\)$/\1/p' "$yml")"

render() { # render TEMPLATE ATTEMPT
  local t="$1"
  t="${t//'${{ github.run_id }}'/77}"
  t="${t//'${{ needs.plan.outputs.attempt }}'/$2}"
  t="${t//'${{ matrix.release.line }}'/tool}"
  t="${t//'${{ matrix.release.version }}'/1.2.3}"
  printf '%s' "$t"
}
new_run() { rm -rf "$work/cache" "$work/artifacts" && mkdir -p "$work/cache" "$work/artifacts"; }
# leg PLAN_ATTEMPT SLOT BYTES: one build job; slot 0 builds a.tar.gz, 1 b.tar.gz.
leg() {
  local name entry file=a.tar.gz
  [ "$2" = 0 ] || file=b.tar.gz
  rm -rf "$work/job" "$work/built"
  mkdir -p "$work/job" "$work/built"
  echo "$3" >"$work/built/$file"
  (cd "$work/job" && INPUT_DIR="$work/built" INPUT_SLOT="$2" "$files_sh" stage) >"$work/said" 2>&1 || return 1
  name="${sums_name/'{0}'/$1}"
  name="${name/'{1}'/$2}"
  name="${name/'{2}'/tool}"
  name="${name/'{3}'/1.2.3}"
  rm -rf "${work:?}/artifacts/$name"
  mkdir -p "$work/artifacts/$name"
  cp "$work/job/.relmap-files/$2/SHA256SUMS" "$work/artifacts/$name/"
  entry="$work/cache/$(render "$key" "$1")-$2"
  [ -e "$entry" ] || cp -R "$work/job/.relmap-files/$2" "$entry"
}
build() { leg "$1" 0 "a $2" && leg "$1" 1 "b $2"; } # build PLAN_ATTEMPT BYTES
# sign_job PLAN_ATTEMPT: restore both slots, download the sums, sign.
sign_job() {
  local slot entry pattern artifact
  rm -rf "$work/job" "$work/files" "$work/sums" "$work/out"
  mkdir -p "$work/job/.relmap-files" "$work/sums"
  for slot in 0 1; do
    entry="$work/cache/$(render "$key" "$1")-$slot"
    [ ! -e "$entry" ] || cp -R "$entry" "$work/job/.relmap-files/$slot"
  done
  (cd "$work/job" && INPUT_DIR="$work/files" INPUT_COUNT=2 "$files_sh" take) >"$work/said" 2>&1 || return 1
  pattern="$(render "$sums_pattern" "$1")"
  for artifact in "$work/artifacts"/$pattern; do
    [ ! -d "$artifact" ] || cp -R "$artifact" "$work/sums/"
  done
  sign "$full" "$work/key.pem"
}
signed_bytes() { # signed_bytes BYTES: the manifest is of that build's files.
  grep -qxF "$(echo "a $1" | sha256sum | cut -d' ' -f1)  a.tar.gz" "$work/out/release-manifest" &&
    grep -qxF "$(echo "b $1" | sha256sum | cut -d' ' -f1)  b.tar.gz" "$work/out/release-manifest"
}
count() { find "$work/$1" -mindepth 1 -maxdepth 1 | wc -l | tr -d ' '; }

names_read() {
  [ "$(wc -l <<<"$key")" = 1 ] && [[ "$key" == *needs.plan.outputs.attempt* ]] &&
    [[ "$sums_name" == *'{0}'* ]] && [[ "$sums_pattern" == *needs.plan.outputs.attempt* ]] &&
    [[ "$(render "$key$sums_pattern" 1)" != *'${{'* ]] &&
    grep -qxF '      attempt: ${{ github.run_attempt }}' "$yml"
}
case_ "relmap.yml names every entry and sums artifact by the planning attempt" names_read
first_run() { new_run && build 1 one && sign_job 1 && signed_bytes one; }
case_ "the first run signs what it built" first_run
failed_jobs() { new_run && build 1 one && sign_job 1 && sign_job 1 && signed_bytes one; }
case_ "re-running the failed jobs signs the first attempt's files" failed_jobs
failed_leg() { new_run && leg 1 0 "a one" && ! sign_job 1 && leg 1 1 "b one" && sign_job 1 && signed_bytes one; }
case_ "re-running one failed build job signs it with the other's" failed_leg
all_jobs() { new_run && build 1 one && build 2 two && sign_job 2 && signed_bytes two; }
case_ "re-running all jobs signs the new build, not byte for byte the old" all_jobs
both_there() { [ "$(count cache)" = 4 ] && [ "$(count artifacts)" = 4 ]; }
case_ "with both attempts' entries and sums present" both_there
lost() {
  new_run && build 1 one && build 2 two && rm -rf "$work/cache/$(render "$key" 2)-1" &&
    ! sign_job 2 && grep -qF "not in the cache" "$work/said"
}
case_ "an entry this attempt lost is not made up from the earlier one" lost
swapped() {
  new_run && build 1 one && build 2 two && rm -rf "$work/cache/$(render "$key" 2)-1" &&
    cp -R "$work/cache/$(render "$key" 1)-1" "$work/cache/$(render "$key" 2)-1" &&
    ! sign_job 2 && grep -qF "not the file the build job summed" "$work/said" && [ ! -e "$work/out/release-manifest.sig" ]
}
case_ "the earlier attempt's file under this one's name is refused" swapped
# The control: without the attempt in the key, the second build is not
# saved over the first.
unnamed() {
  local key="${key/'-${{ needs.plan.outputs.attempt }}'/}"
  new_run && build 1 one && build 2 two && ! sign_job 2 && grep -qF "not the file the build job summed" "$work/said"
}
case_ "a key without the attempt would refuse a re-run of all jobs" unnamed

[ "$failures" = 0 ] || {
  echo "$failures case(s) failed"
  exit 1
}
