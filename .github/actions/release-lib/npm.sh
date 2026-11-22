# shellcheck shell=bash disable=SC2034,SC2154
# The npm registry as release-npm and release-verify read it, through
# the caller's npm and its .npmrc (registry and token). Sourced after
# release.sh.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

NPM_NOT_FOUND=404

# npm_view SPEC FIELD prints the field's JSON, or returns 3 when the
# registry has no such package or version (npm's error code for an HTTP
# 404; older npm prints nothing for a version that does not exist).
npm_view() {
  local status=0
  npm view "$1" "$2" --json >"$work/npm.out" 2>"$work/npm.err" </dev/null || status=$?
  if [ "$status" = 0 ]; then
    [ -s "$work/npm.out" ] || return 3
    cat "$work/npm.out"
    return 0
  fi
  # npm's code is E and the HTTP status.
  if jq -e --arg code "E$NPM_NOT_FOUND" '.error.code == $code' "$work/npm.out" >/dev/null 2>&1 ||
    grep -q "code E$NPM_NOT_FOUND" "$work/npm.err"; then
    return 3
  fi
  cat "$work/npm.err" >&2
  return 1
}

# The registry's integrity of PACKAGE@VERSION, or "absent".
npm_integrity() {
  local value status=0
  value="$(npm_view "$1@$2" dist.integrity)" || status=$?
  case "$status" in
    0) jq -r . <<<"$value" ;;
    3) echo absent ;;
    *) fail "could not ask the npm registry for $1@$2" ;;
  esac
}

# The dist-tags of PACKAGE as a JSON object; {} for a package the
# registry does not have yet.
npm_dist_tags() {
  local value status=0
  value="$(npm_view "$1" dist-tags)" || status=$?
  case "$status" in
    0) jq -c 'if type == "object" then . else {} end' <<<"$value" ;;
    3) echo '{}' ;;
    *) fail "could not ask the npm registry for the dist-tags of $1" ;;
  esac
}

# Whether the dist-tag $1 in the tags object $2 may point at $3: it
# points nowhere yet or at a version no higher. Prints the version it
# points at.
npm_tag_movable() {
  local current
  current="$(jq -r --arg t "$1" '.[$t] // ""' <<<"$2")"
  echo "$current"
  [ -z "$current" ] && return 0
  [ "$(semver_cmp "$current" "$3")" != 1 ]
}
