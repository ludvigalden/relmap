#!/usr/bin/env bash
# The release-oci action: pushes the oci-image artifacts of one release
# decision to the oci-registry targets they go to, after the release's
# tag is minted, with crane.
#
# Each artifact is an OCI image layout archive the caller built; its
# index.json names the manifest whose digest the registry must hold
# under the version's tag. The registry is the record of its own
# completeness: the version tag at that digest is pushed already and
# skipped, at another digest it is a different build and fails the
# step, before any write of this run. Channel tags then point at the
# digest, but never move back: a tag at a higher version stays, with a
# warning.
#
# Inputs come from INPUT_* variables the action sets.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-oci
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
# shellcheck source=../release-lib/oci.sh
. "$lib/oci.sh"
release_init

decision_load "${INPUT_RELEASE:?the release input is empty}"
files="${INPUT_FILES:?the files input is empty}"
repo="${INPUT_REPOSITORY:-${GITHUB_REPOSITORY:-}}"
[ -n "$repo" ] || fail "no repository holding the tag $tag: give the repository input"
report_unknown_kinds

artifacts | jq -c --arg name "${INPUT_TARGET:-}" '
  . as $a | .targets[] | select(.kind == "oci-registry")
  | select($name == "" or .name == $name) | {artifact: $a, target: .}' >"$work/pairs"
if [ ! -s "$work/pairs" ]; then
  say "no artifact of $what goes to an oci-registry target${INPUT_TARGET:+ named $INPUT_TARGET}: nothing to do"
  exit 0
fi
while IFS= read -r pair; do
  kind="$(jq -r .artifact.kind <<<"$pair")"
  if [ "$kind" != oci-image ]; then
    warn "the artifact $(jq -r .artifact.artifact <<<"$pair") of $what is of kind $kind, not oci-image, and goes to the oci-registry target $(jq -r .target.name <<<"$pair"): skipped"
  fi
done <"$work/pairs"
jq -c 'select(.artifact.kind == "oci-image")' "$work/pairs" >"$work/oci.pairs"
[ -s "$work/oci.pairs" ] || exit 0

jq -r '.artifact.files[].name' "$work/oci.pairs" | LC_ALL=C sort -u >"$work/send.names"
dir_has_files "$files" "the files of $what"
tag_require "$repo" "$files" "$work/send.names"

# Every pair is probed before anything is written.
: >"$work/plan"
conflicts=""
n=0
while IFS= read -r pair; do
  n=$((n + 1))
  artifact="$(jq -r .artifact.artifact <<<"$pair")"
  [ "$(jq '.artifact.files | length' <<<"$pair")" = 1 ] ||
    fail "the oci-image artifact $artifact of $what names $(jq '.artifact.files | length' <<<"$pair") files; release-oci pushes one layout archive"
  name="$(jq -r '.artifact.files[0].name' <<<"$pair")"
  registry="$(jq -r '.target.registry // ""' <<<"$pair")"
  repository="$(jq -r '.target.repository // ""' <<<"$pair")"
  [ -n "$registry" ] && [ -n "$repository" ] ||
    fail "the oci-registry target $(jq -r .target.name <<<"$pair") names no registry or repository"
  ref="$registry/$repository"
  layout="$work/layout-$n"
  digest="$(oci_layout_digest "$files/$name" "$layout")"
  remote="$(oci_digest "$ref:$version")"
  if [ "$remote" = absent ]; then
    action=push
  elif [ "$remote" = "$digest" ]; then
    action=present
    say "$ref:$version is in the registry at $digest: not pushed again"
  else
    conflicts="$conflicts $ref:$version (the registry has $remote, $name is $digest)"
    continue
  fi
  jq -c --arg action "$action" --arg layout "$layout" --arg ref "$ref" --arg digest "$digest" \
    '. + {action: $action, layout: $layout, ref: $ref, digest: $digest}' <<<"$pair" >>"$work/plan"
done <"$work/oci.pairs"
[ -z "$conflicts" ] ||
  fail "the registry holds other builds of $what:$conflicts. A published version cannot change: nothing was pushed"

while IFS= read -r item; do
  ref="$(jq -r .ref <<<"$item")"
  digest="$(jq -r .digest <<<"$item")"
  target="$(jq -r .target.name <<<"$item")"
  if [ "$(jq -r .action <<<"$item")" = push ]; then
    # Probed again: another pair of this run may have pushed it.
    remote="$(oci_digest "$ref:$version")"
    if [ "$remote" = absent ]; then
      crane push "$(jq -r .layout <<<"$item")" "$ref:$version" >"$work/pushed" </dev/null ||
        fail "crane push of $ref:$version to $target failed"
      pushed="$(sed -n 's/.*@//p' "$work/pushed" | tail -n 1)"
      [ "$pushed" = "$digest" ] ||
        fail "crane pushed $ref:$version as ${pushed:-an unknown digest}, not the layout's $digest"
      say "pushed $ref:$version at $digest"
    elif [ "$remote" != "$digest" ]; then
      fail "$ref:$version appeared in the registry at $remote meanwhile, not at $digest"
    fi
  fi
  while IFS= read -r channel_tag; do
    [ -n "$channel_tag" ] || continue
    state="$(oci_channel "$ref" "$channel_tag" "$version" "$digest")"
    case "$state" in
      ours)
        say "$ref:$channel_tag points at $version already"
        continue
        ;;
      higher\ *)
        warn "$ref:$channel_tag points at ${state#higher }, higher than $version: left there"
        continue
        ;;
    esac
    crane tag "$ref@$digest" "$channel_tag" >&2 </dev/null ||
      fail "could not point $ref:$channel_tag at $version"
    say "pointed $ref:$channel_tag at $version"
  done < <(jq -r '.target.channel_tags // [] | .[]' <<<"$item")
done <"$work/plan"
say "$what is in every oci-registry target it goes to"
