# shellcheck shell=bash disable=SC2034,SC2154
# Homebrew taps as release-homebrew and release-verify read them: a
# formula file in the tap repository, through GitHub's contents API
# with the tap's own token (TAP_TOKEN). Sourced after github.sh.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

tap_api() {
  GH_TOKEN="$TAP_TOKEN" api "$@"
}

# Locates the formula of the homebrew-tap target $1 (JSON): sets
# tap_repo, formula and formula_path ($2, by default
# Formula/<formula>.rb).
brew_locate() {
  tap_repo="$(jq -r '.repo // ""' <<<"$1")"
  formula="$(jq -r '.formula // ""' <<<"$1")"
  [ -n "$tap_repo" ] || fail "the homebrew-tap target $(jq -r .name <<<"$1") names no repository"
  [ -n "$formula" ] || fail "the homebrew-tap target $(jq -r .name <<<"$1") names no formula"
  formula_path="${2:-Formula/$formula.rb}"
}

# Reads the formula from the tap (on the branch $1, or its default):
# sets brew_state to absent or present, and for a present one brew_sha
# (the blob the contents API updates from) and $work/formula.current.
brew_read() {
  local response query=""
  [ -n "${1:-}" ] && query="?ref=$1"
  brew_state=absent
  brew_sha=""
  if ! response="$(tap_api "repos/$tap_repo/contents/$formula_path$query")"; then
    not_found && return 0
    api_failed "could not read $formula_path of $tap_repo"
  fi
  brew_state=present
  brew_sha="$(jq -r .sha <<<"$response")"
  jq -j '.content | gsub("\\s"; "") | @base64d' <<<"$response" >"$work/formula.current"
}

# The version a formula declares in its `version "..."` stanza, or
# nothing.
brew_version() {
  sed -n 's/^[[:space:]]*version[[:space:]]*"\([^"]*\)".*/\1/p' "$1" | head -n 1
}

# The GitHub release that holds the files of the artifacts going to the
# tap target $1, the one github-release target those artifacts also go
# to: sets release_repo and release_base, its download url base.
brew_release_base() {
  local repos
  repos="$(jq -r --arg t "$1" '[.components[].publish[] | select(any(.targets[]; .name == $t))
    | .targets[] | select(.kind == "github-release") | .repo] | unique | .[]' <<<"$decision")"
  case "$(printf '%s' "$repos" | grep -c .)" in
    1) ;;
    0) fail "the artifacts of $what that go to the tap $1 go to no github-release target, whose assets a formula downloads" ;;
    *) fail "the artifacts of $what that go to the tap $1 go to several GitHub releases ($(echo "$repos" | tr '\n' ' '))" ;;
  esac
  release_repo="$repos"
  release_base="${GITHUB_SERVER_URL:-https://github.com}/$repos/releases/download/$tag"
}
