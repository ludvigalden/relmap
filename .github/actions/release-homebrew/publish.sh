#!/usr/bin/env bash
# The release-homebrew action: writes the formula of each homebrew-tap
# target of one release decision into its tap repository, last of a
# release's targets: the formula downloads the release's GitHub assets,
# so the GitHub release must be published first.
#
# The formula is the caller's template with the version and each
# platform's asset url and sha256 filled in; the digests are the ones
# the release's tag lists. The tap is the record of its own
# completeness: a formula identical to the rendered one is left alone,
# a formula of a higher version too (with a warning, so a patch of an
# older line does not take the tap back), and anything else is
# replaced by one commit through the contents API.
#
# Inputs come from INPUT_* variables the action sets.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-homebrew
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
# shellcheck source=../release-lib/brew.sh
. "$lib/brew.sh"
release_init

decision_load "${INPUT_RELEASE:?the release input is empty}"
template="${INPUT_TEMPLATE:?the template input is empty}"
TAP_TOKEN="${INPUT_TAP_TOKEN:-}"
[ -n "$TAP_TOKEN" ] ||
  fail "the tap-token input is empty: the workflow's own token cannot write another repository (use a GitHub App installation token)"
repo="${INPUT_REPOSITORY:-${GITHUB_REPOSITORY:-}}"
[ -n "$repo" ] || fail "no repository holding the tag $tag: give the repository input"
branch="${INPUT_BRANCH:-}"
[ -f "$template" ] || fail "the formula template $template does not exist"
grep -q '{{version}}' "$template" ||
  fail "the formula template $template has no {{version}}: a formula must change with the version"
report_unknown_kinds

targets="$(targets_of homebrew-tap "${INPUT_TARGET:-}")"
if [ "$(jq length <<<"$targets")" = 0 ]; then
  say "no artifact of $what goes to a homebrew-tap target${INPUT_TARGET:+ named $INPUT_TARGET}: nothing to do"
  exit 0
fi

tag_require "$repo" "" ""

# Renders the template for the tap target $1 into $2.
render() {
  local target="$1" rendered="$2" values asset digest name
  brew_release_base "$target"
  # The values: version, tag, and per platform the asset's url and the
  # sha256 the tag lists; a lone file is also {{url}} and {{sha256}}.
  values="$(jq -c --arg t "$target" --arg base "$release_base" --rawfile sums "$work/tag.sums" '
    ($sums | split("\n") | map(select(length > 0) | capture("^(?<sha>[0-9a-f]+)  (?<name>.*)$"))
      | map({(.name): .sha}) | add // {}) as $sha
    | [.components[].publish[] | select(any(.targets[]; .name == $t)) | .files[]] as $files
    | ([$files[] | select(.platform != null)
        | {("url:" + .platform): "\($base)/\(.name)", ("sha256:" + .platform): $sha[.name]}]
       + (if ($files | length) == 1
          then [{url: "\($base)/\($files[0].name)", sha256: $sha[$files[0].name]}] else [] end)
       + [{version: .version, tag: .tag, line: .line}])
    | add' <<<"$decision")"
  jq -e 'to_entries | all(.value != null)' >/dev/null <<<"$values" ||
    fail "the tag $tag lists no digest for a file the tap $target downloads"
  if [ "$(jq -r --arg t "$target" '[.components[].publish[] | select(any(.targets[]; .name == $t))
    | .files[].platform // "" ] | (length != (unique | length))' <<<"$decision")" = true ]; then
    fail "two files that go to the tap $target are of the same platform: the template cannot tell them apart"
  fi
  jq -Rrsj --argjson v "$values" \
    'reduce ($v | to_entries[]) as $e (.; split("{{" + $e.key + "}}") | join($e.value))' \
    "$template" >"$rendered"
  if grep -q '{{[^}]*}}' "$rendered"; then
    fail "the template $template has placeholders the tap $target has no value for: $(grep -o '{{[^}]*}}' "$rendered" | LC_ALL=C sort -u | tr '\n' ' ')(it has $(jq -r 'keys | map("{{\(.)}}") | join(" ")' <<<"$values"))"
  fi
  [ "$(brew_version "$rendered")" = "$version" ] ||
    fail "the formula rendered from $template declares no version \"$version\" stanza: write version \"{{version}}\" in it, so a later run can tell which version the tap holds"
  # The formula downloads the GitHub release's assets: they must be
  # published, with the digests the tag lists.
  releases_of_tag "$release_repo"
  published="$(jq -c '[.[] | select(.draft | not)] | first // empty' "$work/ours.json")"
  [ -n "$published" ] ||
    fail "the GitHub release $tag of $release_repo is not published: publish it (release-github, step publish) before the tap"
  for name in $(jq -r --arg t "$target" '[.components[].publish[] | select(any(.targets[]; .name == $t))
    | .files[].name] | unique | .[]' <<<"$decision"); do
    asset="$(jq -c --arg n "$name" '.assets[] | select(.name == $n)' <<<"$published")"
    [ -n "$asset" ] || fail "the GitHub release $tag of $release_repo has no asset $name for the tap"
    digest="$(asset_digest "$asset" "$release_repo")"
    [ "$digest" = "$(sum_of "$name" "$work/tag.sums")" ] ||
      fail "the asset $name of the GitHub release $tag has sha256 $digest, not the one its tag lists"
  done
}

for target in $(jq -r '.[].name' <<<"$targets"); do
  current=""
  brew_locate "$(jq -c --arg t "$target" '.[] | select(.name == $t)' <<<"$targets")" "${INPUT_PATH:-}"
  render "$target" "$work/formula.rb"
  brew_read "$branch"
  if [ "$brew_state" = present ]; then
    if cmp -s "$work/formula.current" "$work/formula.rb"; then
      say "$formula_path of $tap_repo is the formula of $version already"
      continue
    fi
    current="$(brew_version "$work/formula.current")"
    if [ -n "$current" ] && [ "$(semver_cmp "$current" "$version")" = 1 ]; then
      warn "$formula_path of $tap_repo is the formula of $current, higher than $version: left there"
      continue
    fi
  fi
  jq -n --arg message "$formula ${version}" --rawfile content "$work/formula.rb" \
    --arg sha "$brew_sha" --arg branch "$branch" '
    {message: $message, content: ($content | @base64)}
    + (if $sha == "" then {} else {sha: $sha} end)
    + (if $branch == "" then {} else {branch: $branch} end)' >"$work/put.json"
  # The blob sha makes the update conditional: a formula changed since
  # it was read is not overwritten (HTTP 409), and this run stops.
  tap_api -X PUT "repos/$tap_repo/contents/$formula_path" --input "$work/put.json" >/dev/null ||
    api_failed "could not write $formula_path of $tap_repo (when it changed meanwhile, run again)"
  say "wrote $formula_path of $tap_repo for $version${current:+ (it was $current)}"
done
say "$what is in every homebrew-tap target it goes to"
