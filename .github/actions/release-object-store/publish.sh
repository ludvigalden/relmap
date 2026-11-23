#!/usr/bin/env bash
# The release-object-store action: uploads the objects of one release
# decision's object-store targets, after the release's tag is minted,
# each with its SHA-256 as the object's `sha256` metadata.
#
# An object is never overwritten. The store is the record of its own
# completeness: an object there with this file's sha256 is uploaded
# already and skipped; one with another sha256, or with none (nothing
# says what it is), fails the step before any upload of this run. An
# upload is create-only, so an object that appears between the probe
# and the upload is kept and fails the step.
#
# Inputs come from INPUT_* variables the action sets.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-object-store
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
# shellcheck source=../release-lib/store.sh
. "$lib/store.sh"
release_init

decision_load "${INPUT_RELEASE:?the release input is empty}"
files="${INPUT_FILES:?the files input is empty}"
repo="${INPUT_REPOSITORY:-${GITHUB_REPOSITORY:-}}"
[ -n "$repo" ] || fail "no repository holding the tag $tag: give the repository input"
report_unknown_kinds

targets="$(targets_of object-store "${INPUT_TARGET:-}")"
if [ "$(jq length <<<"$targets")" = 0 ]; then
  say "no artifact of $what goes to an object-store target${INPUT_TARGET:+ named $INPUT_TARGET}: nothing to do"
  exit 0
fi

# Each object, with its target's url, one JSON object a line; its file
# must be one the target's artifacts deliver.
: >"$work/objects"
for target in $(jq -r '.[].name' <<<"$targets"); do
  files_for_target "$target" >"$work/target.names"
  jq -c --arg t "$target" '.[] | select(.name == $t) | .url as $url
    | (.objects // [])[] | {target: $t, url: $url, file, key}' <<<"$targets" >"$work/target.objects"
  [ -s "$work/target.objects" ] || fail "the object-store target $target of $what names no objects"
  while IFS= read -r object; do
    file="$(jq -r .file <<<"$object")"
    grep -qxF "$file" "$work/target.names" ||
      fail "the object $(jq -r .key <<<"$object") of $target is the file $file, which no artifact of $what delivers to $target"
  done <"$work/target.objects"
  cat "$work/target.objects" >>"$work/objects"
done

jq -r .file "$work/objects" | LC_ALL=C sort -u >"$work/send.names"
dir_has_files "$files" "the files of $what"
tag_require "$repo" "$files" "$work/send.names"

# Every object is probed before anything is uploaded.
: >"$work/plan"
conflicts=""
while IFS= read -r object <&3; do
  file="$(jq -r .file <<<"$object")"
  sha="$(sum_of "$file" "$work/tag.sums")"
  store_locate "$(jq -r .url <<<"$object")" "$(jq -r .key <<<"$object")"
  remote="$(store_probe </dev/null)"
  case "$remote" in
    absent) echo "$object" >>"$work/plan" ;;
    "$sha") say "$store_where holds $file already: not uploaded again" ;;
    "") conflicts="$conflicts $store_where (an object with no sha256 metadata)" ;;
    *) conflicts="$conflicts $store_where (sha256 $remote, $file is $sha)" ;;
  esac
done 3<"$work/objects"
[ -z "$conflicts" ] ||
  fail "the object stores hold other objects where $what goes:$conflicts. An object is never overwritten: nothing was uploaded"

while IFS= read -r object <&3; do
  file="$(jq -r .file <<<"$object")"
  sha="$(sum_of "$file" "$work/tag.sums")"
  store_locate "$(jq -r .url <<<"$object")" "$(jq -r .key <<<"$object")"
  store_put "$files/$file" "$sha" </dev/null
  remote="$(store_probe </dev/null)"
  [ "$remote" = "$sha" ] ||
    fail "$store_where was uploaded, but reads back with the sha256 metadata '$remote', not $sha"
  say "uploaded $file to $store_where"
done 3<"$work/plan"
say "$what is in every object-store target it goes to"
