#!/usr/bin/env bash
# Moves the major tag of a release just published (v0 for 0.3.0) to the
# release's commit, when no version tag of that major is higher. A
# repository that calls relmap's reusable workflow at @v0 then runs the
# newest release's workflow, and setup-relmap installs that release's
# archive instead of building relmap.
#
# Inputs (environment): VERSION (X.Y.Z), GITHUB_REPOSITORY, GH_TOKEN
# (one that may write tags, workflows included). gh and git on PATH.
set -euo pipefail

version="${VERSION:?}"
major="v${version%%.*}"
api="repos/$GITHUB_REPOSITORY"

# Every version tag of the major, the highest last.
highest="$(gh api --paginate "$api/git/matching-refs/tags/$major." --jq '.[].ref' |
  sed -n "s#^refs/tags/v\(${version%%.*}\.[0-9]*\.[0-9]*\)\$#\1#p" | sort -V | tail -1)"
if [ "$highest" != "$version" ]; then
  echo "$major stays: v${highest:-?} is higher than v$version"
  exit 0
fi

# The commit the version tag names, through an annotated tag object.
sha="$(gh api "$api/git/ref/tags/v$version" --jq .object.sha)"
kind="$(gh api "$api/git/ref/tags/v$version" --jq .object.type)"
while [ "$kind" = tag ]; do
  read -r sha kind < <(gh api "$api/git/tags/$sha" --jq '"\(.object.sha) \(.object.type)"')
done

if gh api "$api/git/ref/tags/$major" >/dev/null 2>&1; then
  gh api -X PATCH "$api/git/refs/tags/$major" -f sha="$sha" -F force=true >/dev/null
else
  gh api -X POST "$api/git/refs" -f ref="refs/tags/$major" -f sha="$sha" >/dev/null
fi
echo "$major -> v$version ($sha)"
