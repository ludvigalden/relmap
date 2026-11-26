#!/usr/bin/env bash
# The release-github action: one release decision of `relmap decide`
# as a GitHub release, in two steps a release's pipeline runs on either
# side of release-mint:
#
#   stage    check the built files are the ones the decision sends to
#            the target, write their SHA256SUMS, and put them
#            on a draft release, which nobody but the repository's
#            writers sees;
#   publish  once the tag is minted, check the draft carries what the
#            tag lists and turn it into the release.
#
# A draft is staged before the tag is minted so that the minted tag
# names files that are already uploaded; publishing a release whose tag
# does not exist would make GitHub create a lightweight tag itself.
# Once minted, the tag's digest list is what the release must carry: a
# staging re-run with files rebuilt to other digests keeps the draft's
# assets that match the tag rather than replacing them, and fails when
# neither does. A published release is never changed, only checked
# against the tag.
#
# Inputs come from INPUT_* variables the action sets.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-github
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
release_init

step="${INPUT_STEP:-}"
case "$step" in
  stage | publish) ;;
  "") fail "the step input is empty: give stage (before release-mint) or publish (after it)" ;;
  *) fail "the step input is '$step': give stage (before release-mint) or publish (after it)" ;;
esac
decision_load "${INPUT_RELEASE:?the release input is empty}"
report_unknown_kinds

# The github-release target: the one named, else the only one any of
# the decision's artifacts goes to.
targets="$(targets_of github-release "${INPUT_TARGET:-}")"
case "$(jq length <<<"$targets")" in
  1) ;;
  0) fail "no artifact of $what goes to a github-release target${INPUT_TARGET:+ named $INPUT_TARGET}" ;;
  *) fail "$what goes to several github-release targets ($(jq -r 'map(.name) | join(", ")' <<<"$targets")): name one with the target input" ;;
esac
target="$(jq -r '.[0].name' <<<"$targets")"
repo="$(jq -r '.[0].repo // ""' <<<"$targets")"
[ -n "$repo" ] || fail "the target $target names no repository"

files_for_target "$target" >"$work/expected"
[ -s "$work/expected" ] || fail "the artifacts of $what that go to $target name no files"

# The tag, when it exists, decides the digests: it must be this
# release's annotated tag at the build commit, else nothing is touched.
if [ "$step" = stage ]; then
  files="${INPUT_FILES:?the files input is empty: stage uploads the built files}"
  # The other files of the release may be there too: one download of a
  # release's every artifact serves both this step and release-mint.
  dir_has_files "$files" "the files of $what for $target"
  files_check "$files" "$work/expected" "$work/built.sums" "$target" "$work/release.names"
  say "built $(wc -l <"$work/expected" | tr -d ' ') file(s) of $what for $repo"
  tag_read "$repo"
  if [ "$tag_state" = minted ]; then
    say "the tag $tag exists at $commit with this release's message"
    sums_for "$work/tag.sums" "$work/expected" >"$work/SHA256SUMS"
  else
    cp "$work/built.sums" "$work/SHA256SUMS"
  fi
  cp "$work/SHA256SUMS" "$files/SHA256SUMS"
else
  tag_read "$repo" wait
  [ "$tag_state" = minted ] ||
    fail "the tag $tag of $what is not in $repo: run release-mint between the stage and publish steps"
  sums_for "$work/tag.sums" "$work/expected" >"$work/SHA256SUMS"
fi

releases_of_tag "$repo"

# For a release published already: it must carry what the tag says.
published="$(jq -c '[.[] | select(.draft | not)] | first // empty' "$work/ours.json")"
if [ -n "$published" ]; then
  [ "$tag_state" = minted ] ||
    fail "a published release of $tag exists in $repo, but no annotated tag of this release: fix it by hand"
  if ! bad="$(assets_verify "$published" "$repo" "$work/expected" "$work/SHA256SUMS")"; then
    fail "the published release $tag in $repo does not carry what its tag lists:$bad"
  fi
  say "$tag is published in $repo with the files its tag lists: nothing to do"
  exit 0
fi

draft="$(jq -c 'first // empty' "$work/ours.json")"
if [ "$(jq length "$work/ours.json")" -gt 1 ]; then
  warn "$repo has $(jq length "$work/ours.json") draft releases of $tag; using the oldest, $(jq -r .id <<<"$draft")"
fi

if [ "$step" = publish ]; then
  [ -n "$draft" ] ||
    fail "$repo has no draft release of $tag to publish: run the stage step first"
  draft_id="$(jq -r .id <<<"$draft")"
  if ! bad="$(assets_verify "$draft" "$repo" "$work/expected" "$work/SHA256SUMS")"; then
    fail "the draft release $draft_id of $tag does not carry what its tag lists:$bad. Run the stage step again: nothing was published"
  fi
  jq -n --arg commit "$commit" '{draft: false, target_commitish: $commit}' >"$work/publish.json"
  published="$(api -X PATCH "repos/$repo/releases/$draft_id" --input "$work/publish.json")" ||
    ref_failed "could not publish the draft release $draft_id of $tag"
  if ! bad="$(assets_verify "$published" "$repo" "$work/expected" "$work/SHA256SUMS")"; then
    fail "the release $tag was published, but does not carry what its tag lists:$bad"
  fi
  say "published $what as $(jq -r '.html_url // .id' <<<"$published")"
  exit 0
fi

# stage ---------------------------------------------------------------

body="$what, built from $commit."
[ -n "$record" ] && body="$body The release record is \`$record\`."
body="$body SHA256SUMS lists the SHA-256 digest of each file; the annotation of the tag $tag lists the same."
prerelease=false
case "$version" in *-*) prerelease=true ;; esac

if [ -z "$draft" ]; then
  jq -n --arg tag "$tag" --arg commit "$commit" --arg name "$what" \
    --arg body "$body" --argjson pre "$prerelease" \
    '{tag_name: $tag, target_commitish: $commit, name: $name, body: $body,
      draft: true, prerelease: $pre}' >"$work/create.json"
  draft="$(api -X POST "repos/$repo/releases" --input "$work/create.json")" ||
    ref_failed "could not create a draft release of $tag in $repo"
  say "created the draft release $(jq -r .id <<<"$draft") of $tag"
else
  say "staging on the existing draft release $(jq -r .id <<<"$draft") of $tag"
fi
draft_id="$(jq -r .id <<<"$draft")"

# The digest the draft must carry for a file.
wanted() {
  if [ "$1" = SHA256SUMS ]; then
    sha256_of "$work/SHA256SUMS"
  else
    sum_of "$1" "$work/SHA256SUMS"
  fi
}

# The assets: a same-named asset is replaced only when its digest is
# not the one wanted, and only while the release is a draft; an asset
# of no file of this release goes.
upload_url="https://uploads.github.com/repos/$repo/releases/$draft_id/assets"
jq -r '.assets[].name' <<<"$draft" >"$work/draft.names"
while IFS= read -r name; do
  [ -n "$name" ] || continue
  if ! grep -qxF "$name" "$work/expected" && [ "$name" != SHA256SUMS ]; then
    id="$(jq -r --arg n "$name" '.assets[] | select(.name == $n) | .id' <<<"$draft")"
    api -X DELETE "repos/$repo/releases/assets/$id" >/dev/null ||
      api_failed "could not delete the stray asset $name of the draft $draft_id"
    say "deleted $name from the draft: no file of this release"
  fi
done <"$work/draft.names"
while IFS= read -r name; do
  want="$(wanted "$name")"
  if [ "$name" = SHA256SUMS ]; then
    path="$work/SHA256SUMS"
  else
    path="$files/$name"
  fi
  asset="$(jq -c --arg n "$name" '.assets[] | select(.name == $n)' <<<"$draft")"
  if [ -n "$asset" ]; then
    got="$(asset_digest "$asset" "$repo")"
    if [ "$got" = "$want" ]; then
      say "$name is on the draft already"
      continue
    fi
  fi
  if [ "$(sha256_of "$path")" != "$want" ]; then
    fail "the tag $tag lists $want for $name, and neither the built file nor the draft holds it: rebuild from $commit reproducibly, or delete the draft and the tag by hand"
  fi
  if [ -n "$asset" ]; then
    api -X DELETE "repos/$repo/releases/assets/$(jq -r .id <<<"$asset")" >/dev/null ||
      api_failed "could not replace the asset $name of the draft $draft_id"
  fi
  api -X POST "$upload_url?name=$name" -H "Content-Type: application/octet-stream" \
    --input "$path" >/dev/null ||
    api_failed "could not upload $name to the draft $draft_id"
  say "uploaded $name"
done < <(cat "$work/expected" && echo SHA256SUMS)
say "staged $what on the draft release $draft_id of $repo"
