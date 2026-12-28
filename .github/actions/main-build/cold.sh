#!/usr/bin/env bash
# Whether the build job of the main-build workflow goes on when it found
# no cache: a build from nothing costs up to three times one with a
# cache, so while the cache fails there is one every INPUT_HOURS hours,
# not one a merge. A merge that is passed over is built with the next.
#
# Inputs (environment): INPUT_MATCHED (the key of the cache restored,
# empty for none), INPUT_HOURS, GITHUB_REPOSITORY, GITHUB_EVENT_NAME and
# GH_TOKEN, which may read contents. Writes skip=true or skip=false to
# GITHUB_OUTPUT.
set -euo pipefail

answer() {
  echo "skip=$1" >>"${GITHUB_OUTPUT:?}"
  exit 0
}
pass_over() {
  echo "::warning title=main-build::no cache was found, and $1 less than $hours hours ago: this commit is not built, the next push after that is" >&2
  answer true
}

repo="${GITHUB_REPOSITORY:?}" hours="${INPUT_HOURS:?}"
if [ -n "${INPUT_MATCHED:-}" ] || [ "${GITHUB_EVENT_NAME:?}" != push ]; then answer false; fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
if ! gh api "repos/$repo/releases/tags/main-build" >"$work/release.json" 2>"$work/refusal"; then
  if grep -q 'HTTP 404' "$work/refusal"; then answer false; fi
  pass_over "GitHub does not say whether one was built"
fi
since="$(date -u -d "$hours hours ago" +%Y-%m-%dT%H:%M:%SZ)"
for name in main.json main-failed.json; do
  id="$(jq -r --arg n "$name" '[.assets[] | select(.name == $n) | .id][0] // empty' "$work/release.json")"
  [ -n "$id" ] || continue
  gh api -H "Accept: application/octet-stream" "repos/$repo/releases/assets/$id" >"$work/file" 2>/dev/null || continue
  time="$(jq -r '.time // empty' "$work/file" 2>/dev/null)" || continue
  if [[ "$time" > "$since" ]]; then pass_over "a build was made"; fi
done
answer false
