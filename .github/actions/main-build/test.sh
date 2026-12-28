#!/usr/bin/env bash
# Runs publish.sh against release-lib's fake GitHub: a first build,
# merges in a row, runs that end out of order, a run cut off after each
# of its calls, what a reader sees between any two calls, failed builds,
# and the clean-up. Then build.sh over a small repository with a fake
# relmap: what it packs, and what it refuses.
#
#   .github/actions/main-build/test.sh
#
# Prints one line per case and exits nonzero when one fails.
#
# The conditions handed to check are single-quoted, expanded when it
# evals them.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../release-lib/test-lib.sh
. "$here/../release-lib/test-lib.sh"
export RETRY_WAIT=0

# Commit N of main, oldest first; f is on a branch main was rewritten
# from. history N [M [GONE]]: main ends at N; the commits up to M follow
# it, where main was put back to N; GONE is one GitHub no longer knows.
c() { printf '%040d' "$1"; }
stray="$(printf 'f%.0s' $(seq 40))"
history() {
  jq -n --argjson n "$1" --argjson m "${2:-$1}" --arg gone "${3:-}" '
    def commits($a; $b): [range($a; $b + 1) | tostring | ("0" * (40 - length)) + .];
    {main: commits(1; $n), past: commits($n + 1; $m), gone: [$gone | select(. != "")]}' >"$FAKE_GH_STATE/history.json"
}
start() {
  fresh
  history 9
}

# built COMMIT [SALT]: the files of the build job, in $work/built.
built() {
  local file="tern-main-${1:28:12}-x86_64-unknown-linux-gnu.tar.gz"
  rm -rf "$work/built"
  mkdir -p "$work/built"
  echo "tern at $1 ${2:-}" >"$work/built/$file"
  jq -n --arg c "$1" --arg f "$file" --arg s "$(sha256sum "$work/built/$file" | cut -d' ' -f1)" \
    '{schema: 1, tool: "tern", commit: $c, version: "1.4.0+g\($c[28:])", release: "1.4.0", file: $f, sha256: $s}' >"$work/built/build.json"
}
pub() {
  local commit="$1"
  shift
  GITHUB_SHA="$commit" INPUT_TOOL=tern INPUT_BRANCH=main INPUT_RUN="https://github.test/runs/${commit:36}" \
    INPUT_DIR="$work/built" GH_TOKEN=x "$here/publish.sh" "$@"
}
publish() { built "$1" "${2:-}" && pub "$1" publish; }
quiet() { PATH="$work/bin:$PATH" "$@" >/dev/null 2>&1; }

releases="$FAKE_GH_STATE/releases.json"
names() { jq -r '[.[0].assets[].name] | sort | join(" ")' "$releases"; }
# content NAME: an asset's bytes, or a 404 (exit 1).
content() {
  local asset
  asset="$(jq -r --arg n "$1" '[.[0].assets[] | select(.name == $n and .state == "uploaded") | .id][0] // empty' "$releases")"
  [ -n "$asset" ] && cat "$FAKE_GH_STATE/assets/$asset"
}
current() { content main.json | jq -r .commit; }
archive() { echo "tern-main-${1:28:12}-x86_64-unknown-linux-gnu.tar.gz"; }
# readable: what a reader does: main.json, if there, names an archive
# that is there and matches its sum.
readable() {
  local file sum
  content main.json >"$work/read" || return 0
  file="$(jq -r .file "$work/read")" sum="$(jq -r .sha256 "$work/read")"
  [ "$(content "$file" | sha256sum | cut -d' ' -f1)" = "$sum" ]
}
settled() { readable && [ "$(current)" = "$1" ] && [ -z "$(content main-failed.json || true)" ]; }

tagged() { jq -r '.["refs/tags/main-build"].sha' "$FAKE_GH_STATE/refs.json"; }

# --- publishing

start
run "the first build" 0 "made the prerelease main-build" publish "$(c 1)"
check "is published" settled "$(c 1)"
first="$(tagged)"
export first
check "tagged at a commit of no history" eval 'jq -e ".parents == []" "$FAKE_GH_STATE/commit-$first" >/dev/null && ! grep -q "$first" "$FAKE_GH_STATE/history.json"'
check "with its archive and nothing else" eval '[ "$(names)" = "main.json $(archive "$(c 1)")" ]'
check "on a prerelease that is never the latest" eval 'jq -e ".[0] | .prerelease == true and .make_latest == \"false\" and (.draft | not)" "$releases" >/dev/null'
check "main.json says what the contract does" eval 'content main.json | jq -e "(keys == [\"commit\",\"file\",\"previous\",\"release\",\"run\",\"schema\",\"sha256\",\"time\",\"tool\",\"version\"]) and .previous == [] and .release == \"1.4.0\"" >/dev/null'

run "the second, a merge later" 0 "published" publish "$(c 2)"
check "is published" settled "$(c 2)"
check "the tag has not moved" eval '[ "$(tagged)" = "$first" ] && ! grep -q "git/refs" "$work/log"'
check "the first is one to go back to" eval '[ "$(content main.json | jq -r ".previous[0].commit")" = "$(c 1)" ]'
quiet publish "$(c 3)"
run "the fourth" 0 "deleted $(archive "$(c 1)")" publish "$(c 4)"
check "three builds are kept" eval '[ "$(names)" = "main.json $(archive "$(c 2)") $(archive "$(c 3)") $(archive "$(c 4)")" ]'
check "each named, newest first" eval '[ "$(content main.json | jq -r "[.commit, .previous[].commit] | join(\" \")")" = "$(c 4) $(c 3) $(c 2)" ]'
run "a run of an older commit that ends last" 0 "nothing to do" publish "$(c 3)" again
check "changes nothing" settled "$(c 4)"
check "not a file" eval '! grep -qE "^(POST|PATCH|DELETE)" "$work/log"'
run "the same commit again" 0 "nothing to do" publish "$(c 4)" again
check "changes nothing" eval '! grep -qE "^(POST|PATCH|DELETE)" "$work/log"'

run "a commit that is not on main, after main was rewritten" 0 "nothing to do" publish "$stray"
history 3 9
run "main put back to before the published commit" 0 "published" publish "$(c 3)" again
check "the commit on main counts" settled "$(c 3)"
check "and is not one to go back to besides" eval '[ "$(content main.json | jq -r "[.previous[].commit] | join(\" \")")" = "$(c 4) $(c 2)" ]'
start
quiet publish "$(c 4)"
history 3 9
run "a build that fails there" 0 "has no build" pub "$(c 3)" failed build
check "is recorded" eval '[ "$(content main-failed.json | jq -r .commit)" = "$(c 3)" ]'
start
quiet publish "$(c 3)"
history 3 9
run "a run of a commit main was put back from, started again" 0 "nothing to do" publish "$(c 5)"
check "does not bring it back" settled "$(c 3)"
start
jq --arg s "$stray" '.main = [$s]' "$FAKE_GH_STATE/history.json" >"$work/h" && mv "$work/h" "$FAKE_GH_STATE/history.json"
quiet publish "$stray"
history 9 9 "$stray"
run "a published commit GitHub no longer knows" 0 "published" publish "$(c 2)"
check "gives way to the one on main" settled "$(c 2)"
start
quiet publish "$(c 1)"
quiet publish "$(c 2)"
jq --arg f "$(archive "$(c 1)")" '.[0].assets |= map(select(.name != $f))' "$releases" >"$work/r" && mv "$work/r" "$releases"
run "an older build somebody deleted" 0 "published" publish "$(c 3)"
check "is not named" eval '[ "$(content main.json | jq -r "[.previous[].commit] | join(\" \")")" = "$(c 2)" ]'
jq --arg f "$(archive "$(c 3)")" '.[0].assets |= map(select(.name != $f))' "$releases" >"$work/r" && mv "$work/r" "$releases"
run "the current build deleted, and an older run again" 0 "nothing to do" publish "$(c 1)"
check "does not go back" eval '[ "$(current)" = "$(c 3)" ]'
run "the current build's run again" 0 "is gone or changed" publish "$(c 3)" again
check "is published again" settled "$(c 3)"
check "with the older one still named" eval '[ "$(content main.json | jq -r "[.previous[].commit] | join(\" \")")" = "$(c 2)" ]'
jq --arg f "$(archive "$(c 2)")" '.[0].assets |= map(if .name == $f then .digest = "sha256:0" else . end)' "$releases" >"$work/r" && mv "$work/r" "$releases"
quiet publish "$(c 4)"
check "an older build whose bytes changed is not named" eval '[ "$(content main.json | jq -r "[.previous[].commit] | join(\" \")")" = "$(c 3)" ]'
start
run "a first build of a commit that is not on main" 0 "nothing to do" publish "$stray"

start
quiet publish "$(c 1)"
jq '.[0].prerelease = false' "$releases" >"$work/r" && mv "$work/r" "$releases"
run "a prerelease somebody marked a release" 0 "marked main-build a prerelease again" publish "$(c 2)"
check "is one again" eval '[ "$(jq -r ".[0].prerelease" "$releases")" = true ]'

start
built "$(c 1)"
echo tampered >>"$work/built/$(archive "$(c 1)")"
run "an archive changed after its sum" 1 "is not the archive build.json describes" pub "$(c 1)" publish
built "$(c 1)"
run "a build of another commit" 1 "not of this run" pub "$(c 2)" publish

# --- cut off, and read meanwhile

# A gh that stops the run at its Nth writing call, before or after the
# call took effect, and looks at the prerelease as a reader does before
# every call.
cat >"$work/cut-gh" <<'CUT'
#!/usr/bin/env bash
set -euo pipefail
"$READER" || echo "torn at call: $*" >>"$TORN"
case " $* " in *" -X "*) ;; *) exec "$REAL_GH" "$@" ;; esac
n=$(($(cat "$COUNT") + 1))
echo "$n" >"$COUNT"
if [ "$n" = "$CUT_AT" ] && [ "$CUT_WHEN" = before ]; then kill -9 "$PPID"; exit 137; fi
status=0
"$REAL_GH" "$@" || status=$?
if [ "$n" = "$CUT_AT" ]; then kill -9 "$PPID"; exit 137; fi
exit "$status"
CUT
cat >"$work/reader" <<'READER'
#!/usr/bin/env bash
set -euo pipefail
[ -f "$FAKE_GH_STATE/releases.json" ] || exit 0
get() { jq -r --arg n "$1" '[(.[0].assets // [])[] | select(.name == $n) | .id][0] // empty' "$FAKE_GH_STATE/releases.json"; }
main="$(get main.json)"
[ -n "$main" ] || { echo missing >>"$MISSING"; exit 0; }
file="$(jq -r .file "$FAKE_GH_STATE/assets/$main")"
asset="$(get "$file")"
[ -n "$asset" ] && [ "$(sha256sum "$FAKE_GH_STATE/assets/$asset" | cut -d' ' -f1)" = "$(jq -r .sha256 "$FAKE_GH_STATE/assets/$main")" ]
READER
chmod +x "$work/cut-gh" "$work/reader"
mkdir -p "$work/cutbin"
cp -P "$work/bin"/* "$work/cutbin/"
rm "$work/cutbin/gh"
ln -s "$work/cut-gh" "$work/cutbin/gh"
export READER="$work/reader" TORN="$work/torn" MISSING="$work/missing" COUNT="$work/count" REAL_GH="$fakes/gh"

# sever AT WHEN COMMIT: publishes COMMIT, cut off at writing call AT.
sever() {
  echo 0 >"$COUNT"
  built "$3"
  (CUT_AT="$1" CUT_WHEN="$2" PATH="$work/cutbin:$PATH" pub "$3" publish) >/dev/null 2>&1
}
: >"$TORN"
broken="" calls=0
for when in before after; do
  for at in $(seq 1 12); do
    start
    for n in 1 2 3; do quiet publish "$(c "$n")"; done
    : >"$MISSING"
    sever "$at" "$when" "$(c 4)" && { calls="$at"; break; }
    readable || broken="$broken $when-$at:torn"
    # The next run, of a later merge, leaves nothing of the broken one.
    quiet publish "$(c 5)" || broken="$broken $when-$at:next-run-fails"
    settled "$(c 5)" || broken="$broken $when-$at:not-published"
    [ "$(names | wc -w)" = 4 ] || broken="$broken $when-$at:$(names | tr ' ' ,)"
  done
done
verdict=ok
[ -z "$broken" ] && [ "$calls" -gt 4 ] || verdict="FAIL ($calls calls;$broken)"
report "a run cut off before and after each of its writing calls, then the next merge"
verdict=ok
[ ! -s "$TORN" ] || verdict="FAIL ($(sort -u "$TORN" | head -n 3 | tr '\n' ';'))"
report "a reader between any two calls finds a whole build or no main.json"
verdict=ok
[ "$(wc -l <"$MISSING")" -le 1 ] || verdict="FAIL ($(wc -l <"$MISSING") calls)"
report "main.json is missing for one call of a whole run"

start
quiet publish "$(c 1)"
sever 3 after "$(c 2)" || true
check "a run cut off between deleting and renaming leaves no main.json" eval '! content main.json >/dev/null && content main.next.json >/dev/null'
run "the same run again" 0 "finished the publishing of $(c 2), which was cut off" publish "$(c 2)"
check "finishes it" settled "$(c 2)"

start
quiet publish "$(c 1)"
jq --arg f "$(archive "$(c 2)")" '.[0].assets += [{id: 999, name: $f, state: "starter", digest: null}]' "$releases" >"$work/r" && mv "$work/r" "$releases"
run "an upload cut off, holding the archive's name" 0 "published" publish "$(c 2)"
check "is replaced" settled "$(c 2)"

start
FAKE_GH_NO_DIGEST=1 run "a GitHub that answers no digest" 0 "published" publish "$(c 1)"
check "is asked for the bytes" settled "$(c 1)"

# --- a GitHub that answers late, wrongly or not at all

start
FAKE_GH_LOST='^POST .*/releases$' run "the prerelease made, its answer lost" 0 "published" publish "$(c 1)"
check "is found" settled "$(c 1)"
start
FAKE_GH_LOST='^POST .*/git/refs$' run "the tag made, its answer lost" 0 "published" publish "$(c 1)"
check "is found" settled "$(c 1)"
start
FAKE_GH_FAIL='^POST .*/releases$' quiet publish "$(c 1)" || true
run "a tag without its prerelease" 0 "published" publish "$(c 1)"
check "is used as it is" eval 'settled "$(c 1)" && ! grep -q "^POST .*git/" "$work/log"'
for call in '^GET .*/releases/tags/' '^GET .*/assets\?per_page' '^GET .*/releases/assets/' '^GET .*/compare/' \
  '^POST .*tar.gz$' '^POST .*main.next.json$' '^PATCH ' '^DELETE '; do
  for mode in ONCE LOST; do
    start
    for n in 1 2 3; do quiet publish "$(c "$n")"; done
    run "one server error, $mode, at $call" 0 "published" env "FAKE_GH_$mode=$call" "$BASH" -c "$(declare -f publish built pub); here='$here' work='$work'; publish $(c 4)"
    check "changes nothing" eval 'settled "$(c 4)" && [ "$(names | wc -w)" = 4 ]'
  done
done
start
quiet publish "$(c 1)"
FAKE_GH_CORRUPT='^POST .*tar.gz$' run "an archive that arrives with other bytes" 1 "could not be uploaded" publish "$(c 2)"
check "is not switched to" eval '[ "$(current)" = "$(c 1)" ] && readable'
for call in '^PATCH ' '^POST .*main.next.json$' '^DELETE '; do
  start
  for n in 1 2 3; do quiet publish "$(c "$n")"; done
  FAKE_GH_STALE="$call" FAKE_GH_STALE_COUNT=9 run "a list that lags behind $call" 0 "published" publish "$(c 4)"
  check "costs no manifest" settled "$(c 4)"
  rm -f "$FAKE_GH_STATE/stale"
  quiet publish "$(c 5)"
  check "and the next run clears up" eval 'settled "$(c 5)" && [ "$(names | wc -w)" = 4 ]'
done

# cut_between: main.json deleted, the manifest of commit 4 not renamed.
cut_between() {
  start
  for n in 1 2 3; do quiet publish "$(c "$n")"; done
  sever 3 after "$(c 4)" || true
}
cut_between
FAKE_GH_STALE='^PATCH ' FAKE_GH_STALE_COUNT=9 FAKE_GH_FAIL='^POST .*main.next.json$' \
  run "a run cut off, then a list that lags and an upload that fails" 1 "main.next.json could not be uploaded" publish "$(c 5)"
check "leaves the finished manifest" eval '[ "$(current)" = "$(c 4)" ] && readable'
cut_between
FAKE_GH_STALE='^PATCH ' FAKE_GH_STALE_COUNT=9 run "the same, the upload done" 0 "published" publish "$(c 5)"
check "is published" settled "$(c 5)"
start
quiet publish "$(c 1)"
FAKE_GH_HELD=2 run "a name GitHub holds after the deletion" 0 "published" publish "$(c 2)"
check "is waited for" settled "$(c 2)"
start
quiet pub "$(c 3)" failed build
FAKE_GH_FAIL='^DELETE ' quiet publish "$(c 4)" || true
check "a failure that a cut-off run left" eval 'content main-failed.json >/dev/null'
run "goes with a late run of an older commit" 0 "nothing to do" publish "$(c 2)"
check "and only the later build stands" settled "$(c 4)"

start
quiet pub "$(c 2)" failed build
FAKE_GH_FAIL='^DELETE ' run "an earlier failure that cannot be deleted" 1 "main-failed.json could not be deleted" publish "$(c 3)"
run "is, when the run tells of it" 0 "is not recorded" pub "$(c 3)" failed publish
check "gone" settled "$(c 3)"

start
FAKE_GH_FAIL='^PATCH .*/releases/assets/' run "the rename refused" 1 "the next run does it" publish "$(c 1)"
run "its failure recorded" 0 "finished the publishing" pub "$(c 1)" failed publish
check "the build stands after all, and no failure" settled "$(c 1)"

# --- failures

start
run "a first build that fails" 0 "has no build (build)" pub "$(c 1)" failed build
check "is recorded alone" eval '[ "$(names)" = main-failed.json ] && content main-failed.json | jq -e ".commit == \"$(c 1)\" and .step == \"build\" and .run == \"https://github.test/runs/0001\"" >/dev/null'
run "the next, which builds" 0 "published" publish "$(c 2)"
check "clears it" settled "$(c 2)"
run "one that fails after it" 0 "has no build" pub "$(c 3)" failed build
check "leaves the build published" eval '[ "$(current)" = "$(c 2)" ] && readable && content main-failed.json >/dev/null'
run "another" 0 "has no build" pub "$(c 5)" failed build
check "the newest failure is told" eval '[ "$(content main-failed.json | jq -r .commit)" = "$(c 5)" ]'
run "an earlier one, told late" 0 "a later commit, is recorded" pub "$(c 4)" failed build
run "an earlier commit built after it" 0 "a later commit, stays" publish "$(c 4)"
check "both stand" eval '[ "$(current)" = "$(c 4)" ] && [ "$(content main-failed.json | jq -r .commit)" = "$(c 5)" ]'
run "a failure of a commit already passed" 0 "is not recorded" pub "$(c 3)" failed build
run "a failed upload" 1 "could not be uploaded" env FAKE_GH_FAIL='^POST .*tar.gz$' "$BASH" -c "$(declare -f publish built pub); here='$here' work='$work'; publish $(c 6)"
check "leaves what was published" eval '[ "$(current)" = "$(c 4)" ] && readable'

# --- the minutes a month

# used JSON: the runs of the workflow, as [MINUTES, ATTEMPT, CONCLUSION, JOB MINUTES...].
used() {
  jq -n --argjson runs "$1" --argjson total "${2:-null}" '
    def at($m): 1798000000 + $m * 60 | todate;
    def job($m): {name: "build \($m)", runner_name: "r", started_at: at(0), completed_at: at($m), conclusion: "success"};
    ($runs | length) as $n |
    {"runs/9": {workflow_id: 7}, "workflows/main-build.yml": {id: 7}}
    + ([$runs | to_entries[] | {id: (100 + .key), status: (if .value[2] == "" then "in_progress" else "completed" end),
          conclusion: .value[2], run_attempt: .value[1], run_started_at: at(0), updated_at: at(.value[0])}] as $all
      | reduce ("7", "main-build.yml") as $w ({}; .["workflows/\($w)/runs?per_page=100&page=1"] = {total_count: ($total // $n), workflow_runs: $all[:2]}
          | .["workflows/\($w)/runs?per_page=100&page=2"] = {workflow_runs: $all[2:]}
          | .["workflows/\($w)/runs?per_page=100&page=3"] = {workflow_runs: []}))
    + ([$runs | to_entries[] | {key: "runs/\(100 + .key)/jobs?filter=all&per_page=100", value: {jobs: (.key as $k | [.value[3:][] | job(.) | .run_id = 100 + $k]
          + [{runner_name: "", started_at: at(0), completed_at: at(60), conclusion: "skipped"}])}}] | from_entries)' >"$FAKE_GH_STATE/actions.json"
}
# budget LIMIT [EVENT] [ATTEMPT] [VISIBILITY]
budget() {
  : >"$work/output"
  GITHUB_OUTPUT="$work/output" GITHUB_REPOSITORY="$GITHUB_REPOSITORY" GITHUB_RUN_ID=9 GH_TOKEN=x INPUT_MINUTES="$1" \
    GITHUB_EVENT_NAME="${2:-push}" GITHUB_RUN_ATTEMPT="${3:-1}" INPUT_VISIBILITY="${4:-private}" "$here/budget.sh"
}
skips() { grep -qx "skip=$1" "$work/output"; }
start
# 5.2 minutes count 6; one started again counts its jobs, 4 and 3, the
# one it kept once; one cancelled while it waited counts none;
# one that waited an hour and ran two minutes, those; one that runs, none.
used '[[5.2,1,"success",5,1],[5,1,"cancelled"],[1,2,"success",3.5,2.1,3.5],[61,1,"success",2],[9,1,"",9]]'
run "a month with minutes left" 0 "" budget 16
check "builds" skips false
run "a month used up" 0 "about 15 minutes used" budget 15
check "does not" skips true
run "used up, by hand" 0 "" budget 15 workflow_dispatch
check "builds" skips false
run "used up, a second attempt" 0 "" budget 15 push 2
check "builds" skips false
run "a private repository without a limit" 1 "is missing" budget ""
check "says nothing of a build" eval '[ ! -s "$work/output" ]'
run "a public one without a limit" 0 "" budget "" push 1 public
check "builds" skips false
run "a limit that is no number" 1 "whole number" budget 1e9
RETRY_WAIT=0 FAKE_GH_ONCE='^GET .*/workflows/' run "a read that fails once" 0 "" budget 16
check "builds" skips false
export RETRY_WAIT=0
FAKE_GH_FAIL='^GET .*/workflows/' run "runs that cannot be read" 1 "could not be read" budget 16
check "say nothing of a build" eval '[ ! -s "$work/output" ]'
FAKE_GH_FAIL='^GET .*/runs/102/jobs' run "jobs that cannot be read" 1 "could not be read" budget 16
# What a session reads once the minutes are used up.
tells() { grep -qx tell=true "$work/output"; }
start
used '[[61,1,"success",20]]'
run "used up, with nothing said yet" 0 "minutes used" budget 15
check "asks to have it told" tells
quiet publish "$(c 1)"
run "told" 0 "has no build (limit)" pub "$(c 2)" failed limit
check "in main-failed.json, beside the build" eval '[ "$(content main-failed.json | jq -r .commit,.step | tr "\n" " ")" = "$(c 2) limit " ] && [ "$(current)" = "$(c 1)" ] && readable'
run "the next push" 0 "minutes used" budget 15
check "does not tell it again" eval 'skips true && ! tells'
FAKE_GH_FAIL='^GET .*/releases/' run "what was told cannot be read" 0 "minutes used" budget 15
check "tells it" tells
quiet pub "$(c 3)" failed build
run "used up after a failure" 0 "minutes used" budget 15
check "tells it" tells
quiet pub "$(c 4)" failed limit
run "minutes again" 0 "published" publish "$(c 5)"
check "clear it" settled "$(c 5)"
start
used '[]' 1001
run "more runs than GitHub lists" 0 "more than can be counted" budget 16
check "does not" skips true
used '[[5.2,1,"success",5,1],[5,1,"cancelled"],[1,2,"success",3.5,2.1,3.5],[61,1,"success",2],[9,1,"",9]]'
run "the sum" 0 "" "$here/minutes.sh" 7 "$GITHUB_REPOSITORY" "$GITHUB_REPOSITORY:other.yml"
check "is of the jobs that ran, in whole minutes" eval 'PATH="$work/bin:$PATH" "$here/minutes.sh" 7 "$GITHUB_REPOSITORY" "$GITHUB_REPOSITORY:other.yml" 2>/dev/null | tail -1 | grep -q " 24  *0.05$"'
FAKE_GH_FAIL='^GET .*/runs/102/jobs' run "a sum that cannot read a run" 1 "" "$here/minutes.sh" 7 "$GITHUB_REPOSITORY"

# --- the build

repo="$work/repo"
mkdir -p "$repo" "$work/buildbin"
git -C "$repo" init -q -b main
git -C "$repo" -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m one
head="$(git -C "$repo" rev-parse HEAD)"
export head
# relmap, as far as build.sh asks it: tern 1.4.0 with changes, sealed
# unless UNSEALED.
cat >"$work/buildbin/relmap" <<'RELMAP'
#!/usr/bin/env bash
case "$1" in
  tools) mkdir -p "$4" && printf '#!/bin/sh\necho pinned\n' >"$4/cc-pinned" && chmod +x "$4/cc-pinned" ;;
  version) echo '{"presented": "1.4.0+unknown.abc", "line": "tern"}' ;;
  latest) jq -n --arg u "${UNSEALED:-}" '{results: [{version: "1.4.0", sealed: ($u == "")}]}' ;;
esac
RELMAP
chmod +x "$work/buildbin/relmap"
# The real git, before the fake one run puts on PATH.
ln -s "$(command -v git)" "$work/buildbin/git"
prog='printf "#!/bin/sh\necho tern %s\n" "$PRESENTED" >"$OUT/tern"; chmod +x "$OUT/tern"'
build() {
  rm -rf "$work/dist"
  (cd "$repo" && PATH="$work/buildbin:$PATH" INPUT_TOOL=tern INPUT_COMPONENT=tools/tern INPUT_DIR="$work/dist" \
    INPUT_TRIPLE=x86_64-unknown-linux-gnu INPUT_BUILD="$1" INPUT_VERSION="${2:-}" INPUT_CHECK="${3:-}" "$here/build.sh")
}
run "a build" 0 "" build "$prog; cc-pinned; echo lib >\"\$OUT/libtern.so\"" "" 'test "$(tern)" != ""'
check "is an archive named with the commit" eval '[ "$(ls "$work/dist")" = "$(printf "build.json\ntern-main-${head:0:12}-x86_64-unknown-linux-gnu.tar.gz")" ]'
check "described" eval 'jq -e --arg c "$head" ".commit == \$c and .version == \"1.4.0+unknown.abc.g\(\$c[0:12])\" and .release == \"1.4.0\"" "$work/dist/build.json" >/dev/null'
check "with the programs at the top level" eval '[ "$(tar -tzf "$work/dist"/tern-main-*.tar.gz | tr "\n" " ")" = "libtern.so tern " ]'
UNSEALED=1 run "a release not sealed yet, and no tag" 0 "" build "$prog"
check "is not contained" eval 'jq -e ".release == null" "$work/dist/build.json" >/dev/null'
git -C "$repo" tag v1.3.0
git -C "$repo" tag main-build
UNSEALED=1 run "but the release tagged before it" 0 "" build "$prog"
check "is" eval '[ "$(jq -r .release "$work/dist/build.json")" = 1.3.0 ]'
run "a build script that fails" 1 "" build "false; $prog"
check "leaves nothing to publish" eval '[ ! -e "$work/dist/build.json" ]'
run "a build that writes nothing" 1 "wrote nothing" build "true"
run "one without the tool's program" 1 "no program tern" build 'echo x >"$OUT/other"'
run "one that leaves a directory" 1 "not a plain file" build "$prog; mkdir \"\$OUT/target\""
run "a program that does not run" 1 "failed" build "$prog; echo 'exit 3' >\"\$OUT/tern\""
run "the programs run" 0 "" build "$prog" "" 'case "$(command -v tern)" in */smoke/tern) ;; *) exit 1 ;; esac'
run "a program of another commit" 1 "of another commit" build 'printf "#!/bin/sh\necho tern 1.4.0+gaaaaaaaaaaaa\n" >"$OUT/tern"; chmod +x "$OUT/tern"'
run "a check that fails" 1 "the check of tern failed" build "$prog" "" "false"
check "leaves nothing to publish" eval '[ ! -e "$work/dist/build.json" ]'

finish
