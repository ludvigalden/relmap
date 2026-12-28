#!/usr/bin/env bash
# Sums what the main-build workflow really cost: every job of every run,
# rounded up to whole minutes, as runners are billed.
#
#   minutes.sh DAYS OWNER/REPO[:FILE]...
#
# FILE is the workflow's file, main-build.yml by default. A repository
# that has none counts nothing. PRICE is another price of a minute in USD
# (0.002). gh, signed in, and jq on PATH.
set -euo pipefail
shopt -s inherit_errexit

days="${1:?usage: minutes.sh DAYS OWNER/REPO[:FILE]...}"
shift
since="$(jq -nr --argjson d "$days" 'now - $d * 86400 | todate')"
total=0
printf '%-28s %6s %6s %8s %8s\n' repository builds jobs minutes USD
row() { awk -v r="$1" -v b="$2" -v j="$3" -v m="$4" -v p="${PRICE:-0.002}" 'BEGIN {printf "%-28s %6s %6s %8d %8.2f\n", r, b, j, m, m * p}'; }
for arg; do
  repo="${arg%%:*}" file=main-build.yml
  [ "$repo" = "$arg" ] || file="${arg#*:}"
  runs="" page=1
  if ! known="$(gh api "repos/$repo/actions/workflows/$file" --jq .id 2>&1)"; then
    [[ "$known" == *"HTTP 404"* ]] || { echo "$repo: $known" >&2 && exit 1; }
    row "$repo has no $file" 0 0 0
    continue
  fi
  while :; do
    ids="$(gh api "repos/$repo/actions/workflows/$file/runs?created=%3E%3D$since&per_page=100&page=$page" --jq '.workflow_runs[].id')"
    [ -n "$ids" ] || break
    runs="$runs $ids" page=$((page + 1))
  done
  # A job that got no runner (skipped, or dropped while it waited) is free.
  jobs="$(for id in $runs; do
    gh api "repos/$repo/actions/runs/$id/jobs?filter=all&per_page=100" --jq '[.jobs[]
      | select((.runner_name // "") != "" and .started_at and .completed_at and .conclusion != "skipped")]
      # A second attempt lists the jobs it kept from the first again.
      | unique_by([.name, .runner_name, .started_at])[]
      | [.run_id, ((.completed_at | fromdate) - (.started_at | fromdate) | if . < 1 then 1 else . / 60 | ceil end)] | @tsv' || exit 1
  done)"
  read -r builds count minutes < <(awk 'NF {if (!seen[$1]++) b++; j++; m += $2} END {print b + 0, j + 0, m + 0}' <<<"$jobs")
  row "$repo" "$builds" "$count" "$minutes"
  total=$((total + minutes))
done
row "all, in $days day(s)" "" "" "$total"
