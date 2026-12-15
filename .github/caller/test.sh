#!/usr/bin/env bash
# Holds the caller file a repository copies (relmap.yml beside this
# script) to the reusable workflow it calls (.github/workflows/relmap.yml), so
# the two never drift apart: what the caller names, passes, shows and
# grants against what the workflow takes and asks for. Then it breaks
# a copy of the caller in each of those ways and checks each is caught.
# With actionlint at hand (on PATH, ACTIONLINT, or relmap's store), it
# also lints the pair, the call made local so actionlint checks the
# inputs' names and types too. Needs jq and ruby or python3 with PyYAML;
# talks to nothing.
#
#   .github/caller/test.sh
#
# Prints one line per case and exits nonzero when one fails.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
caller="$here/relmap.yml"
workflow="$root/.github/workflows/relmap.yml"
# The ref callers name: the moving tag of the newest release (README.md
# beside the workflow says why).
uses="ludvigalden/relmap/.github/workflows/relmap.yml@v0"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# yaml_json FILE: the YAML document as JSON. YAML 1.1 readers take the
# key `on` for true; the checks read either.
yaml_json() {
  if command -v ruby >/dev/null; then
    ruby -ryaml -rjson -e 'puts JSON.generate(YAML.safe_load(File.read(ARGV[0])))' "$1"
  elif python3 -c 'import yaml' 2>/dev/null; then
    python3 -I -c 'import json, sys, yaml; print(json.dumps(yaml.safe_load(open(sys.argv[1]))))' "$1"
  else
    echo "test.sh: needs ruby, or python3 with PyYAML, to read YAML" >&2
    exit 2
  fi
}

# The overrides the caller shows commented out under `with:`, as
# `name<TAB>value` lines: `# name: value` lines indented like the keys.
shown() {
  awk '
    /^    with:$/ { on = 1; next }
    on && /^ {0,5}[^ ]/ { on = 0 }
    on && match($0, /^      # [a-z][a-z0-9-]*: /) {
      line = substr($0, 9); i = index(line, ": ")
      print substr(line, 1, i - 1) "\t" substr(line, i + 2)
    }' "$1"
}

# A level's rank: none < read < write.
JQ_LEVELS='def rank: {"none": 0, "read": 1, "write": 2}[.] // 0;'

# problems CALLER: one line per way CALLER and the workflow disagree.
problems() {
  local file="$1" c w name value
  c="$(yaml_json "$file")"
  w="$(yaml_json "$workflow")"
  jq -r --arg uses "$uses" -n --argjson c "$c" --argjson w "$w" "$JQ_LEVELS"'
    ($c.on // $c["true"]) as $con
    | ($w.on // $w["true"]).workflow_call as $call
    | ($c.jobs | to_entries) as $jobs
    | $jobs[0].value as $job
    | (if ($jobs | length) != 1 then "the caller has \($jobs | length) jobs, not the one call" else empty end),
      (if $job.uses != $uses then "the call names \($job.uses), not \($uses)" else empty end),
      (if $job.secrets != "inherit" then "the call does not pass secrets: inherit" else empty end),
      (if ($con | has("push") and has("workflow_dispatch")) | not then "the caller does not run on push and by hand" else empty end),
      (($job.with // {}) | keys[] | . as $k | select(($call.inputs // {}) | has($k) | not)
        | "the call passes \(.), which the workflow does not take"),
      ($call.inputs // {} | to_entries[] | select(.value.required == true) | .key
        | . as $k | select(($job.with // {}) | has($k) | not) | "the call does not pass the required \(.)"),
      (if ($job.with // {})["app-id"] != "${{ vars.RELMAP_APP_ID }}" then "app-id is not the RELMAP_APP_ID variable" else empty end),
      # What the jobs ask for, all of it granted to the call, and no more.
      # cleanup asks for nothing, so that a caller granting less still
      # runs, and deletes the release files with the call'"'"'s actions: write.
      ([$w.jobs[] | .permissions // {} | to_entries[]]
        + (if $w.jobs.cleanup != null and $w.jobs.cleanup.permissions == null then [{key: "actions", value: "write"}] else [] end)
        | group_by(.key)
        | map({key: .[0].key, value: (map(.value) | max_by(rank))}) | from_entries) as $need
      | ($job.permissions // {}) as $grant
      | (($need | to_entries[] | select(($grant[.key] // "none" | rank) < (.value | rank))
          | "the call grants \(.key): \($grant[.key] // "none"), and a job asks for \(.value)"),
        ($grant | to_entries[] | select(($need[.key] // "none" | rank) < (.value | rank))
          | "the call grants \(.key): \(.value), more than any job asks for")),
      (if $c.permissions != {} then "the caller grants permissions beyond its one job" else empty end),
      (if $w.permissions != {} then "the workflow grants permissions beyond its jobs" else empty end),
      # The caller holds the run to one per ref; the workflow sets none
      # of its own, which would cancel or deadlock the caller run.
      (if $c.concurrency.group != "${{ github.workflow }}-${{ github.ref }}" then "the caller sets no concurrency group per workflow and ref" else empty end),
      (if $c.concurrency["cancel-in-progress"] != false then "the caller cancels a run that may be publishing" else empty end),
      (if $w.concurrency != null or any($w.jobs[]; .concurrency != null) then "the workflow sets a concurrency of its own" else empty end)
  '
  # Every input is passed or shown, and a shown one with its default.
  shown "$file" >"$work/shown"
  jq -r -n --argjson c "$c" --argjson w "$w" '
    ($w.on // $w["true"]).workflow_call.inputs | keys[]
    | . as $k | select(($c.jobs | to_entries[0].value.with // {}) | has($k) | not)' |
    while IFS= read -r name; do
      grep -q "^$name	" "$work/shown" || echo "the caller neither passes nor shows the input $name"
    done
  while IFS="$(printf '\t')" read -r name value; do
    if ! jq -e -n --argjson w "$w" --arg n "$name" '($w.on // $w["true"]).workflow_call.inputs | has($n)' >/dev/null; then
      echo "the caller shows $name, which the workflow does not take"
      continue
    fi
    printf 'v: %s\n' "$value" >"$work/value.yml"
    if ! jq -e -n --argjson w "$w" --arg n "$name" --argjson v "$(yaml_json "$work/value.yml")" \
      '(($w.on // $w["true"]).workflow_call.inputs[$n].default | tostring) == ($v.v | tostring)' >/dev/null; then
      echo "the caller shows $name: $value, not its default"
    fi
  done <"$work/shown"
  # No placeholder to fill in: a {{...}} that is no ${{ }} expression of
  # GitHub's. The file is copied as it is.
  { grep -o '\(^\|[^$]\){{[^}]*}}' "$file" || true; } | sed 's/^[^{]//' | LC_ALL=C sort -u |
    awk '{ print "the caller holds the placeholder " $1 ", which nothing fills in" }'
}

report() {
  local name="$1" verdict="$2"
  echo "$name: $verdict"
  [ "$verdict" = ok ] || failures=$((failures + 1))
}

problems "$caller" >"$work/found"
if [ -s "$work/found" ]; then
  report "the caller and the workflow agree" FAIL
  sed 's/^/  | /' "$work/found"
else
  report "the caller and the workflow agree" ok
fi

# broken NAME PATTERN SED: a copy of the caller edited by SED must be
# found to disagree, with a line matching PATTERN.
broken() {
  local name="$1" pattern="$2"
  sed "$3" "$caller" >"$work/broken.yml"
  if cmp -s "$caller" "$work/broken.yml"; then
    report "caught: $name" "FAIL (the edit changed nothing)"
  else
    problems "$work/broken.yml" >"$work/broken.found"
    if grep -q -- "$pattern" "$work/broken.found"; then
      report "caught: $name" ok
    else
      report "caught: $name" "FAIL (no line matches: $pattern)"
      sed 's/^/  | /' "$work/broken.found"
    fi
  fi
}
broken "another ref" "not $uses" 's|relmap.yml@v0|relmap.yml@v9|'
broken "an input the workflow does not take" "passes retries" 's|^      app-id: .*|&\n      retries: "3"|'
broken "an override shown with another default" "shows releases: true, not its default" 's|^      # releases: auto|      # releases: true|'
broken "an override shown that the workflow does not take" "shows colour" 's|^      # releases: auto|&\n      # colour: "on"|'
broken "an input neither passed nor shown" "neither passes nor shows the input runs-on" '/^      # runs-on: /d'
broken "a permission a job needs" "grants id-token: none, and a job asks for write" '/^      id-token: write/d'
broken "a permission no job needs" "grants pages: write, more than any job" 's|^      contents: write.*|&\n      pages: write|'
broken "a read where a job writes" "grants contents: read, and a job asks for write" 's|^      contents: write|      contents: read|'
broken "no secrets: inherit" "secrets: inherit" '/^    secrets: inherit/d'
broken "app-id written in" "is not the RELMAP_APP_ID variable" 's|^      app-id: .*|      app-id: "12345"|'
broken "a placeholder" "placeholder {{repo}}" 's|^      # version: ""|      # version: "{{repo}}"|'
broken "no concurrency" "no concurrency group" '/^concurrency:/,/^  cancel-in-progress:/d'
broken "a publish cancelled" "cancels a run that may be publishing" 's|^  cancel-in-progress: .*|  cancel-in-progress: true|'
broken "no run by hand" "on push and by hand" '/^  workflow_dispatch:/d'

# actionlint over the pair, the call made local (./.github/workflows)
# so that actionlint holds its inputs to the workflow's.
actionlint="${ACTIONLINT:-$(command -v actionlint || true)}"
if [ -z "$actionlint" ] && command -v relmap >/dev/null; then
  actionlint="$(cd "$root" && relmap tools path core.actionlint 2>/dev/null | sed -n 's/.* path //p' || true)"
fi
if [ -n "$actionlint" ]; then
  mkdir -p "$work/lint/.github/workflows"
  git -C "$work/lint" init -q
  cp "$root/.github/actionlint.yaml" "$work/lint/.github/"
  cp "$workflow" "$work/lint/.github/workflows/relmap.yml"
  sed -e "s|uses: $uses|uses: ./.github/workflows/relmap.yml|" \
    "$caller" >"$work/lint/.github/workflows/caller.yml"
  if (cd "$work/lint" && "$actionlint" -no-color .github/workflows/caller.yml .github/workflows/relmap.yml) >"$work/lint.out" 2>&1; then
    report "actionlint passes the caller and the workflow" ok
  else
    report "actionlint passes the caller and the workflow" FAIL
    sed 's/^/  | /' "$work/lint.out"
  fi
  elided=""
else
  elided="actionlint (none on PATH, no ACTIONLINT, no relmap to install it)"
fi

if [ "$failures" -gt 0 ]; then
  echo "$failures case(s) failed"
  exit 1
fi
echo "every case passed${elided:+; not run: $elided}"
