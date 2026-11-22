#!/usr/bin/env bash
# The deploy actions end to end, against the real relmap: builds a
# scratch repository from e2e/repo/ (one line, api, released to GitHub
# and deployed to staging and production of a fake cloud that is a
# directory), with a bare origin holding the releases' annotated tags
# in release-mint's grammar and the fake gh of ../release-lib/fakes as
# GitHub, then drives deploy-plan, deploy-probe and deploy-apply as the
# template workflow (examples/deploy.yml) runs them, one run per step:
#
#   1. first deploy: staging gets the newest release, 0.2.0 (releases
#      converge; 0.1.0 is never deployed); production waits for staging
#   2. ten minutes on: production waits for its 30-minute soak
#   3. past the soak, a dispatch of production alone: staging is probed
#      as the source it promotes from (observe only, no plan saved), and
#      production deploys, behind its required reviewer
#   4. a re-run: nothing to apply, every environment complete
#   5. 0.2.0 yanked: staging rolls back to 0.1.0; a commit lands on
#      main while production waits for its reviewer, so production's
#      apply refuses the plan of the older head and applies nothing
#   6. the run of the newer head: production rolls back to 0.1.0
#
# With real OpenTofu, step 1 also holds the stack's stamp to the time of
# the apply, not of the plan the probe job saved, and step 2 runs the
# drift form: a plan of what is live changes nothing.
#
#   RELMAP_BIN=/path/to/relmap .github/actions/deploy-lib/e2e.sh
#
# RELMAP_BIN must be a relmap with the deploy verb; without one the
# script fails, as it verifies nothing. e2e-tofu.sh runs steps 1-3 with
# real OpenTofu (RELMAP_E2E_VARIANT=tofu). KEEP_WORK=1 keeps the scratch
# directory.
#
# Prints one line per check and exits nonzero when one fails.
#
# The conditions handed to check are single-quoted, expanded when it
# evals them.
# shellcheck disable=SC2016
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
actions="$(cd "$here/.." && pwd)"
variant="${RELMAP_E2E_VARIANT:-fake}"
case "$variant" in fake | tofu) ;; *) echo "e2e: RELMAP_E2E_VARIANT is '$variant', not fake or tofu" >&2; exit 2 ;; esac

[ -n "${RELMAP_BIN:-}" ] && [ -x "$RELMAP_BIN" ] || {
  echo "e2e: RELMAP_BIN names no executable relmap: give the relmap to test, e.g. RELMAP_BIN=\"\$(command -v relmap)\"" >&2
  exit 1
}
"$RELMAP_BIN" deploy --help >/dev/null 2>&1 || {
  echo "e2e: $RELMAP_BIN has no deploy verb ($("$RELMAP_BIN" --version 2>&1 || true)): nothing was verified" >&2
  exit 1
}
[ -x "$actions/release-lib/fakes/gh" ] || { echo "e2e: the fake gh is not executable" >&2; exit 2; }

work="$(mktemp -d)"
trap '[ -n "${KEEP_WORK:-}" ] && echo "kept $work" >&2 || rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/files" "$work/cloud" "$work/state"
ln -s "$RELMAP_BIN" "$work/bin/relmap"
ln -s "$actions/release-lib/fakes/gh" "$work/bin/gh"
export PATH="$work/bin:$PATH"
export GITHUB_REPOSITORY=tern-dev/tern GITHUB_REF_NAME=main
export FAKE_GH_STATE="$work/gh" FAKE_GH_LOG="$work/gh.log"
export FAKE_CLOUD="$work/cloud"
export RUNNER_TEMP="$work/runner"
mkdir -p "$FAKE_GH_STATE" "$RUNNER_TEMP"
echo '[]' >"$FAKE_GH_STATE/releases.json"
# production is approved by a reviewer (approval=environment, the
# default of its promote); staging deploys on merge.
jq -n '{"tern-dev/tern/production": {name: "production",
  protection_rules: [{type: "required_reviewers", reviewers: [{type: "User", reviewer: {login: "reviewer"}}]}]}}' \
  >"$FAKE_GH_STATE/environments.json"

repo="$work/repo"
g() { git -C "$repo" -c user.name=e2e -c user.email=e2e@relmap.invalid "$@"; }

# ---- the scratch repository ----------------------------------------------

cp -R "$here/e2e/repo" "$repo"
if [ "$variant" = tofu ]; then
  rm -rf "$repo/cloud"
  cp -R "$here/e2e/tofu/." "$repo/"
  sed "s|@STATE@|$work/state|" "$repo/map/deploy.kdl" >"$work/deploy.kdl" && mv "$work/deploy.kdl" "$repo/map/deploy.kdl"
fi
# The api's manifest, written here so that the relmap repository's own
# map sees no node package in e2e/repo.
mkdir -p "$repo/services/api"
jq -n '{name: "tern-api", version: "0.0.0", private: true}' >"$repo/services/api/package.json"
git init -q --bare -b main "$work/origin.git"
git -C "$repo" init -q -b main
g remote add origin "$work/origin.git"

# release VERSION CHANGE SUMMARY: a commit of the api, the change record
# naming it, the release record, the version file relmap writes, the
# seal; then the release's annotated tag at its release commit, pushed,
# and its bundle as an asset of a published GitHub release.
release() {
  local v="$1" change="$2" summary="$3" commit day file decision tag_message build_commit sha
  echo "export const version = \"$v\";" >"$repo/services/api/index.js"
  g add -A
  g commit -q -m "feat(api): $summary"
  commit="$(git -C "$repo" rev-parse HEAD)"
  day="$(TZ=UTC git -C "$repo" log -1 --format=%cd --date=format-local:%Y/%m/%d)"
  mkdir -p "$repo/changelog/changes/$day" "$repo/changelog/releases/$day"
  printf 'change %s {\n    summary "%s"\n    category added\n    impact public\n    touches "services/api"\n    commit "%s"\n}\n' \
    "$change" "$summary" "$commit" >"$repo/changelog/changes/$day/$change.kdl"
  file="$repo/changelog/releases/$day/api-$v.kdl"
  printf 'release api version="%s" channel=stable {\n    summary "api %s"\n    paragraph "The api gains what %s says."\n    includes %s\n    section added {\n        item "%s" covers=%s\n    }\n}\n' \
    "$v" "$v" "$change" "$change" "$summary" "$change" >"$file"
  (cd "$repo" && relmap map >/dev/null)
  g add -A
  g commit -q -m "changelog: release api $v"
  sed "s|^}\$|    sealed at=\"$(git -C "$repo" rev-parse HEAD)\"\\
}|" "$file" >"$work/sealed" && mv "$work/sealed" "$file"
  g commit -q -a -m "changelog: seal api $v"
  g push -q origin main 2>/dev/null
  decision="$(cd "$repo" && relmap decide --branch main --json |
    jq -c --arg v "$v" '.decisions[] | select(.line == "api" and .version == $v)')"
  [ "$(jq -r .decision <<<"$decision")" = release ] || {
    echo "e2e: decide does not release api $v: $decision" >&2
    exit 1
  }
  tag_message="$(jq -r .tag_message <<<"$decision")"
  build_commit="$(jq -r .build_commit <<<"$decision")"
  echo "bundle $v" >"$work/files/api-bundle-$v.js"
  sha="$({ sha256sum "$work/files/api-bundle-$v.js" 2>/dev/null || shasum -a 256 "$work/files/api-bundle-$v.js"; } | cut -d' ' -f1)"
  printf '%s\n\n%s  %s\n' "$tag_message" "$sha" "api-bundle-$v.js" >"$work/message"
  g tag -a --cleanup=verbatim -F "$work/message" "api-v$v" "$build_commit"
  g push -q origin "refs/tags/api-v$v" 2>/dev/null
  release_id=$((release_id + 2))
  jq --arg v "$v" --arg c "$build_commit" --arg d "sha256:$sha" --argjson id "$release_id" \
    '. + [{id: $id, tag_name: "api-v\($v)", draft: false, target_commitish: $c,
           assets: [{id: ($id + 1), name: "api-bundle-\($v).js", state: "uploaded", digest: $d}]}]' \
    "$FAKE_GH_STATE/releases.json" >"$work/r" && mv "$work/r" "$FAKE_GH_STATE/releases.json"
}

# The first release's commit holds the whole tree, so its change
# record covers every commit.
release_id=100
release 0.1.0 add-api "Add the api"
release 0.2.0 serve-batches "Serve batches"

# ---- one run of the template workflow -------------------------------------

failures=0
check() {
  local name="$1"
  shift
  if "$@"; then
    echo "$name: ok"
  else
    echo "$name: FAIL"
    failures=$((failures + 1))
    [ ! -s "$run/stderr" ] || sed 's/^/  | /' "$run/stderr"
  fi
}

# step NAME SCRIPT OUT VAR=VALUE...: runs one action script in the
# scratch checkout with its inputs, its outputs in $run/NAME.out.
step() {
  local name="$1" script="$2"
  shift 2
  : >"$run/$name.out"
  if ! (cd "$repo" && env GITHUB_OUTPUT="$run/$name.out" GITHUB_STEP_SUMMARY="$run/summary.md" "$@" \
    "$actions/$script") 2>>"$run/stderr"; then
    echo "e2e: $name failed" >>"$run/stderr"
    return 1
  fi
}
output() {
  awk -v k="$2" 'index($0, k "=") == 1 { print substr($0, length(k) + 2) }' "$run/$1.out"
}

# flow N NOW: the template's jobs at the time NOW: plan (desired), a
# probe per environment, decide, and an apply per environment to apply,
# in order, each with the documents of the jobs before it. With
# dispatch=ENV, the workflow_dispatch of that environment alone: the
# environments it promotes from are probed in mode verify, as the
# template probes a source.
flow() {
  local env mode env_drift
  local only=()
  run="$work/run-$1"
  now="$2"
  export FAKE_CLOUD_NOW="$now"
  mkdir -p "$run/evidence"
  : >"$run/stderr"
  : >"$FAKE_CLOUD/calls"
  [ -z "${dispatch:-}" ] || only=(INPUT_ENVIRONMENT="$dispatch")
  step desired deploy-plan/plan.sh INPUT_STAGE=desired INPUT_OUT="$run/desired" INPUT_NOW="$now" \
    ${only[@]+"${only[@]}"} || return 1
  for env in $(output desired environments | jq -r '.[].name'); do
    mode=probe
    env_drift="${drift:-false}"
    if [ "$(output desired environments | jq -r --arg e "$env" '.[] | select(.name == $e) | .source')" = true ]; then
      mode=verify
      env_drift=false
    fi
    step "probe-$env" deploy-probe/probe.sh INPUT_ENVIRONMENT="$env" INPUT_OUT="$run/probe-$env" INPUT_NOW="$now" \
      INPUT_MODE="$mode" INPUT_DRIFT="$env_drift" || return 1
    cp -R "$run/probe-$env/." "$run/evidence/"
  done
  step decide deploy-plan/plan.sh INPUT_STAGE=decide INPUT_LIVE="$run/evidence" INPUT_OUT="$run/plan" INPUT_NOW="$now" \
    INPUT_ENVIRONMENTS="$(output desired environments)" ${only[@]+"${only[@]}"} || return 1
  # The saved plans are a moment older than the applies, as the
  # approval makes them.
  [ "$variant" = fake ] || sleep 2
  # Read by step 1's check, in the condition it evals.
  # shellcheck disable=SC2034
  apply_started="$(date -u +%s)"
  for env in $(output decide apply-environments | jq -r '.[].name'); do
    [ "${lands_before:-}" != "$env" ] || land
    step "apply-$env" deploy-apply/apply.sh INPUT_PLAN="$run/plan/plan.json" INPUT_ENVIRONMENT="$env" \
      INPUT_PREPARED="$run/evidence/prepared" INPUT_EVIDENCE="$run/evidence" INPUT_OUT="$run/result-$env" \
      INPUT_NOW="$now" || return 1
    cp "$run/result-$env/result-$env.json" "$run/evidence/"
  done
}
# The plan's state of the deployment to ENV, and its direction.
planned() { jq -r --arg e "$1" '.deployments[] | select(.environment.name == $e) | "\(.state) \(.direction // "-") \(.reason // "-")"' "$run/plan/plan.json"; }
applied() { output decide apply-environments | jq -r '[.[].name] | join(" ")'; }
# The version live in ENV after the run: its result's, else its probe's.
live_in() {
  if [ -f "$run/result-$1/result-$1.json" ]; then
    jq -r '.deployments[0].live.version // "none"' "$run/result-$1/result-$1.json"
  else
    jq -r '.deployments[0].live.version // "none"' "$run/evidence/live-$1.json"
  fi
}
applies_run() { grep -c '^apply ' "$FAKE_CLOUD/calls" || true; }
# A commit pushed to main from another clone, as a merge lands while a
# protected job waits: the checkout keeps the plan's head.
land() {
  rm -rf "$work/other"
  git clone -q -b main "$work/origin.git" "$work/other"
  echo "// A note." >>"$work/other/changelog/config.kdl"
  git -C "$work/other" -c user.name=e2e -c user.email=e2e@relmap.invalid commit -q -a -m "changelog: a note"
  git -C "$work/other" push -q origin HEAD:main 2>/dev/null
}
# Seconds since the epoch of an RFC 3339 time in UTC (GNU, then BSD).
epoch() { date -u -d "$1" +%s 2>/dev/null || date -u -j -f %Y-%m-%dT%H:%M:%SZ "$1" +%s; }

# The clock: now, and N minutes on (GNU date, then BSD date).
t0="$(date -u +%s)"
at() {
  local t=$((t0 + $1 * 60))
  date -u -d "@$t" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || date -u -r "$t" +%Y-%m-%dT%H:%M:%SZ
}
T0="$(at 0)"

check "1. the first run plans and probes" flow 1 "$T0"
check "1. only staging applies" eval '[ "$(applied)" = staging ]'
check "1. staging deploys forward to the newest release, 0.2.0" eval \
  '[ "$(planned staging)" = "deploy forward -" ] && [ "$(live_in staging)" = 0.2.0 ]'
check "1. production waits for staging" eval '[ "$(planned production)" = "waiting forward promotion" ] && [ "$(live_in production)" = none ]'
check "1. the bundle's GitHub release asset is checked before applying" eval 'grep -q "^GET repos/tern-dev/tern/releases" "$FAKE_GH_LOG"'
if [ "$variant" = fake ]; then
  check "1. the probe's summary shows the saved plan's text" eval 'grep -q "^plan: api-bundle@api-run/staging nothing to 0.2.0$" "$run/summary.md"'
else
  check "1. the stamp's since is the time of the apply, not of the saved plan" eval \
    '[ "$(epoch "$(jq -r ".deployments[0].live.since" "$run/result-staging/result-staging.json")")" -ge "$apply_started" ]'
fi
check "1. the saved plan's text is not left in the probe's directory" eval '[ -z "$(find "$run/evidence/prepared" -name plan.txt)" ]'

drift=true check "2. ten minutes on, with the drift form" flow 2 "$(at 10)"
check "2. production waits for its soak, nothing applies" eval \
  '[ "$(planned production)" = "waiting forward soak" ] && [ "$(applied)" = "" ]'
check "2. what is live in staging has not drifted" eval '[ "$(output probe-staging drifted)" = "[]" ]'

: >"$FAKE_GH_LOG"
dispatch=production check "3. past the soak, a dispatch of production alone" flow 3 "$(at 31)"
check "3. staging is probed as the source production promotes from, observe only" eval \
  '[ "$(output desired environments | jq -c "[.[] | [.name, .source]]")" = "[[\"staging\",true],[\"production\",false]]" ] &&
   [ "$(output probe-staging prepared)" = "" ] && [ "$(jq -c "[.environments[] | [.name, .apply]]" "$run/plan/plan.json")" = "[[\"staging\",false],[\"production\",true]]" ]'
check "3. production deploys 0.2.0 after its reviewer's environment is checked" eval \
  '[ "$(applied)" = production ] && [ "$(live_in production)" = 0.2.0 ] && grep -q "^GET repos/tern-dev/tern/environments/production$" "$FAKE_GH_LOG"'

if [ "$variant" = fake ]; then
  check "4. a re-run" flow 4 "$(at 40)"
  check "4. nothing to apply, no apply form runs" eval '[ "$(applied)" = "" ] && [ "$(applies_run)" = 0 ]'
  for env in staging production; do
    check "4. $env verifies complete" step "verify-$env" deploy-probe/probe.sh INPUT_ENVIRONMENT="$env" INPUT_MODE=verify \
      INPUT_OUT="$run/verify-$env" INPUT_NOW="$(at 40)"
    check "4. $env is complete" eval '[ "$(output verify-'"$env"' complete)" = true ]'
  done

  file="$(ls "$repo"/changelog/releases/*/*/*/api-0.2.0.kdl)"
  sed 's|^}$|    yanked reason="batches corrupt exports; back to 0.1.0"\
}|' "$file" >"$work/yanked" && mv "$work/yanked" "$file"
  g commit -q -a -m "changelog: yank api 0.2.0"
  g push -q origin main 2>/dev/null
  check "5. after the yank, a commit lands before production's apply" eval 'lands_before=production; ! flow 5 "$(at 50)"'
  check "5. both roll back in the plan, staging first, and staging does" eval \
    '[ "$(applied)" = "staging production" ] && [ "$(planned staging)" = "deploy back -" ] && [ "$(planned production)" = "deploy back -" ] &&
     [ "$(live_in staging)" = 0.1.0 ]'
  check "5. production's apply refuses the plan of the older head, and applies nothing" eval \
    'grep -q "error\[RELMAP-DEP020\]: .* and main on origin is at .*: a newer run plans again; nothing was applied" "$run/stderr" && [ "$(live_in production)" = 0.2.0 ] &&
     ! grep -q "^apply api-bundle@api-run/production " "$FAKE_CLOUD/calls"'
  lands_before=""
  g pull -q --ff-only origin main
  check "6. the run of the newer head" flow 6 "$(at 55)"
  check "6. production rolls back to 0.1.0" eval \
    '[ "$(applied)" = production ] && [ "$(planned production)" = "deploy back -" ] && [ "$(live_in production)" = 0.1.0 ]'
fi

if [ "$failures" -gt 0 ]; then
  echo "e2e ($variant): $failures check(s) failed"
  exit 1
fi
echo "e2e ($variant): every step passed"
