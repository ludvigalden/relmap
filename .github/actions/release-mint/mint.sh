#!/usr/bin/env bash
# The release-mint action: creates the annotated tag of one release
# decision at its build commit, the release's commitment. It runs after
# the build and after what can be staged privately, before anything is
# published: every publisher reads the tag and refuses files it does
# not list.
#
# The message is the decision's tag_message, a blank line, and the
# sha256sum lines of every file of the release (all artifacts, all
# platforms), sorted by name; then, when the release has OCI image
# layout archives (*.oci.tar), a blank line and an `oci sha256:DIGEST
# FILE` line for each, its manifest digest, which is what a deploy
# pins the image by. A release of no files (source tags) carries the
# tag_message alone. The tag is written through the Git database API:
# a tag object, then the ref, whose creation fails when the ref exists,
# so a tag made meanwhile is never taken over.
#
# Inputs come from INPUT_* variables the action sets; results are step
# outputs.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-mint
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
# shellcheck source=../release-lib/oci.sh
. "$lib/oci.sh"
release_init
# A release of no files gets its tag: the tag is all it publishes.
RELEASE_FILES_OPTIONAL=1

decision_load "${INPUT_RELEASE:?the release input is empty}"
files="${INPUT_FILES:?the files input is empty}"
repo="${INPUT_REPOSITORY:-${GITHUB_REPOSITORY:-}}"
[ -n "$repo" ] || fail "no repository to mint $tag in: give the repository input"

[ ! -s "$work/release.names" ] || dir_has_files "$files" "the files of $what"
files_check "$files" "$work/release.names" "$work/built.sums"
say "built $(wc -l <"$work/release.names" | tr -d ' ') file(s) of $what"

# The manifest digest of each OCI image layout archive, sorted by name
# as release.names is.
n=0
while IFS= read -r name; do
  case "$name" in *.oci.tar) ;; *) continue ;; esac
  n=$((n + 1))
  digest="$(oci_layout_digest "$files/$name" "$work/layout-$n")"
  printf 'oci %s  %s\n' "$digest" "$name"
done <"$work/release.names" >"$work/built.oci"

tag_read "$repo"
created=false
if [ "$tag_state" = minted ]; then
  # A tag minted before must list exactly these digests; a rebuild with
  # other bytes is not this release.
  if ! cmp -s "$work/built.sums" "$work/tag.sums"; then
    differ="$(awk '{ f = $0; sub(/^[^ ]+  /, "", f) }
      NR == FNR { built[f] = $1; next }
      built[f] != $1 { printf " %s (built %s, the tag lists %s)", f, built[f], $1 }' \
      "$work/built.sums" "$work/tag.sums")"
    fail "the tag $tag in $repo lists other digests than the files of $what:$differ. The build is not the one minted: rebuild from $commit reproducibly, or use the files that were minted: nothing was changed"
  fi
  if [ -s "$work/built.oci" ] && [ ! -s "$work/tag.oci" ]; then
    # A tag minted before the OCI lines existed stays as it is: a tag
    # is never rewritten.
    warn "the tag $tag in $repo was minted before release-mint listed OCI manifest digests: it stands as it is, and relmap deploy refuses to deploy an image of $what from it (tag-incomplete)"
  elif ! cmp -s "$work/built.oci" "$work/tag.oci"; then
    fail "the tag $tag in $repo lists other OCI manifest digests than the image layouts of $what: $(tr '\n' ' ' <"$work/tag.oci"); built: $(tr '\n' ' ' <"$work/built.oci"). The build is not the one minted: nothing was changed"
  fi
  say "the tag $tag exists at $commit with these digests: nothing to do"
else
  [ "$word" = release ] ||
    fail "decide says $what is published, but $repo has no tag $tag: fetch the tags and decide again"
  if [ -s "$work/built.sums" ]; then
    {
      printf '%s\n\n' "$tag_message"
      cat "$work/built.sums"
      if [ -s "$work/built.oci" ]; then
        echo
        cat "$work/built.oci"
      fi
    } >"$work/message"
  else
    printf '%s\n' "$tag_message" >"$work/message"
  fi
  jq -n --arg tag "$tag" --rawfile message "$work/message" --arg commit "$commit" \
    '{tag: $tag, message: $message, object: $commit, type: "commit"}' >"$work/tag.json"
  object="$(api -X POST "repos/$repo/git/tags" --input "$work/tag.json")" ||
    ref_failed "could not create the tag object of $tag in $repo"
  jq -n --arg ref "refs/tags/$tag" --arg sha "$(jq -r .sha <<<"$object")" \
    '{ref: $ref, sha: $sha}' >"$work/ref.json"
  api -X POST "repos/$repo/git/refs" --input "$work/ref.json" >/dev/null ||
    ref_failed "could not create the tag $tag in $repo (it may have been created meanwhile: run again to check it)"
  created=true
  say "minted the tag $tag at $commit in $repo"
fi

out tag "$tag"
out created "$created"
out_lines sums "$work/built.sums"
out_lines oci "$work/built.oci"
