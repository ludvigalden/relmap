#!/usr/bin/env bash
# Whether the build job of the main-build workflow may go on: not once
# its runs of the last 30 days have used up the minutes the caller gives
# it. That holds whatever made them dear (no cache, builds that hang or
# fail, publishing that fails), since GitHub counted them, not this
# workflow. A merge that is passed over is built with the next one after
# the oldest runs have left the 30 days.
#
# A run's minutes are read from the list of runs, a hundred at a time:
# from its start to its end, and half a minute for the rounding of its
# two jobs. Where that can say too little or too much (started again,
# cancelled, or so long that it may have waited for a runner) its jobs
# are asked. minutes.sh asks the jobs of every run.
#
# Inputs (environment): INPUT_MINUTES (empty for no limit, in a public
# repository alone), INPUT_VISIBILITY, GITHUB_REPOSITORY, GITHUB_RUN_ID,
# GITHUB_EVENT_NAME, GITHUB_RUN_ATTEMPT and GH_TOKEN, which may read
# actions and the prerelease. Writes skip=true or skip=false to
# GITHUB_OUTPUT, and with the first tell=true where the prerelease does
# not say yet that the minutes are used up: the publish job then does.
set -euo pipefail

answer() {
  echo "skip=$1" >>"${GITHUB_OUTPUT:?}"
  exit 0
}
# told: whether main-failed.json gives the limit as its step already.
# What cannot be read is told again.
told() {
  local asset
  asset="$(gh api "repos/$GITHUB_REPOSITORY/releases/tags/main-build" \
    --jq '[.assets[] | select(.name == "main-failed.json") | .id][0] // empty' 2>/dev/null)" || return 1
  [ -n "$asset" ] || return 1
  [ "$(gh api -H "Accept: application/octet-stream" "repos/$GITHUB_REPOSITORY/releases/assets/$asset" 2>/dev/null |
    jq -r .step 2>/dev/null)" = limit ]
}
pass_over() {
  echo "::warning title=main-build::$1" >&2
  told || echo tell=true >>"${GITHUB_OUTPUT:?}"
  answer true
}
fail() {
  echo "::error title=main-build::$1" >&2
  exit 1
}

# get PATH JQ: one read of GitHub, tried three times.
get() {
  local try
  for try in 1 2 3; do
    if gh api "$1" --jq "$2"; then return 0; fi
    [ "$try" = 3 ] || sleep "${RETRY_WAIT:-$((try * 5))}"
  done
  return 1
}

limit="${INPUT_MINUTES:-}"
if [ -z "$limit" ]; then
  [ "${INPUT_VISIBILITY:-}" = public ] || fail "minutes-a-month is missing: a repository that is not public pays for its minutes"
  answer false
fi
[[ "$limit" =~ ^[0-9]+$ ]] || fail "minutes-a-month is a whole number, not '$limit'"
# A person decided on a run by hand and on a second attempt.
if [ "${GITHUB_EVENT_NAME:?}" != push ] || [ "${GITHUB_RUN_ATTEMPT:?}" != 1 ]; then answer false; fi

api="repos/${GITHUB_REPOSITORY:?}/actions"
workflow="$(get "$api/runs/${GITHUB_RUN_ID:?}" .workflow_id)" || fail "the runs so far could not be read"
since="$(date -u -d '30 days ago' +%Y-%m-%dT%H:%M:%SZ)"
list="$api/workflows/$workflow/runs?created=%3E%3D$since&per_page=100"
# GitHub lists the first thousand and says nothing of the rest.
total="$(get "$list&page=1" .total_count)" || fail "the runs so far could not be read"
if [ "$total" -gt 1000 ]; then
  pass_over "$total runs in the last 30 days are more than can be counted: this commit is not built"
fi
used=0 page=1
while :; do
  # shellcheck disable=SC2016 # $took is jq's
  runs="$(get "$list&page=$page" '.workflow_runs[]
    | select(.status == "completed")
    | (((.updated_at | fromdate) - (.run_started_at | fromdate)) / 60) as $took
    | if .run_attempt > 1 or .conclusion == "cancelled" or $took > 8 then "ask \(.id)"
      else "took \($took + 0.5 | ceil)" end')" ||
    fail "the runs so far could not be read"
  [ -n "$runs" ] || break
  while read -r what value; do
    if [ "$what" = ask ]; then
      # A second attempt lists the jobs it kept from the first again.
      value="$(get "$api/runs/$value/jobs?filter=all&per_page=100" '[.jobs[]
        | select((.runner_name // "") != "" and .started_at and .completed_at)]
        | unique_by([.name, .runner_name, .started_at]) | [.[]
        | ((.completed_at | fromdate) - (.started_at | fromdate)) / 60 | ceil] | add // 0')" ||
        fail "the jobs of an earlier run could not be read"
    fi
    used=$((used + value))
  done <<<"$runs"
  page=$((page + 1))
done
echo "about $used of $limit minutes used in the last 30 days"
[ "$used" -ge "$limit" ] || answer false
pass_over "about $used minutes used in the last 30 days, and $limit are allowed (minutes-a-month): this commit is not built"
