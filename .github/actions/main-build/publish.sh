#!/usr/bin/env bash
# The publish job of the main-build workflow: puts one build on the
# repository's rolling prerelease `main-build`, or records there that a
# commit has none. See README.md beside this file for the contract with
# the readers.
#
#   publish.sh publish       INPUT_DIR holds build.json and its archive
#   publish.sh failed STEP   STEP (build or publish) failed, or the
#                            minutes are used up (limit)
#
# Inputs (environment): GITHUB_REPOSITORY, GITHUB_SHA, INPUT_TOOL,
# INPUT_RUN (the run's URL), INPUT_BRANCH (the default branch) and
# GH_TOKEN, which may write contents. It runs nothing from the caller's
# repository.
#
# Runs are one at a time (the workflow's concurrency group), and any
# may be cut off anywhere: each step leaves the prerelease readable, and
# the next run finishes or clears what an earlier one left.
set -euo pipefail

TAG=main-build
CURRENT=main.json
NEXT=main.next.json
FAILED=main-failed.json
KEEP=3 # builds, the current one included

say() { echo "main-build: $*" >&2; }
fail() {
  echo "::error title=main-build::$*" >&2
  exit 1
}

repo="${GITHUB_REPOSITORY:?}" sha="${GITHUB_SHA:?}" tool="${INPUT_TOOL:?}" run="${INPUT_RUN:?}" branch="${INPUT_BRANCH:?}"
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || fail "GITHUB_SHA is '$sha', not a commit"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
now="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

# api ARG...: `gh api`, tried again twice; a refusal GitHub means (4xx)
# is not tried again. The answer is on stdout; HTTP 404 is exit 4.
api() {
  local try status
  for try in 1 2 3; do
    status=0
    gh api "$@" >"$work/answer" 2>"$work/refusal" || status=$?
    if [ "$status" = 0 ]; then
      cat "$work/answer"
      return 0
    fi
    if grep -q 'HTTP 404' "$work/refusal"; then return 4; fi
    if grep -q 'HTTP 4' "$work/refusal" && ! grep -qE 'HTTP 4(08|29)' "$work/refusal"; then break; fi
    [ "$try" = 3 ] || sleep "${RETRY_WAIT:-$((try * 5))}"
  done
  sed 's/^/  gh: /' "$work/refusal" >&2
  return 1
}

# The tag, made once, on a commit that is no part of main's history: a
# program that looks for the release of a commit by its tags must never
# find this one. It never moves: a tag that moves breaks `git fetch
# --tags` in every clone that has it. main.json names the commit built.
tag_made() {
  local status=0
  api "repos/$repo/git/ref/tags/$TAG" >/dev/null || status=$?
  [ "$status" = 4 ] || return "$status"
  jq -n --arg text "The tag $TAG holds the prerelease with the builds of main; its main.json names the commit built."$'\n' \
    '{tree: [{path: "README.md", mode: "100644", type: "blob", content: $text}]}' >"$work/tree.json"
  api -X POST "repos/$repo/git/trees" --input "$work/tree.json" >"$work/made.json" || return 1
  jq '{message: "No commit of main: it holds the tag of the builds of main", tree: .sha, parents: []}' \
    "$work/made.json" >"$work/commit.json"
  api -X POST "repos/$repo/git/commits" --input "$work/commit.json" >"$work/made.json" || return 1
  jq --arg ref "refs/tags/$TAG" '{ref: $ref, sha: .sha}' "$work/made.json" >"$work/ref.json"
  # Made, though the answer was lost, it is there to read.
  api -X POST "repos/$repo/git/refs" --input "$work/ref.json" >/dev/null ||
    api "repos/$repo/git/ref/tags/$TAG" >/dev/null
}

# The prerelease, made on first use.
release_open() {
  local status=0
  api "repos/$repo/releases/tags/$TAG" >"$work/release.json" || status=$?
  if [ "$status" = 4 ]; then
    tag_made || fail "the tag $TAG could not be made"
    jq -n --arg tag "$TAG" --arg branch "$branch" '{tag_name: $tag, target_commitish: $branch,
      name: "Builds of main", prerelease: true, make_latest: "false",
      body: "Not a release. The newest checked builds of the default branch, which sessions install; `main.json` names the current one. Replaced by a workflow at each merge that changes what is built."}' \
      >"$work/new.json"
    # Made, though the answer was lost, it is there to read.
    api -X POST "repos/$repo/releases" --input "$work/new.json" >"$work/release.json" ||
      api "repos/$repo/releases/tags/$TAG" >"$work/release.json" ||
      fail "the prerelease $TAG could not be made"
    say "made the prerelease $TAG"
  elif [ "$status" != 0 ]; then
    fail "the prerelease $TAG could not be read"
  fi
  id="$(jq -r .id "$work/release.json")"
  # Marked as a release by hand, it would become releases/latest.
  if [ "$(jq -r .prerelease "$work/release.json")" != true ]; then
    echo '{"prerelease": true, "make_latest": "false"}' >"$work/pre.json"
    api -X PATCH "repos/$repo/releases/$id" --input "$work/pre.json" >/dev/null ||
      fail "$TAG is not marked a prerelease, and could not be"
    say "marked $TAG a prerelease again"
  fi
  assets_read
}

assets_read() {
  api --paginate "repos/$repo/releases/$id/assets?per_page=100" >"$work/pages.json" ||
    fail "the files of $TAG could not be listed"
  jq -s 'add // []' "$work/pages.json" >"$work/assets.json"
}
# asset_id NAME [STATE]: the asset's id, or nothing.
asset_id() { jq -r --arg n "$1" --arg s "${2:-}" '[.[] | select(.name == $n and ($s == "" or .state == $s)) | .id][0] // empty' "$work/assets.json"; }
# archive_there MANIFEST: whether the archive it names is there, with the
# bytes it says as far as GitHub tells.
archive_there() {
  jq -e --slurpfile m "$1" 'any(.[]; .name == $m[0].file and .state == "uploaded"
    and (.digest == null or .digest == "sha256:" + $m[0].sha256))' "$work/assets.json" >/dev/null
}
asset_get() { api -H "Accept: application/octet-stream" "repos/$repo/releases/assets/$1"; }
# asset_delete ID: gone already is as good.
asset_delete() {
  local status=0
  api -X DELETE "repos/$repo/releases/assets/$1" >/dev/null || status=$?
  [ "$status" = 0 ] || [ "$status" = 4 ]
}
# asset_put FILE NAME: uploads under a name nothing complete has, and
# holds what GitHub says it received to the file. The asset's id is in
# $put: a listing may lag behind.
asset_put() {
  local old sum have try
  sum="$(sha256sum "$1" | cut -d' ' -f1)"
  for try in 1 2 3; do
    assets_read
    old="$(asset_id "$2")"
    # The manifest in use, by a list that still has its former name.
    [ "$old" != "$live" ] || old=""
    if [ -n "$old" ]; then asset_delete "$old" || fail "an old $2 could not be deleted"; fi
    if gh api -X POST "https://uploads.github.com/repos/$repo/releases/$id/assets?name=$2" \
      -H "Content-Type: application/octet-stream" --input "$1" >"$work/put.json" 2>"$work/refusal"; then
      have="$(jq -r 'select(.state == "uploaded") | .digest // empty' "$work/put.json")"
      # An answer without a digest: hash what GitHub serves instead.
      if [ -z "$have" ] && jq -e '.state == "uploaded"' "$work/put.json" >/dev/null &&
        asset_get "$(jq -r .id "$work/put.json")" >"$work/served"; then
        have="sha256:$(sha256sum "$work/served" | cut -d' ' -f1)"
      fi
      if [ "$have" = "sha256:$sum" ]; then
        put="$(jq -r .id "$work/put.json")"
        assets_read
        return 0
      fi
      say "GitHub received $2 as ${have:-nothing}, not sha256:$sum"
    else
      sed 's/^/  gh: /' "$work/refusal" >&2
    fi
    [ "$try" = 3 ] || sleep "${RETRY_WAIT:-$((try * 5))}"
  done
  return 1
}

# rename_next ID: tried for longer than other calls, refusals included:
# there is no $CURRENT until it is done, and GitHub may hold the deleted
# one's name for a moment.
rename_next() {
  local try
  jq -n --arg name "$CURRENT" '{name: $name}' >"$work/name.json"
  for try in 1 2 3 4; do
    if api -X PATCH "repos/$repo/releases/assets/$1" --input "$work/name.json" >/dev/null; then
      live="$1"
      return 0
    fi
    [ "$try" = 4 ] || sleep "${RETRY_WAIT:-$((try * 10))}"
  done
  return 1
}

# A manifest is one only with a commit, an archive and its sum.
is_manifest() {
  jq -e '(.commit | test("^[0-9a-f]{40}$")) and (.sha256 | test("^[0-9a-f]{64}$")) and (.file | length > 0)' "$1" >/dev/null 2>&1
}

# The build published now, in $work/current.json ({} for none). A run
# cut off between deleting main.json and renaming the new one left a
# complete main.next.json, which is finished here. Its asset is $live;
# $broken where its archive is gone.
live="" broken=""
current_read() {
  local asset next
  echo '{}' >"$work/current.json"
  asset="$(asset_id "$CURRENT" uploaded)"
  if [ -z "$asset" ]; then
    next="$(asset_id "$NEXT" uploaded)"
    [ -n "$next" ] || return 0
    asset_get "$next" >"$work/next.json" || fail "$NEXT could not be read"
    is_manifest "$work/next.json" && archive_there "$work/next.json" || return 0
    next_clear
    rename_next "$next" || fail "$NEXT of a run that was cut off could not be renamed"
    say "finished the publishing of $(jq -r .commit "$work/next.json"), which was cut off"
    assets_read
    asset="$next"
  fi
  live="$asset"
  asset_get "$asset" >"$work/read.json" || fail "$CURRENT could not be read"
  if ! is_manifest "$work/read.json"; then
    echo "::warning title=main-build::$CURRENT is no manifest; it is replaced" >&2
  else
    if ! archive_there "$work/read.json"; then
      echo "::warning title=main-build::$(jq -r .file "$work/read.json"), which $CURRENT names, is gone or changed" >&2
      broken=1
    fi
    mv "$work/read.json" "$work/current.json"
  fi
}
# Frees the name $CURRENT: from the manifest in use, whatever a list
# that lags behind calls it, and from an incomplete one (an upload cut
# off).
next_clear() {
  local old
  for old in $(printf '%s\n' "$live" "$(asset_id "$CURRENT")" | sort -u); do
    asset_delete "$old" || fail "the old $CURRENT could not be deleted"
  done
}

# relation A B: how B stands to A: identical, ahead, behind, diverged,
# or gone where GitHub knows no such commit any more.
relation() {
  local status=0 answer
  [ "$1" != "$2" ] || { echo identical; return; }
  answer="$(api "repos/$repo/compare/$1...$2?per_page=1")" || status=$?
  case "$status" in
    0) jq -r .status <<<"$answer" ;;
    4) echo gone ;;
    *) return 1 ;;
  esac
}

on_main() {
  local how
  how="$(relation "$1" "$branch")" || fail "$1 and $branch could not be compared"
  [ "$how" = ahead ] || [ "$how" = identical ]
}

# newer A [B]: whether B, this run's commit by default, takes A's place:
# a later one on main does. Where main was rewritten and A is no longer
# on it, one on main does, an earlier one included.
newer() {
  local how b="${2:-$sha}"
  how="$(relation "$1" "$b")" || fail "$1 and $b could not be compared"
  [ "$how" != identical ] || return 1
  if [ "$how" = behind ] && on_main "$1"; then return 1; fi
  on_main "$b"
}

# superseded CURRENT: whether this run's commit has no place to take:
# not that of the build published, unless that is this commit's own and
# its archive is gone; and none at all when it is not on main.
superseded() {
  if [ -z "$1" ]; then
    if on_main "$sha"; then return 1; fi
  elif [ -n "$broken" ] && [ "$1" = "$sha" ]; then
    return 1
  elif newer "$1"; then
    return 1
  fi
}

failure_commit() {
  local asset
  asset="$(asset_id "$FAILED" uploaded)"
  [ -n "$asset" ] || return 0
  asset_get "$asset" >"$work/failure.json" || fail "$FAILED could not be read"
  jq -r '.commit // empty' "$work/failure.json" 2>/dev/null || true
}

# failure_clear PUBLISHED: a failure of that commit or an earlier one is
# answered by its build; one of a later commit stays.
failure_clear() {
  local commit asset
  asset="$(asset_id "$FAILED")"
  [ -n "$asset" ] || return 0
  commit="$(failure_commit)"
  if [ -n "$commit" ] && [ "$commit" != "$1" ] && ! newer "$commit" "$1"; then
    say "the failure of $commit, a later commit, stays"
    return 0
  fi
  asset_delete "$asset" || fail "$FAILED could not be deleted"
}

# Everything the manifest does not name goes: builds past the kept
# ones, and what runs that were cut off left. Only by a listing that
# shows the switch: an older one still calls the manifest $NEXT.
prune() {
  local asset name
  if [ "$(asset_id "$CURRENT")" != "$1" ]; then
    say "GitHub's list of files lags behind; the next run clears the old ones"
    return 0
  fi
  while IFS=$'\t' read -r asset name; do
    if asset_delete "$asset"; then say "deleted $name"; else
      echo "::warning title=main-build::$name could not be deleted; the next run tries again" >&2
    fi
  done < <(jq -r --slurpfile m "$work/manifest.json" --arg c "$CURRENT" --arg f "$FAILED" '
    ([$c, $f, $m[0].file] + [$m[0].previous[].file]) as $keep
    | .[] | select(.name as $n | $keep | index($n) | not) | "\(.id)\t\(.name)"' "$work/assets.json")
}

publish() {
  local dir="${INPUT_DIR:?}" file current next
  is_manifest "$dir/build.json" || fail "$dir/build.json describes no build"
  [ "$(jq -r .commit "$dir/build.json")" = "$sha" ] || fail "the build is of $(jq -r .commit "$dir/build.json"), not of this run's $sha"
  file="$(jq -r .file "$dir/build.json")"
  [ -f "$dir/$file" ] && [ "$(sha256sum "$dir/$file" | cut -d' ' -f1)" = "$(jq -r .sha256 "$dir/build.json")" ] ||
    fail "$file is not the archive build.json describes"
  release_open
  current_read
  current="$(jq -r '.commit // empty' "$work/current.json")"
  if superseded "$current"; then
    say "${current:-nothing} is published, and this commit does not take its place: nothing to do"
    [ -z "$current" ] || failure_clear "$current"
    return 0
  fi
  # The older builds a reader can go back to, those still there; not one
  # of this commit, whose archive is replaced.
  jq --arg now "$now" --arg run "$run" --arg new "$file" --argjson keep "$((KEEP - 1))" \
    --slurpfile cur "$work/current.json" --slurpfile assets "$work/assets.json" '
    [$assets[0][] | select(.state == "uploaded")] as $there
    | . + {time: $now, run: $run,
        previous: ([$cur[0] | select(.commit) | del(.previous, .schema, .tool)] + ($cur[0].previous // [])
          | map(select(. as $b | any($there[]; .name == $b.file and (.digest == null or .digest == "sha256:" + $b.sha256)))) | map(select(.file != $new)) | .[:$keep])}' "$dir/build.json" >"$work/manifest.json"
  asset_put "$dir/$file" "$file" || fail "$file could not be uploaded"
  asset_put "$work/manifest.json" "$NEXT" || fail "$NEXT could not be uploaded"
  next="$put"
  # The switch: main.json is missing between these two calls.
  next_clear
  rename_next "$next" || fail "$NEXT could not be renamed to $CURRENT; the next run does it"
  say "published $file: $tool $(jq -r .version "$work/manifest.json")"
  assets_read
  failure_clear "$sha"
  prune "$next"
}

failed() {
  local step="$1" current recorded
  release_open
  current_read
  current="$(jq -r '.commit // empty' "$work/current.json")"
  if superseded "$current"; then
    say "${current:-nothing} is published, and this commit does not take its place: the failure is not recorded"
    # One of an earlier commit may stand, where the run that published
    # was cut off.
    [ -z "$current" ] || failure_clear "$current"
    return 0
  fi
  recorded="$(failure_commit)"
  if [ -n "$recorded" ] && [ "$recorded" != "$sha" ] && ! newer "$recorded"; then
    say "the failure of $recorded, a later commit, is recorded: this one is not"
    return 0
  fi
  jq -n --arg tool "$tool" --arg commit "$sha" --arg time "$now" --arg run "$run" --arg step "$step" \
    '{schema: 1, tool: $tool, commit: $commit, time: $time, run: $run, step: $step}' >"$work/new-failure.json"
  asset_put "$work/new-failure.json" "$FAILED" || fail "$FAILED could not be uploaded"
  say "recorded that $sha has no build ($step): $run"
}

case "${1:-}" in
  publish) publish ;;
  failed)
    case "${2:-}" in build | publish | limit) failed "$2" ;; *) fail "usage: publish.sh failed build|publish|limit" ;; esac
    ;;
  *) fail "usage: publish.sh publish | failed build|publish|limit" ;;
esac
