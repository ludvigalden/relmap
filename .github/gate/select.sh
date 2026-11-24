#!/usr/bin/env bash
# What the gate runs beyond `build` and `check`, written as step
# outputs (GITHUB_OUTPUT):
#
#   fixtures  true when the fixture shards run
#   actions   true when the action tests run
#   record    true when a pass of this run proves its tree: the gate then
#             uploads the artifact gated-tree-<tree>, which later runs
#             read
#
# A tree is gated when a run of the whole gate passed on it, or a run
# passed that skipped only what the change since a gated tree does not
# reach. So:
#
# - A push whose tree is gated (a branch merged onto the main it was
#   gated on) runs neither.
# - A push whose previous head (BEFORE) is gated runs the fixture suite
#   when relmap selects any of its cases for the changed paths, and the
#   action tests when .github/ changed.
# - Any other push runs both.
# - A run started by hand (workflow_dispatch) on a branch selects in
#   the same way against the branch's merge base with origin/main
#   (BASE, else computed), and records its tree only when that base is
#   gated. Started by hand on main itself, it runs everything.
#
# Inputs (environment): EVENT (github.event_name), BEFORE (the push's
# previous head), BASE (optional: the merge base a run by hand selects
# against), GITHUB_REPOSITORY, GH_TOKEN, GITHUB_OUTPUT. relmap, gh and
# git on PATH; HEAD the commit under test with its history, and
# origin/main fetched.
set -euo pipefail

out() { echo "$1=$2" | tee -a "$GITHUB_OUTPUT"; }

# Whether a run recorded the tree of commit $1 as gated.
gated() {
  local tree count
  tree="$(git rev-parse -q --verify "$1^{tree}" 2>/dev/null)" || return 1
  count="$(gh api -X GET "repos/$GITHUB_REPOSITORY/actions/artifacts" \
    -f name="gated-tree-$tree" -F per_page=5 \
    --jq '[.artifacts[] | select(.expired | not)] | length' 2>/dev/null)" || return 1
  [ "${count:-0}" -gt 0 ]
}

# fixtures and actions from what changed since $1.
select_since() {
  local base="$1" plan selected
  if plan="$(relmap plan test --only relmap.fixtures --changed --base "$base" 2>&1)"; then
    selected="$(sed -n 's/^suite relmap\.fixtures .* selected \([0-9]*\) .*/\1/p' <<<"$plan")"
    echo "fixture cases the change since $base reaches: ${selected:-unknown}"
    if [ "${selected:-1}" = 0 ]; then out fixtures false; else out fixtures true; fi
  else
    echo "$plan"
    echo "::warning::relmap plan test failed: running the whole suite"
    out fixtures true
  fi
  if git diff --quiet "$base" HEAD -- .github; then out actions false; else out actions true; fi
}

case "${EVENT:?}" in
  workflow_dispatch)
    base="${BASE:-$(git merge-base HEAD origin/main 2>/dev/null || true)}"
    if [ -z "$base" ] || [ "$base" = "$(git rev-parse HEAD)" ]; then
      echo "a run by hand with no branch point before it: running everything"
      out fixtures true
      out actions true
      out record true
    else
      echo "a run by hand: selecting against the merge base $base"
      select_since "$base"
      if gated "$base"; then out record true; else
        echo "the merge base $base has no gated tree: this run records none"
        out record false
      fi
    fi
    ;;
  *)
    if gated HEAD; then
      echo "the tree of $(git rev-parse HEAD) is gated already"
      out fixtures false
      out actions false
    elif [ -n "${BEFORE:-}" ] && [ "${BEFORE//0/}" != "" ] && gated "$BEFORE"; then
      select_since "$BEFORE"
    else
      echo "no gated tree to start from: running everything"
      out fixtures true
      out actions true
    fi
    out record true
    ;;
esac
