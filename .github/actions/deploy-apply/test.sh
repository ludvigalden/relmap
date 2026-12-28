#!/usr/bin/env bash
# Runs apply.sh against the fakes of ../release-lib/fakes, with no
# network: the fake relmap replays the contract (../deploy-lib/contract),
# the fake gh serves the GitHub environments' protection and the
# releases, the fake crane and aws the registry and a bucket, and the
# fake git the checkout's commit. Each case states what GitHub and the
# registries hold and what the step must do; every refusal before
# relmap leaves relmap uncalled.
#
#   .github/actions/deploy-apply/test.sh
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

HEAD_SHA=c0ffee0000000000000000000000000000000035
export FAKE_GIT_HEAD="$HEAD_SHA"
export INPUT_PLAN="$work/plan/plan.json"
export INPUT_PREPARED="$work/evidence/prepared"
export INPUT_EVIDENCE="$work/evidence"
apply() {
  "$here/apply.sh"
}
is() { [ "$(output "$1")" = "$2" ]; }
one_error() { [ "$(grep -c '^::error' "$work/stderr")" = 1 ]; }
relmap_not_called() { count_is '^relmap ' 0; }
asked() { grep -qxF -- "relmap deploy $1 --json" "$work/log"; }
result_dir="$work/runner/relmap-deploy-apply"

# A run's artifacts as the apply job downloads them: the plan, and the
# probe jobs' documents with their saved plans.
setup() {
  fresh
  contract_published
  rm -rf "$work/plan" "$work/evidence"
  mkdir -p "$work/plan" "$work/evidence/prepared/api-image@api-run/staging" "$work/evidence/prepared/api-image@api-run/production"
  jq -S . "$contract/plan.json" >"$work/plan/plan.json"
  cp "$contract/live-staging.json" "$contract/live-production.json" "$work/evidence/"
  for env in staging production; do
    echo "fake saved plan" >"$work/evidence/prepared/api-image@api-run/$env/plan"
  done
}
plan_edit() {
  jq "$1" "$work/plan/plan.json" >"$work/p" && mv "$work/p" "$work/plan/plan.json"
}
crane_set() {
  jq --arg d "$2" --arg t "$1" '.["ghcr.io/tern-dev/api"][$t] = $d' "$FAKE_CRANE_STATE/tags.json" >"$work/t" &&
    mv "$work/t" "$FAKE_CRANE_STATE/tags.json"
}
OTHER="sha256:$(printf '%064d' 0)"

setup
INPUT_ENVIRONMENT=staging INPUT_NOW=2026-11-22T12:03:10Z run "apply staging" 0 "api-image@api-run/staging deployed" apply
check "asks relmap with the plan, the saved plans and the evidence" eval \
  'asked "apply --plan $work/plan/plan.json --env staging --prepared $work/evidence/prepared --evidence $work/evidence --now 2026-11-22T12:03:10Z"'
check "writes result-staging.json, relmap's document byte for byte" eval \
  'jq -S . "$contract/result-staging.json" | cmp -s - "$result_dir/result-staging.json" && is result "$result_dir/result-staging.json"'
check "outputs what it deployed, and complete" eval 'is deployed "[\"api-image@api-run/staging\"]" && is complete true'
check "staging needs no approval: GitHub's environments are not asked" eval 'count_is "/environments/" 0'
check "the image to deploy is checked in the registry, the live bundle is not" eval \
  'count_is "^crane digest ghcr.io/tern-dev/api:3.0.0$" 1 && count_is "releases" 0'
check "everything is checked before relmap runs" eval \
  '[ "$(grep -n "^relmap " "$work/log" | cut -d: -f1)" -gt "$(grep -n "^crane " "$work/log" | cut -d: -f1)" ]'
check "the summary tables the result" eval 'grep -q "^| \`api-image@api-run/staging\` | deployed (forward) | 3.0.0 | 3.0.0 |" "$work/summary"'
INPUT_ENVIRONMENT=staging run "apply staging again" 0 "" apply
mkdir -p "$work/kept"
{
  printf 'restore point 1234\n50%%\r::error::not a command\n'
  printf '::add-mask::minted-1\r::error::nor this\n working\r  ::Add-Mask::minted-2\n'
} >"$work/kept/apply.stdout"
printf 'a warning\n::add-mask::minted-3' >"$work/kept/apply.stderr"
echo "an answer" >"$work/kept/probe.stdout"
printf '::error::said by a follow-up\n  | ::add-mask::minted-4\n' >"$work/says"
FAKE_RELMAP_SAYS="$work/says" FAKE_RELMAP_KEPT="$work/kept" INPUT_ENVIRONMENT=staging \
  run "a success whose forms printed something" 0 "restore point 1234" apply
check "shows what the apply form printed in a group, and not the probe's answer" eval \
  'said "::group::what the apply form of api-image@api-run/staging printed" && said "  | a warning" && ! said "an answer"'
# What the runner would do with the log, a carriage return ending a line
# too: the commands it takes, and the lines it shows, those between
# stop-commands and the token as they are.
runner() {
  tr '\r' '\n' <"$work/stderr" |
    awk 'stop != "" { if ($0 == "::" stop "::") stop = ""; else print "shown " $0; next }
      /^::stop-commands::/ { stop = substr($0, 18); next }
      /^[ \t]*::/ { print "command " $0; next } { print "shown " $0 }'
}
check "of what forms and follow-ups print, only the masks are commands" eval \
  '[ "$(runner | grep "^command" | grep -v "::group::\|::endgroup::" | sort | tr "\n" ";")" = "command ::add-mask::minted-1;command ::add-mask::minted-2;command ::add-mask::minted-3;command ::add-mask::minted-4;" ]'
check "and no value to mask is shown" eval '! runner | grep "^shown" | grep -q minted'
check "every group is closed" eval \
  '[ "$(runner | grep -c "^command ::group::")" -eq "$(runner | grep -c "^command ::endgroup::")" ] && ! runner | grep -q "^shown.*::.*group::"'

INPUT_ENVIRONMENT=production run "apply production, which requires a reviewer" 0 "requires a reviewer, as approval=environment asks" apply
check "asks GitHub for the environment's protection" eval 'count_is "^GET repos/tern-dev/tern/environments/production$" 1'
check "checks the image in the registry and the bundle on its GitHub release" eval \
  'count_is "^crane digest ghcr.io/tern-dev/api:3.0.0$" 1 && count_is "^GET repos/tern-dev/tern/releases\\?per_page=100$" 1'
check "outputs the waiting result" eval 'is deployed "[]" && is complete false'

# The approval: required reviewers, or no deploy; a wait timer alone
# approves nothing.
for env_case in absent unprotected branch-policy no-reviewers wait-timer-zero wait-timer; do
  setup
  case "$env_case" in
    absent) environments_set '{}'; want="has no GitHub environment production: a job naming one creates it with no protection" ;;
    unprotected) environments_set '{"tern-dev/tern/production": {name: "production", protection_rules: []}}'; want="requires no reviewer (a wait timer alone approves nothing)" ;;
    branch-policy) environments_set '{"tern-dev/tern/production": {name: "production", protection_rules: [{type: "branch_policy"}]}}'; want="requires no reviewer" ;;
    no-reviewers) environments_set '{"tern-dev/tern/production": {name: "production", protection_rules: [{type: "required_reviewers", reviewers: []}]}}'; want="requires no reviewer" ;;
    wait-timer-zero) environments_set '{"tern-dev/tern/production": {name: "production", protection_rules: [{type: "wait_timer", wait_timer: 0}]}}'; want="requires no reviewer" ;;
    wait-timer) environments_set '{"tern-dev/tern/production": {name: "production", protection_rules: [{type: "wait_timer", wait_timer: 15}, {type: "branch_policy"}]}}'; want="requires no reviewer (a wait timer alone approves nothing)" ;;
  esac
  INPUT_ENVIRONMENT=production run "approval=environment, the GitHub environment $env_case" 1 "$want" apply
  check "one error, relmap not called, nothing checked further" eval 'one_error && relmap_not_called && count_is "^crane " 0'
done
setup
environments_set '{"tern-dev/tern/production": {name: "production", protection_rules: [{type: "wait_timer", wait_timer: 15},
  {type: "required_reviewers", reviewers: [{type: "Team", reviewer: {slug: "ops"}}]}]}}'
INPUT_ENVIRONMENT=production run "approval=environment, reviewers and a wait timer" 0 "requires a reviewer, as approval=environment asks" apply
setup
plan_edit '(.environments[] | select(.name == "production")).name = "prod eu/1"
  | (.deployments[] | select(.environment.name == "production")).environment.name = "prod eu/1"'
INPUT_ENVIRONMENT="prod eu/1" run "an environment name with a space and a slash" 1 "has no GitHub environment prod eu/1" apply
check "is asked for by its encoded name" eval 'count_is "^GET repos/tern-dev/tern/environments/prod%20eu%2F1$" 1 && relmap_not_called'
setup
FAKE_GH_FAIL='/environments/' INPUT_ENVIRONMENT=production run "GitHub cannot say what protects the environment" 1 "could not read the protection rules of the GitHub environment production" apply
check "one error, relmap not called" eval 'one_error && relmap_not_called'

# The sources: the image and the bundle where the release put them.
setup
crane_set 3.0.0 ""
jq 'del(.["ghcr.io/tern-dev/api"]["3.0.0"])' "$FAKE_CRANE_STATE/tags.json" >"$work/t" && mv "$work/t" "$FAKE_CRANE_STATE/tags.json"
INPUT_ENVIRONMENT=staging run "an image the registry lacks" 1 "api-image@api-run/staging: ghcr.io/tern-dev/api:3.0.0 is not in the registry" apply
check "one error, relmap not called" eval 'one_error && relmap_not_called'
setup
crane_set 3.0.0 "$OTHER"
INPUT_ENVIRONMENT=staging run "an image the registry holds at another digest" 1 "ghcr.io/tern-dev/api:3.0.0 is the manifest $OTHER, not the sha256:" apply
check "one error, relmap not called" eval 'one_error && relmap_not_called'
setup
FAKE_CRANE_FAIL='^crane digest' INPUT_ENVIRONMENT=staging run "a registry that cannot be asked" 1 "could not ask the registry for the digest of ghcr.io/tern-dev/api:3.0.0" apply
check "one error, relmap not called" eval 'one_error && relmap_not_called'
setup
jq '(.[0].assets[0].digest) = "sha256:\("0" * 64)"' "$FAKE_GH_STATE/releases.json" >"$work/r" && mv "$work/r" "$FAKE_GH_STATE/releases.json"
INPUT_ENVIRONMENT=production run "a release asset of another digest" 1 "the asset api-bundle-3.0.0.js of api-v3.0.0 in tern-dev/tern has sha256 0000" apply
check "one error, relmap not called" eval 'one_error && relmap_not_called'
setup
jq 'map(.draft = true)' "$FAKE_GH_STATE/releases.json" >"$work/r" && mv "$work/r" "$FAKE_GH_STATE/releases.json"
crane_set 3.0.0 "$OTHER"
INPUT_ENVIRONMENT=production run "a draft release and an image at another digest: both named, once" 1 \
  "tern-dev/tern has no published release api-v3.0.0 with the asset api-bundle-3.0.0.js; api-image@api-run/production: ghcr.io/tern-dev/api:3.0.0 is the manifest" apply
check "one error, relmap not called" eval 'one_error && relmap_not_called'

# An object-store source: the object's sha256 metadata is the file's.
setup
bundle_sha="$(jq -r '.deployments[0].artifact.files[0].sha256' "$work/plan/plan.json")"
plan_edit '(.deployments[] | select(.id == "api-bundle@api-worker/staging")) |= (.state = "deploy"
  | .artifact.sources = [{target: "dist", kind: "object-store", url: "s3://tern-dist/api/3.0.0/api-bundle-3.0.0.js"}])'
mkdir -p "$FAKE_STORE_STATE/s3/tern-dist/api/3.0.0"
echo bundle >"$FAKE_STORE_STATE/s3/tern-dist/api/3.0.0/api-bundle-3.0.0.js"
jq -n --arg s "$bundle_sha" '{sha256: $s}' >"$FAKE_STORE_STATE/s3/tern-dist/api/3.0.0/api-bundle-3.0.0.js.meta.json"
INPUT_ENVIRONMENT=staging run "an object holding its tag's digest" 0 "s3://tern-dist/api/3.0.0/api-bundle-3.0.0.js holds the file its tag lists" apply
check "asks S3 for the object" eval 'count_is "^aws s3api head-object --bucket tern-dist --key api/3.0.0/api-bundle-3.0.0.js" 1'
echo '{"sha256":"0000"}' >"$FAKE_STORE_STATE/s3/tern-dist/api/3.0.0/api-bundle-3.0.0.js.meta.json"
INPUT_ENVIRONMENT=staging run "an object of another digest" 1 "has the sha256 '0000', which its tag lists for no file of api-bundle" apply
check "one error, relmap not called" eval 'one_error && relmap_not_called'
plan_edit '(.deployments[] | select(.id == "api-bundle@api-worker/staging")) |= (.artifact.sources = [{target: "x", kind: "go-module-proxy", url: "https://proxy.test"}])'
INPUT_ENVIRONMENT=staging run "a source of a kind it cannot check" 1 "a source of kind go-module-proxy, which deploy-apply cannot check" apply
check "relmap not called" relmap_not_called

# relmap's verdicts.
setup
FAKE_RELMAP_SCENARIO=refused INPUT_ENVIRONMENT=staging run "relmap refuses an item (exit 1)" 1 "refused what changed or did not verify in staging (exit 1): api-image@api-run/staging refused (RELMAP-DEP006)" apply
check "one error, and the result is output for the upload" eval \
  'one_error && is result "$result_dir/result-staging.json" && is complete false && is deployed "[]"'
FAKE_RELMAP_SCENARIO=failed INPUT_ENVIRONMENT=staging run "a form fails (exit 3)" 1 "failed in staging (exit 3): api-image@api-run/staging failed. Re-run the workflow" apply
check "one error, and the result is output" eval 'one_error && is result "$result_dir/result-staging.json"'
FAKE_RELMAP_SCENARIO=cannot INPUT_ENVIRONMENT=staging run "relmap fails with no document (exit 3)" 1 "failed in staging (exit 3): error: the credentials" apply
check "one error, no result left behind" eval 'one_error && [ -z "$(output result)" ] && [ ! -e "$result_dir/result-staging.json" ]'
FAKE_RELMAP_SCHEMA=relmap.deploy-result/2.0 INPUT_ENVIRONMENT=staging run "a result of another schema" 1 "a document of schema relmap.deploy-result/2.0; this action reads relmap.deploy-result/1.0" apply

# Refused before anything is asked.
setup
FAKE_GIT_HEAD=1111111111111111111111111111111111111111 INPUT_ENVIRONMENT=staging \
  run "a checkout at another commit than the plan's" 1 "the plan was made at $HEAD_SHA and this job checked out 1111111111111111111111111111111111111111" apply
check "one error; nothing but git asked" eval 'one_error && [ "$(grep -vc "^git " "$work/log")" = 0 ]'

# The branch's tip: an approval that waited while a yank landed. relmap
# asks the remote and refuses; the action passes --allow-behind only
# when its input says so.
NEWER=2222222222222222222222222222222222222222
FAKE_GIT_TIP="$NEWER" INPUT_ENVIRONMENT=production \
  run "the branch moved on after the plan" 1 "refused production (exit 1): error\[RELMAP-DEP020\]: $work/plan/plan.json was made at $HEAD_SHA, and main on origin is at $NEWER: a newer run plans again; nothing was applied" apply
check "relmap asks the remote for the branch's tip, once; one error; no result" eval \
  'count_is "^git ls-remote -- origin refs/heads/main$" 1 && one_error && [ -z "$(output result)" ]'
check "says how to apply an older plan deliberately" eval 'said "set allow-behind to true"'
check "relmap is asked without --allow-behind" eval \
  'asked "apply --plan $work/plan/plan.json --env production --prepared $work/evidence/prepared --evidence $work/evidence"'
FAKE_GIT_TIP="$NEWER" INPUT_ENVIRONMENT=staging INPUT_ALLOW_BEHIND=true \
  run "allow-behind applies an older plan deliberately" 0 "allow-behind is true: the plan is applied even if main has moved past $HEAD_SHA" apply
check "relmap applies it with --allow-behind, and asks no remote" eval \
  'asked "apply --plan $work/plan/plan.json --env staging --allow-behind --prepared $work/evidence/prepared --evidence $work/evidence" && count_is "^git ls-remote" 0'
FAKE_GIT_TIP="" FAKE_GIT_HEAD="$HEAD_SHA" INPUT_ENVIRONMENT=staging run "the remote has no such branch" 1 \
  "failed in staging (exit 3): relmap: remote origin has no branch main, so whether the plan is current cannot be told; nothing was applied" apply
check "one error, no result" eval 'one_error && [ -z "$(output result)" ]'
FAKE_GIT_FAIL='^git ls-remote' INPUT_ENVIRONMENT=staging run "the remote cannot be asked" 1 \
  "failed in staging (exit 3): relmap: cannot read branch main of remote origin: fatal: unable to access" apply
check "one error, no result" eval 'one_error && [ -z "$(output result)" ]'
INPUT_ENVIRONMENT=staging INPUT_ALLOW_BEHIND=yes run "an allow-behind that is no boolean" 1 "the allow-behind input is 'yes'" apply
check "calls nothing" eval '[ ! -s "$work/log" ]'

# What the plan deploys is what was approved: a target that changed
# since the plan is refused.
setup
plan_edit '(.deployments[] | select(.id == "api-image@api-run/staging")) |= (.version = "2.9.0" | .build = "blake3:\("c" * 64)")'
INPUT_ENVIRONMENT=staging run "a target other than the plan's" 1 \
  "refused what changed or did not verify in staging (exit 1): api-image@api-run/staging refused (RELMAP-DEP013)" apply
check "relmap says what the plan deploys and what the target is" eval \
  'said "error\[RELMAP-DEP013\]: api-image@api-run/staging: the plan deploys 2.9.0, but 3.0.0 is the target now; plan again"'
check "the result says target-changed" eval \
  '[ "$(jq -r ".deployments[] | select(.id == \"api-image@api-run/staging\") | .reason" "$result_dir/result-staging.json")" = target-changed ]'
plan_edit '.schema = "relmap.deploy-plan/2.0"'
INPUT_ENVIRONMENT=staging run "a plan of another schema" 1 "a document of schema relmap.deploy-plan/2.0; this action reads relmap.deploy-plan/1.0" apply
check "calls nothing" eval '[ ! -s "$work/log" ]'
setup
INPUT_ENVIRONMENT=qa run "an environment the plan does not have" 1 "the plan has no environment qa; it has: staging, production" apply
check "relmap not called" relmap_not_called
INPUT_ENVIRONMENT=staging INPUT_PLAN="$work/nothing.json" run "no plan file" 1 "download the decide job's deploy-plan artifact" apply
check "calls nothing" eval '[ ! -s "$work/log" ]'
INPUT_ENVIRONMENT=staging INPUT_EVIDENCE="$work/evidence
$work/missing" run "an evidence directory that is not there" 1 "the evidence directory $work/missing is not there" apply
check "relmap not called" relmap_not_called

# A download that matched no artifact leaves its directory empty.
mkdir -p "$work/empty"
INPUT_ENVIRONMENT=staging INPUT_EVIDENCE="$work/evidence
$work/empty" run "an empty evidence directory" 1 "$work/empty holds no files, and should hold" apply
check "relmap not called" relmap_not_called
INPUT_ENVIRONMENT=staging INPUT_FILES="$work/empty" run "an empty files directory" 1 "$work/empty holds no files, and should hold" apply
check "relmap not called" relmap_not_called

# The split of plan and apply.
setup
INPUT_ENVIRONMENT=staging INPUT_PREPARED="" run "split without prepared" 1 "split is true and no prepared input" apply
check "relmap not called" relmap_not_called
rm -rf "$work/evidence/prepared"
INPUT_ENVIRONMENT=staging run "split, the probe saved no plan" 0 "the probe job saved no plan" apply
check "relmap still gets --prepared, and judges the missing plans" eval \
  'asked "apply --plan $work/plan/plan.json --env staging --prepared $work/evidence/prepared --evidence $work/evidence"'
INPUT_ENVIRONMENT=staging INPUT_SPLIT=false run "split false" 0 "the saved plans under" apply
check "relmap plans and applies itself: no --prepared" eval \
  'asked "apply --plan $work/plan/plan.json --env staging --evidence $work/evidence"'

finish
