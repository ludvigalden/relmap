#!/usr/bin/env bash
# The release-plan action: asks `relmap decide` what the pushed branch
# releases and says which of those releases this run may publish.
#
# A release is built from its own commit (`build_commit`), which can be
# older than the commit this run gates: the release record may have
# landed before a merge of later work. This run vouches only for its
# own commit (INPUT_SHA, else GITHUB_SHA), so a release of an older one
# is publishable only when this run's commit builds what that commit
# does (decide's `head_equivalent`: the build commit is an ancestor and
# no path that differs reaches the release's line), or that commit has
# a green run of the gating workflow (INPUT_GATE_WORKFLOW, else this
# run's own); otherwise nothing has gated the tree that would be built,
# and the release waits. A release workflow that a gate's completion
# starts names the gate and the commit it passed.
#
# A run started by hand may name the commit it vouches for (the
# workflow's `sha` input, passed with INPUT_VERIFY_SHA=true): the person
# starting it vouches that its checks passed. It must be a full commit
# id on the first-parent history of the checked-out branch head, so a
# merged branch's own commits and unmerged commits are refused.
#
# decide lists the releases of one line and channel in ascending
# version order, and they must reach their targets in that order: the
# first release of a (line, channel) that waits holds back every later
# one of the same pair.
#
# decide's `published` decisions, each channel's current release with
# its tag in place, are passed on as they are: they need no gate.
#
# Inputs come from INPUT_* variables the action sets; results are step
# outputs.
set -euo pipefail

fail() {
  echo "::error title=release-plan::$*" >&2
  exit 1
}

out() {
  echo "$1=$2" >>"$GITHUB_OUTPUT"
}

# The one place this script calls GitHub.
api() {
  gh api "$@"
}

branch="${INPUT_BRANCH:-${GITHUB_REF_NAME:-}}"
[ -n "$branch" ] || fail "no branch to decide for: give the branch input"
sha="${INPUT_SHA:-${GITHUB_SHA:-}}"
[ -n "$sha" ] || fail "no commit this run vouches for: GITHUB_SHA is not set"
[ -n "${GITHUB_REPOSITORY:-}" ] || fail "GITHUB_REPOSITORY is not set"

cd "${INPUT_WORKING_DIRECTORY:-.}"

if [ "${INPUT_VERIFY_SHA:-}" = true ]; then
  case "$sha" in
    *[!0-9a-f]* | "") fail "the commit to vouch for, $sha, is not a full 40-character lowercase hex commit id" ;;
  esac
  [ "${#sha}" = 40 ] || fail "the commit to vouch for, $sha, is not a full 40-character lowercase hex commit id"
  git cat-file -e "$sha^{commit}" 2>/dev/null ||
    fail "the commit to vouch for, $sha, is not in this checkout's history"
  first_parent="$(mktemp)"
  git rev-list --first-parent HEAD >"$first_parent"
  if ! grep -qx "$sha" "$first_parent"; then
    rm -f "$first_parent"
    fail "the commit to vouch for, $sha, is not on the first-parent history of $branch's head ($(git rev-parse HEAD)): name a commit that landed on $branch itself, not one of a merged branch's own commits"
  fi
  rm -f "$first_parent"
fi

# decide compares the releases with the remote's tags, and a checkout
# holds none of them unless it asked.
git fetch --quiet --tags origin

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

set +e
relmap decide --branch "$branch" --json >"$work/decide.json" 2>"$work/decide.err"
status=$?
set -e

show_stderr() {
  if [ -s "$work/decide.err" ]; then
    echo "relmap decide said:" >&2
    cat "$work/decide.err" >&2
  fi
}

case "$status" in
  0) ;;
  1)
    show_stderr
    # The decisions that are errors, one annotation each, when decide
    # still wrote its document.
    jq -r '.decisions[]? | select(.decision == "error")
      | "::error title=release-plan::\(.line) \(.version // "")"
        + " on \(.channel // "every channel"): \(.error)"
        + (if .reason then ": \(.reason)" else "" end)' \
      "$work/decide.json" >&2 2>/dev/null || true
    fail "relmap decide found an error in what $branch releases (exit 1)"
    ;;
  3)
    show_stderr
    fail "relmap decide could not decide what $branch releases (exit 3)"
    ;;
  *)
    show_stderr
    fail "relmap decide exited $status"
    ;;
esac

jq -e . "$work/decide.json" >/dev/null 2>&1 ||
  fail "relmap decide wrote no JSON document"
schema="$(jq -r '.schema // "none"' "$work/decide.json")"
if [ "$schema" != 3 ]; then
  fail "relmap decide wrote a document of schema $schema; this action reads schema 3. Use a release-plan of the same revision as the relmap that decides."
fi

head="$(jq -r '.head // ""' "$work/decide.json")"
if [ -n "$head" ] && [ "$head" != "$sha" ]; then
  echo "::warning title=release-plan::relmap decided at $head, not at this run's commit $sha" >&2
fi

# The workflow file whose green runs gate a commit: the one given, else
# the one this run belongs to (GITHUB_WORKFLOW_REF is
# OWNER/REPO/.github/workflows/FILE@REF).
workflow_file="${INPUT_GATE_WORKFLOW:-}"
if [ -z "$workflow_file" ]; then
  workflow_path="${GITHUB_WORKFLOW_REF%@*}"
  workflow_file="${workflow_path##*/}"
fi

# Whether a commit has a green run of this workflow; asked once per
# commit, as several releases can share one.
gated_yes=" "
gated_no=" "
gated() {
  local sha="$1" count
  case "$gated_yes" in *" $sha "*) return 0 ;; esac
  case "$gated_no" in *" $sha "*) return 1 ;; esac
  [ -n "$workflow_file" ] || fail "GITHUB_WORKFLOW_REF names no workflow file"
  count="$(api -X GET "repos/$GITHUB_REPOSITORY/actions/workflows/$workflow_file/runs" \
    -f head_sha="$sha" -f status=success -F per_page=1 --jq '.total_count')" ||
    fail "could not ask GitHub for the green runs of $workflow_file at $sha"
  if [ "${count:-0}" -gt 0 ]; then
    gated_yes="$gated_yes$sha "
    return 0
  fi
  gated_no="$gated_no$sha "
  return 1
}

jq -c '.decisions[] | select(.decision == "release")' "$work/decide.json" >"$work/releases.ndjson"
# The channels' current releases, tagged already: nothing to gate, only
# to verify (release-verify) and to finish where a publish broke off.
published="$(jq -c '[.decisions[] | select(.decision == "published")]' "$work/decide.json")"

: >"$work/publish.ndjson"
: >"$work/waiting.ndjson"
# Why each waiting release waits, one line each, and the (line, channel)
# pairs a waiting release holds back, one per line with the release
# that holds the pair.
: >"$work/reasons"
: >"$work/held"
while IFS= read -r release; do
  pair="$(jq -r '"\(.line) \(.channel)"' <<<"$release")"
  what="$(jq -r '"\(.line) \(.version) (\(.tag)) on \(.channel)"' <<<"$release")"
  commit="$(jq -r '.build_commit // ""' <<<"$release")"
  [ -n "$commit" ] || fail "decide gives $what no build_commit"
  holder="$(awk -F '\t' -v pair="$pair" '$1 == pair { print $2; exit }' "$work/held")"
  if [ -n "$holder" ]; then
    echo "$what waits behind an earlier release of $pair" >&2
    echo "$release" >>"$work/waiting.ndjson"
    printf '%s\twaits behind %s, the earlier release of %s: releases of one line and channel reach their targets in version order\tcome after it: publish %s first\n' \
      "$what" "$holder" "$pair" "$holder" >>"$work/reasons"
    continue
  fi
  # decide judged the equivalence at its own head, so it vouches only
  # when that is the commit this run gates.
  if [ "$head" = "$sha" ] && [ "$(jq -r '.head_equivalent // false' <<<"$release")" = true ]; then
    echo "$what is built from $commit: nothing between it and this run's commit $sha reaches its line, so this run's gate vouches for it: publishing" >&2
    echo "$release" >>"$work/publish.ndjson"
    continue
  fi
  if [ "$commit" = "$sha" ] || gated "$commit"; then
    echo "$what is built from $commit: publishing" >&2
    echo "$release" >>"$work/publish.ndjson"
    continue
  fi
  echo "::warning title=release-plan::$what is built from $commit, which has no green run of $workflow_file, and decide does not find this run's commit equivalent to it: start a new run of $workflow_file on $commit, not a re-run (a re-run keeps the workflow ref it first used), or, where CI runs no checks and its checks passed in the session, vouch for it by hand: gh workflow run relmap --ref $branch -f release=true -f sha=$commit" >&2
  echo "$release" >>"$work/waiting.ndjson"
  printf '%s\t%s\n' "$pair" "$what" >>"$work/held"
  printf '%s\tis built from %s, %s has no green run of %s to gate the tree that would be built, and decide does not find this run'"'"'s commit equivalent to it\tstart a new run of %s on %s, not a re-run (a re-run keeps the workflow ref it first used, so it fails again when a broken relmap was why it failed), then run this plan again; or, where CI runs no checks and the checks passed in the session, vouch for the commit by hand: gh workflow run relmap --ref %s -f release=true -f sha=%s\n' \
    "$what" "$commit" "$commit" "$workflow_file" "$workflow_file" "$commit" "$branch" "$commit" >>"$work/reasons"
done <"$work/releases.ndjson"

releases="$(jq -cs . "$work/publish.ndjson")"
waiting="$(jq -cs . "$work/waiting.ndjson")"
count="$(jq length <<<"$releases")"
out releases "$releases"
out count "$count"
out waiting "$waiting"
out published "$published"
out published-count "$(jq length <<<"$published")"
# Each waiting release named with why and the way out, in the log and,
# where GitHub gives one, the job summary.
if [ -s "$work/reasons" ]; then
  {
    echo "Waiting releases:"
    while IFS="$(printf '\t')" read -r what why way; do
      echo "- $what $why. Way out: $way."
    done <"$work/reasons"
  } >"$work/waiting.txt"
  cat "$work/waiting.txt" >&2
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    { echo "### Releases waiting"; echo; tail -n +2 "$work/waiting.txt"; } >>"$GITHUB_STEP_SUMMARY"
  fi
fi
echo "release-plan: $count release(s) to publish, $(jq length <<<"$waiting") waiting, $(jq length <<<"$published") published" >&2
