#!/usr/bin/env bash
# Runs probe.sh against the fake relmap and git of ../release-lib/fakes,
# with no network: the fake relmap replays the contract's probe
# documents (../deploy-lib/contract) and saves fake plans where relmap
# saves them.
#
#   .github/actions/deploy-probe/test.sh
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
probe() {
  "$here/probe.sh"
}
is() { [ "$(output "$1")" = "$2" ]; }
one_error() { [ "$(grep -c '^::error' "$work/stderr")" = 1 ]; }
asked() { grep -qxF -- "relmap deploy $1 --json" "$work/log"; }
out_dir="$work/runner/relmap-deploy"

fresh
INPUT_ENVIRONMENT=production run "probe production, saving its plans" 0 "probed 2 deployment(s) of production; saved plans under" probe
check "asks relmap for the one environment, preparing, after fetching the tags" eval \
  'asked "probe --env production --branch main --remote origin --prepare $out_dir/prepared" && count_is "^git fetch --quiet --tags origin$" 1'
check "writes live-production.json, relmap's document byte for byte" eval \
  'jq -S . "$contract/live-production.json" | cmp -s - "$out_dir/live-production.json" && is live "$out_dir/live-production.json"'
check "the saved plan of the image is under prepared/<id>/, with prepared.json" eval \
  '[ -f "$out_dir/prepared/api-image@api-run/production/plan" ] && jq -e ".build | startswith(\"blake3:\")" "$out_dir/prepared/api-image@api-run/production/prepared.json" >/dev/null && is prepared "$out_dir/prepared" && is out "$out_dir"'
check "the summary tables live and target, and shows the saved plan's text and relmap's stderr" eval \
  'grep -q "^| \`api-image@api-run/production\` | 2.7.0 since 2026-11-20T10:02:00Z | 3.0.0 | \`api-image@api-run/production/plan\` |" "$work/summary" &&
  grep -q "^| \`api-bundle@api-worker/production\` | absent | 3.0.0 |  |" "$work/summary" &&
  grep -q "^plan api-image@api-run/production: 3.0.0 to apply" "$work/summary" &&
  grep -q "^Plan: api-image@api-run/production to 3.0.0, 1 to change.$" "$work/summary"'
check "nothing is complete yet" eval \
  'is complete false && is missing "[\"api-bundle@api-worker/production\",\"api-image@api-run/production\"]" && is drifted "[]"'
check "the plan's text is left out of the directory the job uploads, and is in the log" eval \
  '[ ! -e "$out_dir/prepared/api-image@api-run/production/plan.txt" ] && said "^::group::The saved plan api-image@api-run/production/plan$" &&
  said "^Plan: api-image@api-run/production to 3.0.0, 1 to change.$"'
INPUT_ENVIRONMENT=production run "probe it again" 0 "" probe
check "saves the plans afresh" eval '[ -f "$out_dir/prepared/api-image@api-run/production/plan" ]'

# A tool's text cannot end the summary's code block, and a long one is
# cut there.
printf 'line one\n```\n## not a heading\n````\n<img src=x>\n' >"$work/plan-text"
FAKE_RELMAP_PLAN_TEXT="$work/plan-text" INPUT_ENVIRONMENT=production run "a plan text holding code fences" 0 "" probe
check "is fenced by more backticks than any run in it" eval \
  'grep -qx "\`\`\`\`\`text" "$work/summary" && grep -qx "\`\`\`\`\`" "$work/summary" && grep -qx "## not a heading" "$work/summary"'
head -c 70000 /dev/zero | tr "\0" "x" >"$work/plan-text"
FAKE_RELMAP_PLAN_TEXT="$work/plan-text" INPUT_ENVIRONMENT=production run "a plan text longer than the cut" 0 "" probe
check "is cut, and says so" eval \
  'grep -q "^Cut at 65536 of its 70000 bytes; the job'"'"'s log has all of it.$" "$work/summary" && [ "$(wc -c <"$work/summary" | tr -d " ")" -lt 70000 ]'

INPUT_ENVIRONMENT=production INPUT_TO=2.7.0 run "break-glass: the plans of the version to roll to" 0 "" probe
check "asks relmap with --to" eval 'asked "probe --env production --branch main --remote origin --prepare $out_dir/prepared --to 2.7.0"'

INPUT_ENVIRONMENT=staging INPUT_SPLIT=false INPUT_DRIFT=true INPUT_NOW=2026-11-22T11:58:02Z \
  run "split false: no saved plans, with drift" 0 "probed 2 deployment(s) of staging" probe
check "asks relmap without --prepare, with --drift and --now" eval \
  'asked "probe --env staging --branch main --remote origin --drift --now 2026-11-22T11:58:02Z"'
check "saves nothing, says so" eval '[ ! -e "$out_dir/prepared" ] && is prepared ""'

FAKE_RELMAP_SCENARIO=complete INPUT_ENVIRONMENT=production run "split, and nothing to plan" 0 "probed 2 deployment(s) of production; no plan to save" probe
check "claims no saved plans" eval '! said "saved plans"'

FAKE_RELMAP_SCENARIO=complete INPUT_ENVIRONMENT=production INPUT_MODE=verify \
  run "verify: everything live" 0 "production complete: true; missing: \[\]; drifted: \[\]" probe
check "prepares nothing and outputs complete" eval \
  'asked "probe --env production --branch main --remote origin" && is complete true && is missing "[]" && is pending "[]"'
FAKE_RELMAP_SCENARIO=drifted INPUT_ENVIRONMENT=production INPUT_MODE=verify INPUT_DRIFT=true \
  run "verify: a deployment drifted" 0 "production complete: false" probe
check "outputs it as drifted, nothing missing" eval \
  'is drifted "[\"api-bundle@api-worker/production\"]" && is missing "[]" && is complete false'

# A promotion source of a dispatch limited to production, as the
# template probes it: what is live, for the decide job's --live, and no
# plan saved.
INPUT_ENVIRONMENT=staging INPUT_MODE=verify run "a promotion source, observed only" 0 "staging complete: false" probe
check "asks relmap without --prepare or --drift, and writes live-staging.json" eval \
  'asked "probe --env staging --branch main --remote origin" && jq -S . "$contract/live-staging.json" | cmp -s - "$out_dir/live-staging.json" && is prepared "" && [ ! -e "$out_dir/prepared" ]'

FAKE_RELMAP_SCENARIO=cannot INPUT_ENVIRONMENT=production run "a probe that fails (exit 3)" 1 "could not probe production (exit 3): error\[RELMAP-DEP001\]" probe
check "one error, no outputs" eval 'one_error && [ ! -s "$work/output" ]'
FAKE_RELMAP_SCHEMA=relmap.deploy-probe/2.0 INPUT_ENVIRONMENT=production \
  run "a probe document of another schema" 1 "a document of schema relmap.deploy-probe/2.0; this action reads relmap.deploy-probe/1.0" probe
check "one error, no outputs" eval 'one_error && [ ! -s "$work/output" ]'
INPUT_ENVIRONMENT=qa run "an environment relmap refuses (exit 2)" 1 "refused its arguments (exit 2)" probe

run "no environment" 1 "give the environment input" probe
check "calls nothing" eval '[ ! -s "$work/log" ]'
INPUT_ENVIRONMENT=production INPUT_SPLIT=yes run "a split that is no boolean" 1 "the split input is 'yes'" probe
check "calls nothing" eval '[ ! -s "$work/log" ]'
FAKE_GIT_FAIL='^git fetch' INPUT_ENVIRONMENT=production run "the tags cannot be fetched" 1 "could not fetch the tags of origin" probe
check "relmap is not called" eval 'count_is "^relmap " 0'

finish
