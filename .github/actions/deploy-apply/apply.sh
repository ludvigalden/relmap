#!/usr/bin/env bash
# The deploy-apply action: applies one environment of a deploy plan
# with `relmap deploy apply`, in the protected job that holds the
# environment's deploy identity.
#
# Before relmap runs, four things relmap cannot see are held:
#
#   1. the plan was made at the commit this job checked out;
#   2. that commit is still the tip of the plan's branch on the remote:
#      an approval can wait for hours, and a yank (or any merge) that
#      landed meanwhile is planned by the newer run, so an older plan is
#      refused rather than applied, unless allow-older-head says so;
#   3. an environment the map has approved by GitHub
#      (approval=environment) is one whose GitHub environment requires a
#      reviewer: a job naming an environment GitHub does not have
#      creates it unprotected, and a wait timer alone approves nothing;
#   4. each deployment about to run finds its artifact where the plan
#      says, at the digest its release's tag lists.
#
# relmap then re-probes, re-judges (with the other environments' probe
# and result documents of this run as evidence) and applies only what
# it judges `deploy`; it refuses what changed since the plan.
#
# Inputs come from INPUT_* variables the action sets; results are step
# outputs.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=deploy-apply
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

plan="$(abs_path "${INPUT_PLAN:-}")"
environment="${INPUT_ENVIRONMENT:-}"
repo="${INPUT_REPOSITORY:-${GITHUB_REPOSITORY:-}}"
split="${INPUT_SPLIT:-true}"
prepared="$(abs_path "${INPUT_PREPARED:-}")"
files="$(abs_path "${INPUT_FILES:-}")"
remote="${INPUT_REMOTE:-origin}"
allow_older="${INPUT_ALLOW_OLDER_HEAD:-false}"
out="$(abs_path "${INPUT_OUT:-${RUNNER_TEMP:+$RUNNER_TEMP/relmap-deploy-apply}}")"
evidence=""
while IFS= read -r dir; do
  [ -z "$dir" ] || evidence="$evidence$(abs_path "$dir")
"
done <<<"${INPUT_EVIDENCE:-}"

[ -n "$environment" ] || fail "no environment to apply: give the environment input"
[ -n "$plan" ] || fail "no plan to apply: give the plan input, the plan.json the decide job uploaded"
[ -n "$repo" ] || fail "no repository whose environment to check: give the repository input"
[ -n "$out" ] || fail "no directory for the result: give the out input (RUNNER_TEMP is not set)"
case "$split" in true | false) ;; *) fail "the split input is '$split': give true or false" ;; esac
case "$allow_older" in true | false) ;; *) fail "the allow-older-head input is '$allow_older': give true or false" ;; esac
[ -f "$plan" ] || fail "the plan $plan is not there: download the decide job's deploy-plan artifact before applying"
doc_check "$plan" "$PLAN_SCHEMA"

cd "${INPUT_WORKING_DIRECTORY:-.}"

# 1. The commit.
head="$(jq -r '.head // ""' "$plan")"
checkout="$(git rev-parse HEAD 2>"$work/git.err")" || {
  cat "$work/git.err" >&2
  fail "$PWD is no git checkout: check out the plan's head ($head) before applying"
}
[ "$head" = "$checkout" ] ||
  fail "the plan was made at $head and this job checked out $checkout: check out the plan job's head output, so the forms run in the tree that was planned"

# 2. The branch's tip.
branch="$(jq -r '.branch // ""' "$plan")"
[ -n "$branch" ] || fail "the plan names no branch: it is no plan of relmap.deploy-plan/1.0"
tip="$(git ls-remote "$remote" "refs/heads/$branch" </dev/null 2>"$work/git.err")" || {
  cat "$work/git.err" >&2
  fail "could not ask $remote for the tip of $branch: the plan is applied only while $head is that tip; check the checkout's remote and token"
}
tip="${tip%%[[:space:]]*}"
[ -n "$tip" ] || fail "$remote has no branch $branch, which the plan was made for: nothing was applied"
if [ "$tip" != "$head" ]; then
  if [ "$allow_older" = true ]; then
    say "the plan was made at $head and $branch is at $tip on $remote; allow-older-head is true, so the older plan is applied"
  else
    fail "the plan was made at $head and $branch is at $tip on $remote: something landed after the plan (a yank, a release, any merge), and the run for $tip plans again, so this plan is not applied: nothing was applied. To apply it deliberately (a re-run of an older run), set allow-older-head to true"
  fi
fi

# 3. The approval.
env_entry="$(jq -c --arg e "$environment" '.environments[] | select(.name == $e)' "$plan")"
[ -n "$env_entry" ] ||
  fail "the plan has no environment $environment; it has: $(jq -r '[.environments[].name] | join(", ")' "$plan")"
approval="$(jq -r '.approval' <<<"$env_entry")"
case "$approval" in
  environment)
    environment_protection "$repo" "$environment"
    case "$protection" in
      protected) say "the GitHub environment $environment of $repo requires a reviewer, as approval=environment asks" ;;
      absent) fail "the map has $environment approved by GitHub (approval=environment), and $repo has no GitHub environment $environment: a job naming one creates it with no protection. Create it with required reviewers (Settings, Environments), or set approval=none on its promote: nothing was applied" ;;
      *) fail "the map has $environment approved by GitHub (approval=environment), and the GitHub environment $environment of $repo requires no reviewer (a wait timer alone approves nothing), so no one approves this deploy. Add required reviewers (Settings, Environments, $environment), or set approval=none on its promote: nothing was applied" ;;
    esac
    ;;
  none) say "$environment deploys without approval (approval=none)" ;;
  *) fail "the plan gives $environment the approval '$approval', which this action does not know: use the deploy actions of the same revision as the relmap that plans" ;;
esac

# 4. The sources.
: >"$work/sources.bad"
while IFS= read -r item <&7; do
  source_check "$item"
done 7< <(jq -c --arg e "$environment" '.deployments[]
  | select(.environment.name == $e and (.state == "deploy" or .state == "waiting"))' "$plan")
if [ -s "$work/sources.bad" ]; then
  fail "the artifacts $environment would deploy are not where their releases put them, at the digests their tags list: $(paste -sd ';' "$work/sources.bad" | sed 's/;/; /g'). Finish publishing the release (release-verify says what is missing) before deploying it: nothing was applied"
fi

deploy_fetch "$remote"

args=(apply --plan "$plan" --env "$environment")
if [ "$split" = true ]; then
  [ -n "$prepared" ] || fail "split is true and no prepared input names where the probe job's saved plans were downloaded: give it, or set split to false on both deploy-probe and deploy-apply"
  if [ ! -d "$prepared" ]; then
    # The probe saved no plan of this environment; relmap refuses any
    # deployment whose plan it expected and does not find.
    say "$prepared is not there: the probe job saved no plan"
    mkdir -p "$prepared"
  fi
  args+=(--prepared "$prepared")
elif [ -n "$prepared" ]; then
  say "split is false: the saved plans under $prepared are not used, and each deployment is planned and applied here"
fi
while IFS= read -r dir; do
  [ -n "$dir" ] || continue
  [ -d "$dir" ] || fail "the evidence directory $dir is not there: download the other environments' deploy artifacts there, or leave it out"
  args+=(--evidence "$dir")
done <<<"$evidence"
if [ -n "$files" ]; then
  [ -d "$files" ] || fail "the files directory $files is not there"
  args+=(--files "$files")
fi
[ -z "${INPUT_NOW:-}" ] || args+=(--now "$INPUT_NOW")

mkdir -p "$out"
result="$out/result-$environment.json"
rm -f "$result"
relmap_deploy "$result" "${args[@]}"
relmap_said apply
case "$relmap_status" in
  0 | 1 | 3) ;;
  2) fail "relmap deploy apply refused its arguments (exit 2): $(grep -m1 . "$work/relmap.err" || echo "no message")" ;;
  *) fail "relmap deploy apply exited $relmap_status" ;;
esac
if [ ! -s "$result" ]; then
  rm -f "$result"
  case "$relmap_status" in
    0) doc_check "$result" "$RESULT_SCHEMA" ;;
    1) fail "relmap deploy apply refused $environment (exit 1): $(relmap_first_error)" ;;
    *) fail "relmap deploy apply failed in $environment (exit 3): $(relmap_first_error). Re-run the workflow: a re-run probes again and applies only what is not live" ;;
  esac
fi
doc_check "$result" "$RESULT_SCHEMA"
[ "$(jq -r .environment "$result")" = "$environment" ] ||
  fail "relmap deploy apply answered for the environment $(jq -r .environment "$result"), not $environment"

out result "$result"
out deployed "$(jq -c '[.deployments[] | select(.outcome == "deployed") | .id]' "$result")"
out complete "$(jq -r '.complete' "$result")"

{
  echo "### relmap deploy apply of $environment at \`$head\`"
  echo
  echo "| Deployment | Outcome | Version | Live | Why |"
  echo "| --- | --- | --- | --- | --- |"
  jq -r '.deployments[] | "| `\(.id)` | \(.outcome)\(if .direction then " (\(.direction))" else "" end) | \(.version // "")"
    + " | \(if .live == null then "unknown" elif .live.state == "live" then .live.version else .live.state end)"
    + " | \(.reason // "")\(if .code then " \(.code)" else "" end) |"' "$result"
} >>"${GITHUB_STEP_SUMMARY:-/dev/null}"

stopped="$(jq -r '[.deployments[] | select(.outcome == "refused" or .outcome == "failed" or .outcome == "unverified")
  | "\(.id) \(.outcome)\(if .code then " (\(.code))" else "" end)"] | join("; ")' "$result")"
case "$relmap_status" in
  0) say "$environment: $(jq -r '[.deployments[] | "\(.id) \(.outcome)"] | join(", ")' "$result")" ;;
  1) fail "relmap deploy apply refused what changed or did not verify in $environment (exit 1): ${stopped:-see its output above}. Re-run the workflow to plan again" ;;
  *) fail "relmap deploy apply failed in $environment (exit 3): ${stopped:-see its output above}. Re-run the workflow: a re-run probes again and applies only what is not live" ;;
esac
