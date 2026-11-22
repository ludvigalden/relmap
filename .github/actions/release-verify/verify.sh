#!/usr/bin/env bash
# The release-verify action: probes every target of one or more
# release decisions, read-only, and says which are complete.
#
# Each target is the record of its own completeness, held to the
# release's annotated tag: a GitHub release must be published with the
# assets the tag lists; an object must carry the tag's sha256; an npm
# version's tarball must be the tag's file; a formula must be the
# release's version (or a higher one) with the tag's digests; an OCI
# image's version tag must be the manifest digest the tag lists; and a
# channel tag (npm dist-tag, OCI tag) must point at the version or a
# higher one. A target that lacks something is `missing`: publishing
# again completes it. A target holding something else is a conflict:
# publishing again would refuse it, so the step fails.
#
# Inputs come from INPUT_* variables the action sets; results are step
# outputs.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=release-verify
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
# shellcheck source=../release-lib/npm.sh
. "$lib/npm.sh"
# shellcheck source=../release-lib/oci.sh
. "$lib/oci.sh"
# shellcheck source=../release-lib/store.sh
. "$lib/store.sh"
# shellcheck source=../release-lib/brew.sh
. "$lib/brew.sh"
release_init
# A release of no files is complete once its tag is minted.
RELEASE_FILES_OPTIONAL=1

repo="${INPUT_REPOSITORY:-${GITHUB_REPOSITORY:-}}"
[ -n "$repo" ] || fail "no repository holding the tags: give the repository input"
TAP_TOKEN="${INPUT_TAP_TOKEN:-${GH_TOKEN:-}}"
input="${INPUT_RELEASES:?the releases input is empty}"
jq -c 'if type == "array" then .[] else . end' <<<"$input" >"$work/decisions" 2>/dev/null ||
  fail "the releases input is not JSON"

# Each probe sets result (ok, missing or conflict) and reason.
missing() {
  result=missing
  reason="$*"
}
conflict() {
  result=conflict
  reason="$*"
}

probe_github() {
  local target_repo rel bad
  target_repo="$(jq -r '.repo // ""' <<<"$1")"
  files_for_target "$(jq -r .name <<<"$1")" >"$work/expected"
  sums_for "$work/tag.sums" "$work/expected" >"$work/SHA256SUMS"
  releases_of_tag "$target_repo"
  rel="$(jq -c '[.[] | select(.draft | not)] | first // empty' "$work/ours.json")"
  if [ -z "$rel" ]; then
    if [ "$(jq length "$work/ours.json")" -gt 0 ]; then
      missing "the release of $tag in $target_repo is a draft"
    else
      missing "$target_repo has no release of $tag"
    fi
    return
  fi
  if ! bad="$(assets_verify "$rel" "$target_repo" "$work/expected" "$work/SHA256SUMS")"; then
    conflict "the published release $tag in $target_repo does not carry what its tag lists:$bad"
  fi
}

probe_brew() {
  local current name sha
  brew_locate "$1" "${INPUT_HOMEBREW_PATH:-}"
  brew_read "${INPUT_HOMEBREW_BRANCH:-}"
  if [ "$brew_state" = absent ]; then
    missing "$tap_repo has no $formula_path"
    return
  fi
  current="$(brew_version "$work/formula.current")"
  [ -n "$current" ] || {
    missing "$formula_path of $tap_repo declares no version"
    return
  }
  case "$(semver_cmp "$current" "$version")" in
    1) return ;;
    0) ;;
    *)
      missing "$formula_path of $tap_repo is the formula of $current"
      return
      ;;
  esac
  for name in $(files_for_target "$(jq -r .name <<<"$1")"); do
    sha="$(sum_of "$name" "$work/tag.sums")"
    grep -qF "$sha" "$work/formula.current" ||
      missing "$formula_path of $tap_repo is of $version but lacks the sha256 of $name"
  done
}

probe_npm() {
  local target="$1" item package name integrity tags channel_tag current packed
  while IFS= read -r item <&4; do
    package="$(jq -r .package <<<"$item")"
    name="$(jq -r '.files[0].name' <<<"$item")"
    integrity="$(npm_integrity "$package" "$version")"
    if [ "$integrity" = absent ]; then
      missing "the npm registry has no $package@$version"
      return
    fi
    rm -rf "$work/pack"
    mkdir -p "$work/pack"
    npm pack "$package@$version" --pack-destination "$work/pack" --json >"$work/pack.json" 2>"$work/npm.err" </dev/null || {
      cat "$work/npm.err" >&2
      fail "could not download $package@$version from the npm registry"
    }
    packed="$work/pack/$(jq -r '.[0].filename' "$work/pack.json")"
    [ "$(sha256_of "$packed")" = "$(sum_of "$name" "$work/tag.sums")" ] || {
      conflict "the npm registry's $package@$version is not the file $name the tag lists"
      return
    }
    tags="$(npm_dist_tags "$package")"
    while IFS= read -r channel_tag; do
      if current="$(npm_tag_movable "$channel_tag" "$tags" "$version")" && [ "$current" != "$version" ]; then
        missing "the dist-tag $channel_tag of $package points at ${current:-nothing}"
      fi
    done < <(jq -r '.target.channel_tags // [] | .[]' <<<"$item")
  done 4< <(jq -c --arg t "$target" '.components[].publish[] | select(.kind == "npm-tarball")
    | . as $a | .targets[] | select(.name == $t) | $a + {target: .}' <<<"$decision")
}

probe_oci() {
  local target="$1" item ref digest want state channel_tag
  while IFS= read -r item <&4; do
    ref="$(jq -r '"\(.target.registry)/\(.target.repository)"' <<<"$item")"
    digest="$(oci_digest "$ref:$version")"
    if [ "$digest" = absent ]; then
      missing "$ref has no tag $version"
      return
    fi
    # The tag's manifest digest of the layout archive; a tag minted
    # before release-mint listed them leaves presence as the check.
    want="$(tag_oci_of "$(jq -r '.files[0].name' <<<"$item")")"
    if [ -z "$want" ]; then
      say "$what: the tag $tag lists no manifest digest of $(jq -r '.files[0].name' <<<"$item"): $ref:$version is checked for presence only"
    elif [ "$digest" != "$want" ]; then
      conflict "$ref:$version is the manifest $digest; the tag $tag lists $want"
      return
    fi
    while IFS= read -r channel_tag; do
      state="$(oci_channel "$ref" "$channel_tag" "$version" "$digest")"
      case "$state" in
        ours | higher\ *) ;;
        *) missing "$ref:$channel_tag is $state, not $version" ;;
      esac
    done < <(jq -r '.target.channel_tags // [] | .[]' <<<"$item")
  done 4< <(jq -c --arg t "$target" '.components[].publish[] | select(.kind == "oci-image")
    | . as $a | .targets[] | select(.name == $t) | $a + {target: .}' <<<"$decision")
}

probe_store() {
  local object file sha remote
  while IFS= read -r object <&4; do
    file="$(jq -r .file <<<"$object")"
    sha="$(sum_of "$file" "$work/tag.sums")"
    store_locate "$(jq -r .url <<<"$1")" "$(jq -r .key <<<"$object")"
    remote="$(store_probe </dev/null)"
    case "$remote" in
      "$sha") ;;
      absent) missing "$store_where is not there" ;;
      *)
        conflict "$store_where has the sha256 '${remote}', not the $sha the tag lists for $file"
        return
        ;;
    esac
  done 4< <(jq -c '(.objects // [])[]' <<<"$1")
}

: >"$work/results"
: >"$work/unverified"
while IFS= read -r one <&3; do
  decision_load "$one"
  tag_read "$repo"
  while IFS= read -r target <&5; do
    name="$(jq -r .name <<<"$target")"
    kind="$(jq -r .kind <<<"$target")"
    result=ok
    reason=""
    if [ "$tag_state" != minted ]; then
      case " $KNOWN_KINDS " in *" $kind "*) missing "the tag $tag is not minted in $repo" ;; esac
    fi
    if [ "$tag_state" = minted ] && [ -z "$(files_for_target "$name")" ]; then
      : # a target that receives no files gets the tag alone
    elif [ "$tag_state" = minted ]; then
      case "$kind" in
        github-release) probe_github "$target" ;;
        homebrew-tap) probe_brew "$target" ;;
        npm-registry) probe_npm "$name" ;;
        oci-registry) probe_oci "$name" ;;
        object-store) probe_store "$target" ;;
      esac
    fi
    case " $KNOWN_KINDS " in
      *" $kind "*) ;;
      *)
        warn "$what goes to the target $name of kind $kind, which release-verify cannot probe: not verified"
        echo "$name" >>"$work/unverified"
        continue
        ;;
    esac
    case "$result" in
      ok) say "$what: $name ($kind) is complete" ;;
      missing) say "$what: $name ($kind) is incomplete: $reason" ;;
      conflict) echo "::error title=$RELEASE_ACTION::$what: $name ($kind) holds something else: $reason" >&2 ;;
    esac
    jq -nc --argjson d "$one" --arg target "$name" --arg result "$result" --arg reason "$reason" \
      '{decision: $d, target: $target, result: $result, reason: $reason}' >>"$work/results"
  done 5< <(targets_of "" | jq -c '.[]')
done 3<"$work/decisions"

missing_names="$(jq -sc '[.[] | select(.result == "missing") | .target] | unique' "$work/results")"
conflict_names="$(jq -sc '[.[] | select(.result == "conflict") | .target] | unique' "$work/results")"
incomplete="$(jq -sc 'group_by([.decision.line, .decision.channel, .decision.version])
  | map(select(any(.[]; .result != "ok"))
        | .[0].decision + {missing: [.[] | select(.result != "ok") | .target]})' "$work/results")"
unverified="$(jq -Rsc 'split("\n") | map(select(length > 0)) | unique' "$work/unverified")"
complete=true
[ "$missing_names" = "[]" ] && [ "$conflict_names" = "[]" ] || complete=false
out complete "$complete"
out missing "$missing_names"
out conflicts "$conflict_names"
out incomplete "$incomplete"
out unverified "$unverified"
say "complete: $complete; missing: $missing_names; conflicts: $conflict_names"
[ "$conflict_names" = "[]" ] ||
  fail "a target holds something other than its release ($conflict_names): publishing again would refuse it; a person must sort it out"
