#!/usr/bin/env bash
# The deploy-plan action: asks `relmap deploy plan` what the branch's
# releases mean for its deployment environments, and turns the plan
# into the step outputs a deploy workflow's matrices read.
#
# Two stages, two jobs of one run:
#
#   desired  `--no-probe`: which environments the branch deploys to,
#            for the probe matrix; nothing is judged yet.
#   decide   `--live DIR`: the plan judged by the probe jobs' documents,
#            which environments have something to apply, and what waits
#            or is blocked.
#
# At the decide stage with the environments input (the desired stage's
# environments output), an environment whose probe document is missing
# (its probe job failed) is left out, with every environment that
# follows it (its `after`, transitively), and the others are planned
# with --env: one failed probe never stops the rest. The step outputs
# them as unprobed-environments; the workflow fails the run on them.
#
# relmap exits 1 when an item is blocked or an error; the plan is still
# a plan, so the step writes its outputs and succeeds, and the workflow
# fails the run after what can deploy has deployed: a blocked
# production never holds staging back. Any other failure (no document,
# a refused --to, exit 2 or 3) fails the step.
#
# Inputs come from INPUT_* variables the action sets; results are step
# outputs.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=deploy-plan
lib="$(cd "$(dirname "$0")/../release-lib" && pwd)"
# shellcheck source=../release-lib/release.sh
. "$lib/release.sh"
# shellcheck source=../release-lib/github.sh
. "$lib/github.sh"
# shellcheck source=../release-lib/oci.sh
. "$lib/oci.sh"
# shellcheck source=../release-lib/store.sh
. "$lib/store.sh"
# shellcheck source=../release-lib/deploy.sh
. "$lib/deploy.sh"
release_init

stage="${INPUT_STAGE:-}"
branch="${INPUT_BRANCH:-${GITHUB_REF_NAME:-}}"
environment="${INPUT_ENVIRONMENT:-}"
to="${INPUT_TO:-}"
live="$(abs_path "${INPUT_LIVE:-}")"
expected="${INPUT_ENVIRONMENTS:-}"
remote="${INPUT_REMOTE:-origin}"
out="$(abs_path "${INPUT_OUT:-${RUNNER_TEMP:+$RUNNER_TEMP/relmap-deploy-plan}}")"

case "$stage" in
  desired | decide) ;;
  *) fail "the stage input is '$stage': give desired (the environments to probe) or decide (judge the probe jobs' documents)" ;;
esac
[ -n "$branch" ] || fail "no branch to plan for: give the branch input"
[ -n "$out" ] || fail "no directory for the plan: give the out input (RUNNER_TEMP is not set)"
if [ -n "$to" ]; then
  [ "$stage" = decide ] || fail "the to input rolls an environment to a version when the plan is decided: give it to the decide stage, not to $stage"
  [ -n "$environment" ] || fail "the to input names a version for one environment: give the environment input too"
fi
if [ -n "$expected" ]; then
  [ "$stage" = decide ] || fail "the environments input names the environments whose probe documents the decide stage expects: give it to the decide stage, not to $stage"
  jq -e 'type == "array" and all(.[]; type == "object" and (.name | type) == "string")' >/dev/null 2>&1 <<<"$expected" ||
    fail "the environments input is no JSON array of {name, ...}: give the desired stage's environments output"
fi
if [ "$stage" = decide ]; then
  [ -n "$live" ] || fail "the decide stage judges the probe jobs' documents: give the live input, the directory they were downloaded to"
  [ -d "$live" ] && [ -n "$(find "$live" -name 'live-*.json' -print 2>/dev/null | head -n 1)" ] ||
    fail "$live holds no live-*.json document of a probe job: download the probe jobs' artifacts there (actions/download-artifact with pattern deploy-live-*) before deciding"
fi

cd "${INPUT_WORKING_DIRECTORY:-.}"
deploy_fetch "$remote"

mkdir -p "$out"
plan="$out/plan.json"
args=(plan --branch "$branch" --remote "$remote")
if [ "$stage" = desired ]; then
  args+=(--no-probe)
else
  args+=(--live "$live")
fi
unprobed="[]"
if [ -n "$environment" ]; then
  args+=(--env "$environment")
elif [ -n "$expected" ]; then
  # The environments with a probe document, and those left out: without
  # their own document, or after one left out.
  probed="$(find "$live" -name 'live-*.json' -print | sed 's|.*/live-||; s|\.json$||' | jq -Rsc 'split("\n") | map(select(length > 0))')"
  unprobed="$(jq -c --argjson probed "$probed" '
    . as $all
    | def grow($left): ([$all[] | .name as $n
          | select(($probed | index($n)) == null or any((.after // [])[]; . as $a | $left | index($a) != null))
          | $n] | unique) as $next
        | if $next == $left then $left else grow($next) end;
      grow([])' <<<"$expected")"
  if [ "$unprobed" != "[]" ]; then
    planned="$(jq -c --argjson left "$unprobed" '[.[] | .name | select(. as $n | $left | index($n) == null)]' <<<"$expected")"
    [ "$planned" != "[]" ] || fail "no environment has a probe document under $live: every probe job failed, so nothing can be decided"
    jq -r '.[] | "::warning title=deploy-plan::\(.) has no probe document, or follows one that has none: it is not planned in this run"' <<<"$unprobed" >&2
    while IFS= read -r name; do
      args+=(--env "$name")
    done < <(jq -r '.[]' <<<"$planned")
  fi
fi
[ -z "$to" ] || args+=(--to "$to")
if [ "$stage" = decide ]; then
  while IFS= read -r follow_up; do
    [ -z "$follow_up" ] || args+=(--with "$follow_up")
  done <<<"${INPUT_WITH:-}"
fi
[ -z "${INPUT_NOW:-}" ] || args+=(--now "$INPUT_NOW")

relmap_deploy "$plan" "${args[@]}"
relmap_said plan
case "$relmap_status" in
  0 | 1) ;;
  2) fail "relmap deploy plan refused its arguments (exit 2): $(grep -m1 . "$work/relmap.err" || echo "no message")" ;;
  3) fail "relmap deploy plan could not decide what $branch deploys (exit 3): $(relmap_first_error)" ;;
  *) fail "relmap deploy plan exited $relmap_status" ;;
esac
if [ "$relmap_status" = 1 ] && [ ! -s "$plan" ]; then
  fail "relmap deploy plan refused the plan (exit 1): $(relmap_first_error)"
fi
doc_check "$plan" "$PLAN_SCHEMA"
stopped="$(jq '[.deployments[] | select(.state == "blocked" or .state == "error")] | length' "$plan")"
if [ "$relmap_status" = 1 ] && [ "$stopped" = 0 ]; then
  fail "relmap deploy plan exited 1 with no blocked or error item: $(relmap_first_error)"
fi

head="$(jq -r '.head // ""' "$plan")"
[ -n "$head" ] || fail "the plan names no head commit"
environments="$(plan_environments "$plan")"
apply_environments="$(jq -c 'map(select(.apply))' <<<"$environments")"
waiting="$(jq -c '[.deployments[] | select(.state == "waiting")
  | {id, reason} + (if .until then {until} else {} end)]' "$plan")"
blocked="$(jq -c '[.deployments[] | select(.state == "blocked" or .state == "error")
  | {id, state, reason, code}]' "$plan")"

jq -r '.deployments[] | select(.state == "blocked" or .state == "error")
  | "::warning title=deploy-plan::\(.id) is \(.state): \(.reason // "no reason given")"
    + (if .code then " (\(.code))" else "" end)' "$plan" >&2

out plan "$plan"
out head "$head"
out environments "$environments"
out count "$(jq length <<<"$environments")"
out apply-environments "$apply_environments"
out apply-count "$(jq length <<<"$apply_environments")"
out waiting "$waiting"
out blocked "$blocked"
out unprobed-environments "$unprobed"

{
  echo "### relmap deploy plan ($stage) of $branch at \`$head\`"
  echo
  if [ -n "$to" ]; then
    echo "Break-glass: $environment rolls to $to for this run only. Nothing durable is written: the next push or scheduled run plans the newest published release again. To keep $environment off a release, yank it in its release record."
    echo
  fi
  echo "| Deployment | State | Version | Live | Why |"
  echo "| --- | --- | --- | --- | --- |"
  jq -r '.deployments[] | "| `\(.id)` | \(.state)\(if .direction then " (\(.direction))" else "" end)"
    + " | \(.version // "") | \(if .live == null then "not probed" elif .live.state == "live" then .live.version else .live.state end)"
    + " | \(.reason // "")\(if .until then " until \(.until)" else "" end)\(if .code then " \(.code)" else "" end) |"' "$plan"
} >>"${GITHUB_STEP_SUMMARY:-/dev/null}"

say "$(jq -r '.counts | "deploy \(.deploy), live \(.live), waiting \(.waiting), blocked \(.blocked), error \(.error), unprobed \(.unprobed)"' "$plan"); $(jq length <<<"$apply_environments") environment(s) to apply"
