#!/usr/bin/env bash
# The release-targets action: what release decisions ship and where.
# A target receives a file when an artifact that goes to it names one;
# a source tag names none, so a release of source tags alone ships no
# file and receives nothing anywhere but its tag. It reads, and never
# calls anything.
#
# Inputs come from INPUT_* variables the action sets; results are step
# outputs.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-targets
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
release_init

input="${INPUT_RELEASES:?the releases input is empty}"
jq -c 'if type == "array" then . else [.] end' <<<"$input" >"$work/decisions" 2>/dev/null ||
  fail "the releases input is not JSON"
jq -e 'all(.[]; type == "object" and (.decision == "release" or .decision == "published"))' \
  "$work/decisions" >/dev/null ||
  fail "the releases input holds something other than release or published decisions of relmap decide"

# Every artifact of every decision that names a file, one a line.
jq -c '.[] | .components[]?.publish[]? | select((.files // []) | length > 0)' \
  "$work/decisions" >"$work/shipping"
files="$(jq -s '[.[].files[].name] | unique | length' "$work/shipping")"
out files "$files"

# The targets those artifacts go to, one a line.
jq -c '.targets[]' "$work/shipping" | jq -sc 'unique_by(.name)' >"$work/targets"
for kind in $KNOWN_KINDS; do
  out "$kind" "$(jq -r --arg k "$kind" 'any(.[]; .kind == $k)' "$work/targets")"
done

jq -r '[.[] | select(.kind == "oci-registry") | .registry // empty] | unique | .[]' \
  "$work/targets" >"$work/registries"
out_lines oci-registries "$work/registries"

jq -r '[.[] | select(.kind == "homebrew-tap") | .repo // empty] | unique | .[]' \
  "$work/targets" >"$work/taps"
owners="$(cut -d/ -f1 "$work/taps" | LC_ALL=C sort -u)"
if [ "$(printf '%s\n' "$owners" | grep -c . || true)" -gt 1 ]; then
  fail "the Homebrew taps belong to several owners ($(echo "$owners" | tr '\n' ' ')): one token is minted per owner; publish them from separate workflows"
fi
out tap-owner "$owners"
out tap-repositories "$(cut -d/ -f2 "$work/taps" | paste -sd, -)"

kinds="$(jq -r '[.[].kind] | unique | join(" ")' "$work/targets")"
say "$(jq length "$work/decisions") decision(s) ship $files file(s)${kinds:+ to $kinds}"
