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
# two jobs. Where that says too little or too much (started again,
# cancelled while it waited) its jobs are asked. minutes.sh sums exactly.
#
# Inputs (environment): INPUT_MINUTES (empty for no limit, in a public
# repository alone), INPUT_VISIBILITY, GITHUB_REPOSITORY, GITHUB_RUN_ID,
# GITHUB_EVENT_NAME, GITHUB_RUN_ATTEMPT and GH_TOKEN, which may read
# actions. Writes skip=true or skip=false to GITHUB_OUTPUT.
set -euo pipefail

answer() {
  echo "skip=$1" >>"${GITHUB_OUTPUT:?}"
  exit 0
}
fail() {
  echo "::error title=main-build::$1" >&2
  exit 1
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
workflow="$(gh api "$api/runs/${GITHUB_RUN_ID:?}" --jq .workflow_id)" || fail "the runs so far could not be read"
since="$(date -u -d '30 days ago' +%Y-%m-%dT%H:%M:%SZ)"
used=0 page=1
while :; do
  runs="$(gh api "$api/workflows/$workflow/runs?created=%3E%3D$since&per_page=100&page=$page" --jq '.workflow_runs[]
    | select(.status == "completed")
    | if .run_attempt > 1 or .conclusion == "cancelled" then "ask \(.id)"
      else "took \(((.updated_at | fromdate) - (.run_started_at | fromdate)) / 60 + 0.5 | ceil)" end')" ||
    fail "the runs so far could not be read"
  [ -n "$runs" ] || break
  while read -r what value; do
    if [ "$what" = ask ]; then
      value="$(gh api "$api/runs/$value/jobs?filter=all&per_page=100" --jq '[.jobs[]
        | select((.runner_name // "") != "" and .started_at and .completed_at)
        | ((.completed_at | fromdate) - (.started_at | fromdate)) / 60 | ceil] | add // 0')" ||
        fail "the jobs of an earlier run could not be read"
    fi
    used=$((used + value))
  done <<<"$runs"
  page=$((page + 1))
done
echo "about $used of $limit minutes used in the last 30 days"
[ "$used" -ge "$limit" ] || answer false
echo "::warning title=main-build::about $used minutes used in the last 30 days, and $limit are allowed (minutes-a-month): this commit is not built" >&2
answer true
