#!/usr/bin/env bash
# The release-npm action: publishes the npm-tarball artifacts of one
# release decision to the npm-registry targets they go to, after the
# release's tag is minted.
#
# The registry is the record of its own completeness: a version the
# registry has with the tarball's integrity is published already and
# skipped, one with another integrity is a different build and fails
# the step, before any write of this run. Channel tags (dist-tags) then
# point at the version, but never move back: a tag at a higher version
# stays where it is, with a warning, so publishing a patch of an older
# line does not take `latest` from the newer one.
#
# Inputs come from INPUT_* variables the action sets.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-npm
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
# shellcheck source=../release-lib/npm.sh
. "$lib/npm.sh"
release_init

# npm publish needs a dist-tag; when every channel tag already points at
# a higher version, the version is published under this one, which is
# removed again.
PARKING_TAG=relmap-publishing

decision_load "${INPUT_RELEASE:?the release input is empty}"
files="${INPUT_FILES:?the files input is empty}"
repo="${INPUT_REPOSITORY:-${GITHUB_REPOSITORY:-}}"
[ -n "$repo" ] || fail "no repository holding the tag $tag: give the repository input"

# npm refuses provenance (HTTP 422) from a private repository, so auto asks
# for it only from a public one; an unknown visibility counts as private.
oidc="${ACTIONS_ID_TOKEN_REQUEST_URL:-}"
provenance=""
case "${INPUT_PROVENANCE:-auto}" in
auto)
  if [ -n "$oidc" ]; then
    case "${INPUT_REPOSITORY_PRIVATE:-}" in
    false) provenance=--provenance ;;
    true) say "the repository is private: publishing without --provenance, which npm refuses from a private repository" ;;
    *) say "the repository's visibility is unknown: publishing without --provenance (set the provenance input to true to ask for it)" ;;
    esac
  fi
  ;;
true)
  [ -n "$oidc" ] ||
    fail "provenance is true, but the job has no OIDC token: give it the permission id-token: write"
  provenance=--provenance
  ;;
false) ;;
*) fail "the provenance input is ${INPUT_PROVENANCE}, not auto, true or false" ;;
esac
report_unknown_kinds

# The (artifact, target) pairs to publish, one JSON object a line.
artifacts | jq -c --arg name "${INPUT_TARGET:-}" '
  . as $a | .targets[] | select(.kind == "npm-registry")
  | select($name == "" or .name == $name) | {artifact: $a, target: .}' >"$work/pairs"
if [ ! -s "$work/pairs" ]; then
  say "no artifact of $what goes to an npm-registry target${INPUT_TARGET:+ named $INPUT_TARGET}: nothing to do"
  exit 0
fi
while IFS= read -r pair; do
  kind="$(jq -r .artifact.kind <<<"$pair")"
  if [ "$kind" != npm-tarball ]; then
    warn "the artifact $(jq -r .artifact.artifact <<<"$pair") of $what is of kind $kind, not npm-tarball, and goes to the npm-registry target $(jq -r .target.name <<<"$pair"): skipped"
  fi
done <"$work/pairs"
jq -c 'select(.artifact.kind == "npm-tarball")' "$work/pairs" >"$work/npm.pairs"
[ -s "$work/npm.pairs" ] || exit 0

jq -r '.artifact.files[].name' "$work/npm.pairs" | LC_ALL=C sort -u >"$work/send.names"
dir_has_files "$files" "the files of $what"
tag_require "$repo" "$files" "$work/send.names"

# Every pair is probed before anything is written: one that the
# registry holds with another integrity fails the step with no write.
: >"$work/plan"
conflicts=""
while IFS= read -r pair; do
  artifact="$(jq -r .artifact.artifact <<<"$pair")"
  package="$(jq -r '.artifact.package // ""' <<<"$pair")"
  [ -n "$package" ] || fail "the npm-tarball artifact $artifact of $what names no package"
  [ "$(jq '.artifact.files | length' <<<"$pair")" = 1 ] ||
    fail "the npm-tarball artifact $artifact of $what names $(jq '.artifact.files | length' <<<"$pair") files; npm publishes one tarball"
  name="$(jq -r '.artifact.files[0].name' <<<"$pair")"
  # npm publishes what the tarball's package.json says, not what the
  # decision says: they must agree.
  manifest="$(tar -tzf "$files/$name" | grep -m 1 -E '^[^/]+/package\.json$')" ||
    fail "$name holds no package.json at its top folder"
  said="$(tar -xzOf "$files/$name" "$manifest" | jq -r '"\(.name)@\(.version)"')"
  [ "$said" = "$package@$version" ] ||
    fail "$name is the npm package $said, not $package@$version"
  local_integrity="$(sha512_integrity "$files/$name")"
  remote="$(npm_integrity "$package" "$version")"
  if [ "$remote" = absent ]; then
    action=publish
  elif [ "$remote" = "$local_integrity" ]; then
    action=present
    say "$package@$version is in the registry with this tarball's integrity: not published again"
  else
    conflicts="$conflicts $package@$version (the registry has $remote, $name is $local_integrity)"
    continue
  fi
  jq -c --arg action "$action" --arg file "$files/$name" --arg integrity "$local_integrity" \
    '. + {action: $action, file: $file, integrity: $integrity}' <<<"$pair" >>"$work/plan"
done <"$work/npm.pairs"
[ -z "$conflicts" ] ||
  fail "the registry holds other builds of $what:$conflicts. A published version cannot change: nothing was published"

while IFS= read -r item; do
  package="$(jq -r .artifact.package <<<"$item")"
  target="$(jq -r .target.name <<<"$item")"
  access="$(jq -r '.target.access // ""' <<<"$item")"
  jq -r '.target.channel_tags // [] | .[]' <<<"$item" >"$work/channel.tags"

  if [ "$(jq -r .action <<<"$item")" = publish ]; then
    # Probed again: another pair of this run may have published it.
    remote="$(npm_integrity "$package" "$version")"
    if [ "$remote" = absent ]; then
      tags="$(npm_dist_tags "$package")"
      publish_tag=""
      while IFS= read -r channel_tag; do
        if npm_tag_movable "$channel_tag" "$tags" "$version" >/dev/null; then
          publish_tag="$channel_tag"
          break
        fi
      done <"$work/channel.tags"
      [ -n "$publish_tag" ] || publish_tag="$PARKING_TAG"
      set -- publish "$(jq -r .file <<<"$item")" --tag "$publish_tag"
      [ -n "$access" ] && set -- "$@" --access "$access"
      [ -n "$provenance" ] && set -- "$@" "$provenance"
      npm "$@" >&2 </dev/null || fail "npm publish of $package@$version to $target failed"
      say "published $package@$version to $target under the tag $publish_tag"
    elif [ "$remote" != "$(jq -r .integrity <<<"$item")" ]; then
      fail "$package@$version appeared in the registry with the integrity $remote meanwhile, not this tarball's"
    fi
  fi

  tags="$(npm_dist_tags "$package")"
  while IFS= read -r channel_tag; do
    if ! current="$(npm_tag_movable "$channel_tag" "$tags" "$version")"; then
      warn "the dist-tag $channel_tag of $package points at $current, higher than $version: left there"
      continue
    fi
    if [ "$current" = "$version" ]; then
      say "the dist-tag $channel_tag of $package points at $version already"
      continue
    fi
    npm dist-tag add "$package@$version" "$channel_tag" >&2 </dev/null ||
      fail "could not point the dist-tag $channel_tag of $package at $version"
    say "pointed the dist-tag $channel_tag of $package at $version${current:+ (from $current)}"
  done <"$work/channel.tags"
  if [ "$(jq -r --arg t "$PARKING_TAG" '.[$t] // ""' <<<"$tags")" = "$version" ]; then
    npm dist-tag rm "$package" "$PARKING_TAG" >&2 </dev/null ||
      fail "could not remove the dist-tag $PARKING_TAG of $package"
    say "removed the dist-tag $PARKING_TAG $version was published under"
  fi
done <"$work/plan"
say "$what is in every npm-registry target it goes to"
