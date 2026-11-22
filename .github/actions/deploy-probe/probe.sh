#!/usr/bin/env bash
# The deploy-probe action: asks `relmap deploy probe` what is live in
# one environment, read-only, and writes its document as
# live-<environment>.json for the decide job, with the saved plans of
# what is not live yet under prepared/ beside it (the split of plan and
# apply), so the protected apply job applies exactly what its reviewer
# saw.
#
# It runs under the environment's read-only identity (the GitHub
# environment <name>-observe), never the deploy identity. With mode
# verify it prepares nothing and says whether every deployment is live
# at its target build.
#
# Inputs come from INPUT_* variables the action sets; results are step
# outputs.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

RELEASE_ACTION=deploy-probe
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

environment="${INPUT_ENVIRONMENT:-}"
branch="${INPUT_BRANCH:-${GITHUB_REF_NAME:-}}"
remote="${INPUT_REMOTE:-origin}"
mode="${INPUT_MODE:-probe}"
split="${INPUT_SPLIT:-true}"
drift="${INPUT_DRIFT:-false}"
out="$(abs_path "${INPUT_OUT:-${RUNNER_TEMP:+$RUNNER_TEMP/relmap-deploy}}")"

[ -n "$environment" ] || fail "no environment to probe: give the environment input"
[ -n "$branch" ] || fail "no branch to probe for: give the branch input"
[ -n "$out" ] || fail "no directory for the probe's document: give the out input (RUNNER_TEMP is not set)"
case "$mode" in probe | verify) ;; *) fail "the mode input is '$mode': give probe or verify" ;; esac
case "$split" in true | false) ;; *) fail "the split input is '$split': give true or false" ;; esac
case "$drift" in true | false) ;; *) fail "the drift input is '$drift': give true or false" ;; esac

cd "${INPUT_WORKING_DIRECTORY:-.}"
deploy_fetch "$remote"

mkdir -p "$out"
live="$out/live-$environment.json"
prepared="$out/prepared"
args=(probe --env "$environment" --branch "$branch" --remote "$remote")
# A re-run of the step prepares again from nothing.
rm -rf "$prepared"
if [ "$mode" = probe ] && [ "$split" = true ]; then
  args+=(--prepare "$prepared")
else
  prepared=""
fi
[ "$drift" = false ] || args+=(--drift)
[ -z "${INPUT_NOW:-}" ] || args+=(--now "$INPUT_NOW")

relmap_deploy "$live" "${args[@]}"
relmap_said probe
case "$relmap_status" in
  0) ;;
  2) fail "relmap deploy probe refused its arguments (exit 2): $(grep -m1 . "$work/relmap.err" || echo "no message")" ;;
  3) fail "relmap deploy probe could not probe $environment (exit 3): $(grep -m1 'error' "$work/relmap.err" || echo "see its output above"). No verdict without a probe: check the observe identity's access to the deployment" ;;
  *) fail "relmap deploy probe exited $relmap_status" ;;
esac
doc_check "$live" "$PROBE_SCHEMA"
[ "$(jq -r .environment "$live")" = "$environment" ] ||
  fail "relmap deploy probe answered for the environment $(jq -r .environment "$live"), not $environment"
if [ -n "$prepared" ]; then
  # The apply job applies these files; one relmap says it saved and did
  # not would fail there, after the reviewer's approval.
  while IFS= read -r path; do
    [ -f "$prepared/$path" ] ||
      fail "relmap deploy probe says it saved the plan $path, and $prepared/$path is not there"
  done < <(jq -r '.deployments[] | .prepared // empty | .path' "$live")
fi

complete="$(jq '[.deployments[] | .live.state == "live" and .live.build == .build and .live.drift != true] | all' "$live")"
missing="$(jq -c '[.deployments[] | select(.live.state != "live" or .live.build != .build) | .id]' "$live")"
drifted="$(jq -c '[.deployments[] | select(.live.drift == true) | .id]' "$live")"

out live "$live"
out out "$out"
out prepared "$prepared"
out complete "$complete"
out missing "$missing"
out drifted "$drifted"

{
  echo "### relmap deploy probe of $environment at \`$(jq -r .head "$live")\`"
  echo
  echo "| Deployment | Live | Target | Saved plan |"
  echo "| --- | --- | --- | --- |"
  jq -r '.deployments[] | "| `\(.id)` | \(if .live.state == "live" then "\(.live.version) since \(.live.since // "an unknown time")" else .live.state end)"
    + "\(if .live.drift == true then ", drifted" else "" end) | \(.version) | \(if .prepared then "`\(.prepared.path)`" else "" end) |"' "$live"
  # The plan form's stdout of each saved plan (the tool's own account
  # of what applying it changes), where relmap keeps it beside the plan.
  if [ -n "$prepared" ]; then
    while IFS= read -r path; do
      text="$prepared/$(dirname "$path")/plan.txt"
      [ -s "$text" ] || continue
      echo
      echo "<details><summary>The saved plan <code>$path</code></summary>"
      echo
      echo '```text'
      cat "$text"
      echo '```'
      echo
      echo "</details>"
    done < <(jq -r '.deployments[] | .prepared // empty | .path' "$live")
  fi
  if [ -s "$work/relmap.err" ]; then
    echo
    echo "<details><summary>What relmap printed while probing</summary>"
    echo
    echo '```text'
    cat "$work/relmap.err"
    echo '```'
    echo
    echo "</details>"
  fi
} >>"${GITHUB_STEP_SUMMARY:-/dev/null}"

if [ "$mode" = verify ]; then
  say "$environment complete: $complete; missing: $missing; drifted: $drifted"
else
  say "probed $(jq '.deployments | length' "$live") deployment(s) of $environment${prepared:+; saved plans under $prepared}"
fi
