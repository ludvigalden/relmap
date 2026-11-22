#!/usr/bin/env bash
# Runs plan.sh against the fake relmap and git of ../release-lib/fakes,
# with no network: the fake relmap replays the deployment contract
# (../deploy-lib/contract), so each case states what relmap answers and
# what the step must output.
#
#   .github/actions/deploy-plan/test.sh
#
# Prints one line per case and exits nonzero when one fails.
#
# The conditions handed to check are single-quoted, expanded when it
# evals them.
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../release-lib/test-lib.sh
. "$here/../release-lib/test-lib.sh"

export GITHUB_REF_NAME=main
plan() {
  "$here/plan.sh"
}
is() { [ "$(output "$1")" = "$2" ]; }
one_error() { [ "$(grep -c '^::error' "$work/stderr")" = 1 ]; }
relmap_not_called() { count_is '^relmap ' 0; }
asked() { grep -qxF -- "relmap deploy $1 --json" "$work/log"; }

fresh
mkdir -p "$work/live"
cp "$contract/live-staging.json" "$contract/live-production.json" "$work/live/"

INPUT_STAGE=desired run "desired: the environments to probe" 0 "unprobed 4; 0 environment(s) to apply" plan
check "asks relmap with --no-probe after fetching the tags" eval \
  'asked "plan --branch main --remote origin --no-probe" && count_is "^git fetch --quiet --tags origin$" 1'
check "outputs the environments in order, with their observe environments" eval \
  'is environments "[{\"name\":\"staging\",\"observe\":\"staging-observe\",\"apply\":false,\"approval\":\"none\",\"after\":[],\"source\":false},{\"name\":\"production\",\"observe\":\"production-observe\",\"apply\":false,\"approval\":\"environment\",\"after\":[\"staging\"],\"source\":false}]" && is count 2'
check "nothing to apply, nothing waits or is blocked" eval \
  'is apply-environments "[]" && is apply-count 0 && is waiting "[]" && is blocked "[]"'
check "outputs the plan's path and head" eval \
  '[ "$(output plan)" = "$RUNNER_TEMP/relmap-deploy-plan/plan.json" ] && is head c0ffee0000000000000000000000000000000035'

INPUT_STAGE=decide INPUT_LIVE="$work/live" INPUT_NOW=2026-11-22T12:00:00Z \
  run "decide: the plan judged by the probe documents" 0 "deploy 1, live 1, waiting 2" plan
check "asks relmap with --live and --now" eval \
  'asked "plan --branch main --remote origin --live $work/live --now 2026-11-22T12:00:00Z"'
check "the plan is relmap's document, byte for byte" eval \
  'jq -S . "$contract/plan.json" | cmp -s - "$(output plan)"'
check "staging is to apply; production waits" eval \
  'is apply-environments "[{\"name\":\"staging\",\"observe\":\"staging-observe\",\"apply\":true,\"approval\":\"none\",\"after\":[],\"source\":false}]" && is apply-count 1 && is unprobed-environments "[]"'
check "the waiting items, with the soak's until" eval \
  'is waiting "[{\"id\":\"api-bundle@api-worker/production\",\"reason\":\"soak\",\"until\":\"2026-11-22T12:05:00Z\"},{\"id\":\"api-image@api-run/production\",\"reason\":\"promotion\"}]" && is blocked "[]"'
check "the summary tables every deployment" eval \
  'grep -q "^| \`api-image@api-run/staging\` | deploy (forward) | 3.0.0 | 2.7.0 |" "$work/summary" && [ "$(grep -c "^| \`api-" "$work/summary")" = 4 ]'

# A dispatch with `environment`: the environments it promotes from are
# probed (observe only) and read, never applied.
INPUT_STAGE=desired INPUT_ENVIRONMENT=production run "desired: one environment, with its promotion source" 0 "" plan
check "asks relmap with --env" eval 'asked "plan --branch main --remote origin --no-probe --env production"'
check "outputs production and staging, the source it promotes from, in order" eval \
  'is environments "[{\"name\":\"staging\",\"observe\":\"staging-observe\",\"apply\":false,\"approval\":\"none\",\"after\":[],\"source\":true},{\"name\":\"production\",\"observe\":\"production-observe\",\"apply\":false,\"approval\":\"environment\",\"after\":[\"staging\"],\"source\":false}]" && is count 2'
INPUT_STAGE=decide INPUT_LIVE="$work/live" INPUT_ENVIRONMENT=production INPUT_ENVIRONMENTS="$(output environments)" INPUT_NOW=2026-11-22T12:00:00Z \
  run "decide: one environment, judged with its source's probe" 0 "waiting 2" plan
check "asks relmap with --env and the probe documents of both" eval \
  'asked "plan --branch main --remote origin --live $work/live --env production --now 2026-11-22T12:00:00Z"'
check "the plan holds production's deployments only, and staging with apply false" eval \
  '[ "$(jq -c "[.deployments[].id], [.environments[] | [.name, .apply]]" "$(output plan)" | paste -sd " " -)" = "[\"api-bundle@api-worker/production\",\"api-image@api-run/production\"] [[\"staging\",false],[\"production\",false]]" ]'
check "nothing of staging to apply" eval 'is apply-environments "[]" && is apply-count 0'
mkdir -p "$work/live-prod"
cp "$contract/live-production.json" "$work/live-prod/"
INPUT_STAGE=decide INPUT_LIVE="$work/live-prod" INPUT_ENVIRONMENT=production \
  run "decide: one environment without its source's probe" 1 "could not decide what main deploys (exit 3): relmap: $work/live-prod holds no live-staging.json; probe staging first" plan
check "one error" one_error

INPUT_STAGE=decide INPUT_LIVE="$work/live-prod" INPUT_ENVIRONMENT=production INPUT_TO=3.0.0 \
  run "decide: break-glass to a version for one environment" 0 "" plan
check "asks relmap with --env and --to; break-glass reads no source's probe" eval 'asked "plan --branch main --remote origin --live $work/live-prod --env production --to 3.0.0"'
check "the plan relmap wrote records the version rolled to" eval '[ "$(jq -r .to "$(output plan)")" = 3.0.0 ]'
check "the summary says it writes nothing durable and points at the yank" eval \
  'grep -q "^Break-glass: production rolls to 3.0.0 for this run only. Nothing durable is written" "$work/summary" && grep -q "yank it in its release record" "$work/summary"'

FAKE_RELMAP_SCENARIO=blocked INPUT_STAGE=decide INPUT_LIVE="$work/live" \
  run "blocked and error items do not fail the step" 0 "api-image@api-run/production is blocked: live-ahead (RELMAP-DEP002)" plan
check "outputs them as blocked, each with its code, and staging still applies" eval \
  'is blocked "[{\"id\":\"api-bundle@api-worker/production\",\"state\":\"error\",\"reason\":\"probe-unknown\",\"code\":\"RELMAP-DEP014\"},{\"id\":\"api-image@api-run/production\",\"state\":\"blocked\",\"reason\":\"live-ahead\",\"code\":\"RELMAP-DEP002\"}]" && is apply-count 1'
check "a warning each, no error" eval \
  '[ "$(grep -c "^::warning title=deploy-plan::" "$work/stderr")" = 2 ] && ! grep -q "^::error" "$work/stderr"'
check "shows relmap's stderr" eval 'said "3.1.0 is live, newer than the target 3.0.0"'

FAKE_RELMAP_SCENARIO=to-refused INPUT_STAGE=decide INPUT_LIVE="$work/live" INPUT_ENVIRONMENT=production INPUT_TO=9.9.9 \
  run "a refused --to fails the step" 1 "refused the plan (exit 1): error\[RELMAP-DEP008\]" plan
check "one error" one_error
check "outputs nothing" eval '[ ! -s "$work/output" ]'

FAKE_RELMAP_SCENARIO=cannot INPUT_STAGE=decide INPUT_LIVE="$work/live" \
  run "relmap cannot decide (exit 3)" 1 "could not decide what main deploys (exit 3): error\[RELMAP-DEP001\]" plan
check "one error, no outputs" eval 'one_error && [ ! -s "$work/output" ]'

# The environments of the desired stage, and a probe that failed.
ENVS='[{"name":"staging","observe":"staging-observe","apply":false,"approval":"none","after":[]},{"name":"production","observe":"production-observe","apply":false,"approval":"environment","after":["staging"]},{"name":"edge","observe":"edge-observe","apply":false,"approval":"none","after":["production"]}]'
mkdir -p "$work/live-some"
cp "$contract/live-staging.json" "$work/live-some/"
INPUT_STAGE=decide INPUT_LIVE="$work/live-some" INPUT_ENVIRONMENTS="$ENVS" \
  run "decide: a probe document missing leaves its environment out" 0 "production has no probe document, or follows one that has none" plan
check "plans only the environments with documents, the ones after the missing one left out too" eval \
  'asked "plan --branch main --remote origin --live $work/live-some --env staging" && is unprobed-environments "[\"edge\",\"production\"]"'
check "a warning for each left out" eval '[ "$(grep -c "^::warning title=deploy-plan::.* has no probe document" "$work/stderr")" = 2 ]'
cp "$contract/live-production.json" "$work/live-some/"
INPUT_STAGE=decide INPUT_LIVE="$work/live-some" INPUT_ENVIRONMENTS="$ENVS" run "decide: the last environment's probe missing" 0 "" plan
check "plans the two with documents" eval \
  'asked "plan --branch main --remote origin --live $work/live-some --env staging --env production" && is unprobed-environments "[\"edge\"]"'
INPUT_STAGE=decide INPUT_LIVE="$work/live" INPUT_ENVIRONMENTS='[{"name":"staging"},{"name":"production"}]' run "decide: every document there" 0 "" plan
check "no --env: relmap plans them all" eval 'asked "plan --branch main --remote origin --live $work/live" && is unprobed-environments "[]"'
INPUT_STAGE=decide INPUT_LIVE="$work/live" INPUT_ENVIRONMENTS='[{"name":"qa"}]' run "decide: no document of any environment expected" 1 "every probe job failed, so nothing can be decided" plan
check "relmap not called" relmap_not_called
INPUT_STAGE=decide INPUT_LIVE="$work/live" INPUT_ENVIRONMENTS='staging' run "environments that is no JSON array" 1 "the environments input is no JSON array" plan
check "calls nothing" eval '[ ! -s "$work/log" ]'
INPUT_STAGE=desired INPUT_ENVIRONMENTS="$ENVS" run "environments at the desired stage" 1 "give it to the decide stage, not to desired" plan
check "calls nothing" eval '[ ! -s "$work/log" ]'

FAKE_RELMAP_SCHEMA=relmap.deploy-plan/1.1 INPUT_STAGE=decide INPUT_LIVE="$work/live" \
  run "a later minor of the schema is read" 0 "" plan
check "outputs the plan" eval '[ -s "$work/output" ]'
for schema in relmap.deploy-plan/2.0 relmap.deploy-plan/1.x relmap.deploy-probe/1.0; do
  FAKE_RELMAP_SCHEMA="$schema" INPUT_STAGE=decide INPUT_LIVE="$work/live" \
    run "a document of schema $schema is refused" 1 "a document of schema $schema; this action reads relmap.deploy-plan/1.0" plan
  check "one error, no outputs" eval 'one_error && [ ! -s "$work/output" ]'
done

# Refused before relmap runs.
INPUT_STAGE=probe run "an unknown stage" 1 "the stage input is 'probe'" plan
check "calls nothing" eval '[ ! -s "$work/log" ] && one_error'
INPUT_STAGE=decide INPUT_LIVE="$work/live" INPUT_TO=3.0.0 run "to without environment" 1 "give the environment input too" plan
check "calls nothing" eval '[ ! -s "$work/log" ]'
INPUT_STAGE=desired INPUT_ENVIRONMENT=production INPUT_TO=3.0.0 run "to at the desired stage" 1 "give it to the decide stage" plan
check "calls nothing" eval '[ ! -s "$work/log" ]'
INPUT_STAGE=decide run "decide without live" 1 "give the live input" plan
check "calls nothing" eval '[ ! -s "$work/log" ]'
mkdir -p "$work/empty"
INPUT_STAGE=decide INPUT_LIVE="$work/empty" run "decide with no probe document" 1 "holds no live-\*.json document of a probe job" plan
check "calls nothing" eval '[ ! -s "$work/log" ]'
FAKE_GIT_FAIL='^git fetch' INPUT_STAGE=desired run "the tags cannot be fetched" 1 "could not fetch the tags of origin" plan
check "relmap is not called" relmap_not_called

finish
