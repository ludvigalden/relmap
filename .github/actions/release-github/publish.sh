#!/usr/bin/env bash
# The release-github action: publishes one release decision of
# `relmap decide` as a GitHub release, in steps that can each be run
# again after a failure anywhere:
#
#   a. check  the built files are exactly the ones the decision names,
#             and write their SHA256SUMS;
#   b. stage  find or create a draft release for the tag, and upload
#             the files and SHA256SUMS to it;
#   c. mint   create the annotated tag at the build commit, whose
#             message is the decision's tag_message, a blank line and
#             the SHA256SUMS lines;
#   d. publish  turn the draft into the release.
#
# The tag is minted before the release is published because publishing
# a release whose tag does not exist makes GitHub create a lightweight
# tag itself. Once minted, the tag's digest list is what the release
# must carry: a re-run that rebuilt the files with other digests keeps
# the draft's assets that match the tag rather than replacing them, and
# fails when neither does. A published release is never changed, only
# checked against the tag.
#
# Inputs come from INPUT_* variables the action sets.
set -euo pipefail

fail() {
  echo "::error title=release-github::$*" >&2
  exit 1
}

say() {
  echo "release-github: $*" >&2
}

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The one place this script calls GitHub. Writes the response body to
# stdout, and keeps gh's error line in $work/api.err for callers that
# tell a missing object (HTTP 404) from a failure.
api() {
  gh api "$@" 2>"$work/api.err"
}

not_found() {
  grep -q 'HTTP 404' "$work/api.err"
}

api_failed() {
  cat "$work/api.err" >&2
  fail "$*"
}

sha256_of() {
  if command -v sha256sum >/dev/null; then
    sha256sum "$1"
  else
    shasum -a 256 "$1"
  fi | cut -d' ' -f1
}

release="${INPUT_RELEASE:?the release input is empty}"
files="${INPUT_FILES:?the files input is empty}"
jq -e '.decision == "release"' >/dev/null <<<"$release" ||
  fail "the release input is not a release decision of relmap decide"

line="$(jq -r .line <<<"$release")"
version="$(jq -r .version <<<"$release")"
tag="$(jq -r .tag <<<"$release")"
commit="$(jq -r .build_commit <<<"$release")"
tag_message="$(jq -r .tag_message <<<"$release")"
record="$(jq -r '.release // ""' <<<"$release")"
for field in line version tag commit tag_message; do
  case "${!field}" in "" | null) fail "the release decision has no $field" ;; esac
done

# The github-release target: the one named, else the only one any of
# the decision's artifacts goes to.
targets="$(jq -c --arg name "${INPUT_TARGET:-}" '
  [.components[].publish[].targets[]
   | select(.kind == "github-release")
   | select($name == "" or .name == $name)] | unique_by(.name)' <<<"$release")"
case "$(jq length <<<"$targets")" in
  1) ;;
  0) fail "no artifact of $line $version goes to a github-release target${INPUT_TARGET:+ named $INPUT_TARGET}" ;;
  *) fail "$line $version goes to several github-release targets ($(jq -r 'map(.name) | join(", ")' <<<"$targets")): name one with the target input" ;;
esac
target="$(jq -r '.[0].name' <<<"$targets")"
repo="$(jq -r '.[0].repo // ""' <<<"$targets")"
[ -n "$repo" ] || fail "the target $target names no repository"

# a. check -----------------------------------------------------------

jq -r --arg target "$target" '
  [.components[].publish[] | select(.to | index($target)) | .files[].name]
  | unique | .[]' <<<"$release" | LC_ALL=C sort >"$work/expected"
[ -s "$work/expected" ] || fail "the artifacts of $line $version that go to $target name no files"
if grep -qxF SHA256SUMS "$work/expected"; then
  fail "an artifact of $line $version names a file SHA256SUMS, which this action writes"
fi
[ -d "$files" ] || fail "the files directory $files does not exist"
(cd "$files" && find . -mindepth 1 -maxdepth 1 ! -name SHA256SUMS -print) |
  sed 's|^\./||' | LC_ALL=C sort >"$work/present"
if ! cmp -s "$work/expected" "$work/present"; then
  missing="$(comm -23 "$work/expected" "$work/present" | tr '\n' ' ')"
  extra="$(comm -13 "$work/expected" "$work/present" | tr '\n' ' ')"
  fail "$files does not hold exactly the files of $line $version for $target; missing: ${missing:-none}; unexpected: ${extra:-none}"
fi
while IFS= read -r name; do
  [ -f "$files/$name" ] || fail "$files/$name is not a regular file"
  printf '%s  %s\n' "$(sha256_of "$files/$name")" "$name"
done <"$work/expected" >"$work/built.sums"
say "built $(wc -l <"$work/expected" | tr -d ' ') file(s) of $line $version for $repo"

# The tag, when it exists already, decides the digests: it must be this
# release's annotated tag at the build commit, else nothing is touched.
minted=""
if ref="$(api "repos/$repo/git/ref/tags/$tag")"; then
  type="$(jq -r .object.type <<<"$ref")"
  [ "$type" = tag ] ||
    fail "the tag $tag exists in $repo as a lightweight tag (at $(jq -r .object.sha <<<"$ref")), not the annotated tag of $line $version: nothing was changed"
  object="$(api "repos/$repo/git/tags/$(jq -r .object.sha <<<"$ref")")" ||
    api_failed "could not read the tag object of $tag"
  peeled="$(jq -r '"\(.object.type) \(.object.sha)"' <<<"$object")"
  [ "$peeled" = "commit $commit" ] ||
    fail "the tag $tag in $repo points at $peeled, not at the build commit $commit of $line $version: nothing was changed"
  jq -r .message <<<"$object" >"$work/annotation"
  first="$(head -n 1 "$work/annotation")"
  [ "$first" = "$tag_message" ] ||
    fail "the tag $tag in $repo says '$first', not this release's '$tag_message': nothing was changed"
  # The digest lines: everything after the first blank line.
  sed '1,/^$/d' "$work/annotation" | sed '/^$/d' >"$work/tag.sums"
  # The tag must list exactly the files this release carries.
  cut -d' ' -f3- "$work/tag.sums" | LC_ALL=C sort >"$work/tag.names"
  cmp -s "$work/expected" "$work/tag.names" ||
    fail "the tag $tag lists other files than $line $version carries: $(tr '\n' ' ' <"$work/tag.names")"
  minted=yes
  say "the tag $tag exists at $commit with this release's message"
  cp "$work/tag.sums" "$work/SHA256SUMS"
elif not_found; then
  cp "$work/built.sums" "$work/SHA256SUMS"
else
  api_failed "could not look up the tag $tag in $repo"
fi
cp "$work/SHA256SUMS" "$files/SHA256SUMS"

# The digest the release must carry for a file.
wanted() {
  if [ "$1" = SHA256SUMS ]; then
    sha256_of "$work/SHA256SUMS"
  else
    awk -v n="$1" '{ f = $0; sub(/^[^ ]+  /, "", f); if (f == n) print $1 }' "$work/SHA256SUMS"
  fi
}

# The releases of the tag: drafts have no tag yet, so they are found by
# listing every release, not by asking for the tag.
api --paginate "repos/$repo/releases?per_page=100" | jq -s 'add // []' >"$work/releases.json" ||
  api_failed "could not list the releases of $repo"
jq -c --arg tag "$tag" '[.[] | select(.tag_name == $tag)] | sort_by(.id)' "$work/releases.json" >"$work/ours.json"

# The SHA-256 of a release asset: the digest GitHub reports for it, or
# the digest of its download where GitHub reports none. An upload that
# broke off leaves an asset that is not `uploaded`, which has none.
asset_digest() {
  local asset="$1" digest id
  if [ "$(jq -r '.state // "uploaded"' <<<"$asset")" != uploaded ]; then
    echo "incomplete"
    return
  fi
  digest="$(jq -r '.digest // ""' <<<"$asset")"
  case "$digest" in
    sha256:*)
      echo "${digest#sha256:}"
      return
      ;;
  esac
  id="$(jq -r .id <<<"$asset")"
  api -H "Accept: application/octet-stream" "repos/$repo/releases/assets/$id" >"$work/asset" ||
    api_failed "could not download the asset $(jq -r .name <<<"$asset") of $tag"
  sha256_of "$work/asset"
}

# Holds a release's assets to SHA256SUMS: every file, SHA256SUMS
# itself, and nothing else.
verify_assets() {
  local rel="$1" bad="" name got want
  for name in $(cat "$work/expected") SHA256SUMS; do
    asset="$(jq -c --arg n "$name" '.assets[] | select(.name == $n)' <<<"$rel")"
    if [ -z "$asset" ]; then
      bad="$bad $name (missing)"
      continue
    fi
    got="$(asset_digest "$asset")"
    want="$(wanted "$name")"
    [ "$got" = "$want" ] || bad="$bad $name (sha256 $got, the tag says $want)"
  done
  for name in $(jq -r '.assets[].name' <<<"$rel"); do
    grep -qxF "$name" "$work/expected" || [ "$name" = SHA256SUMS ] || bad="$bad $name (not of this release)"
  done
  if [ -n "$bad" ]; then
    echo "$bad"
    return 1
  fi
}

# d. for a release published already: it must carry what the tag says.
published="$(jq -c '[.[] | select(.draft | not)] | first // empty' "$work/ours.json")"
if [ -n "$published" ]; then
  [ -n "$minted" ] ||
    fail "a published release of $tag exists in $repo, but no annotated tag of this release: fix it by hand"
  if ! bad="$(verify_assets "$published")"; then
    fail "the published release $tag in $repo does not carry what its tag lists:$bad"
  fi
  say "$tag is published in $repo with the files its tag lists: nothing to do"
  exit 0
fi

# b. stage -------------------------------------------------------------

body="$line $version, built from $commit."
[ -n "$record" ] && body="$body The release record is \`$record\`."
body="$body SHA256SUMS lists the SHA-256 digest of each file; the annotation of the tag $tag lists the same."
prerelease=false
case "$version" in *-*) prerelease=true ;; esac

draft="$(jq -c 'first // empty' "$work/ours.json")"
if [ "$(jq length "$work/ours.json")" -gt 1 ]; then
  echo "::warning title=release-github::$repo has $(jq length "$work/ours.json") draft releases of $tag; using the oldest, $(jq -r .id <<<"$draft")" >&2
fi
if [ -z "$draft" ]; then
  jq -n --arg tag "$tag" --arg commit "$commit" --arg name "$line $version" \
    --arg body "$body" --argjson pre "$prerelease" \
    '{tag_name: $tag, target_commitish: $commit, name: $name, body: $body,
      draft: true, prerelease: $pre}' >"$work/create.json"
  draft="$(api -X POST "repos/$repo/releases" --input "$work/create.json")" ||
    api_failed "could not create a draft release of $tag in $repo"
  say "created the draft release $(jq -r .id <<<"$draft") of $tag"
else
  say "staging on the existing draft release $(jq -r .id <<<"$draft") of $tag"
fi
draft_id="$(jq -r .id <<<"$draft")"

# The assets: a same-named asset is replaced only when its digest is
# not the one wanted, and only while the release is a draft; an asset
# of no file of this release goes.
upload_url="https://uploads.github.com/repos/$repo/releases/$draft_id/assets"
for name in $(jq -r '.assets[].name' <<<"$draft"); do
  if ! grep -qxF "$name" "$work/expected" && [ "$name" != SHA256SUMS ]; then
    id="$(jq -r --arg n "$name" '.assets[] | select(.name == $n) | .id' <<<"$draft")"
    api -X DELETE "repos/$repo/releases/assets/$id" >/dev/null ||
      api_failed "could not delete the stray asset $name of the draft $draft_id"
    say "deleted $name from the draft: no file of this release"
  fi
done
for name in $(cat "$work/expected") SHA256SUMS; do
  want="$(wanted "$name")"
  if [ "$name" = SHA256SUMS ]; then
    path="$work/SHA256SUMS"
  else
    path="$files/$name"
  fi
  asset="$(jq -c --arg n "$name" '.assets[] | select(.name == $n)' <<<"$draft")"
  if [ -n "$asset" ]; then
    got="$(asset_digest "$asset")"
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
done

# c. mint --------------------------------------------------------------

if [ -z "$minted" ]; then
  { printf '%s\n\n' "$tag_message"; cat "$work/SHA256SUMS"; } >"$work/message"
  jq -n --arg tag "$tag" --rawfile message "$work/message" --arg commit "$commit" \
    '{tag: $tag, message: $message, object: $commit, type: "commit"}' >"$work/tag.json"
  object="$(api -X POST "repos/$repo/git/tags" --input "$work/tag.json")" ||
    api_failed "could not create the tag object of $tag"
  jq -n --arg ref "refs/tags/$tag" --arg sha "$(jq -r .sha <<<"$object")" \
    '{ref: $ref, sha: $sha}' >"$work/ref.json"
  # Creating the ref fails when it exists: a tag made since it was
  # looked up above is not taken over, and this run stops.
  api -X POST "repos/$repo/git/refs" --input "$work/ref.json" >/dev/null ||
    api_failed "could not create the tag $tag in $repo (it may have been created meanwhile: run again to check it)"
  say "minted the tag $tag at $commit"
fi

# d. publish -----------------------------------------------------------

jq -n --arg commit "$commit" '{draft: false, target_commitish: $commit}' >"$work/publish.json"
published="$(api -X PATCH "repos/$repo/releases/$draft_id" --input "$work/publish.json")" ||
  api_failed "could not publish the draft release $draft_id of $tag"
if ! bad="$(verify_assets "$published")"; then
  fail "the release $tag was published, but does not carry what its tag lists:$bad"
fi
say "published $line $version as $(jq -r '.html_url // .id' <<<"$published")"
