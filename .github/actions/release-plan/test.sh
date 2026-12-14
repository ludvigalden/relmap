#!/usr/bin/env bash
# Runs plan.sh against stubs, with no network and no GitHub: a `relmap`
# that prints a prepared decide document, a `gh` that answers the
# workflow-runs query from a list of green commits, and a repository
# whose origin is a local bare clone. Each case states what decide says
# and what the plan must output.
#
#   .github/actions/release-plan/test.sh
#
# Prints one line per case and exits nonzero when one fails.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"

# relmap: prints $FAKE_DECIDE, writes $FAKE_DECIDE_ERR to stderr and
# exits $FAKE_DECIDE_EXIT.
cat >"$work/bin/relmap" <<'STUB'
#!/usr/bin/env bash
[ "$1 $2" = "decide --branch" ] || { echo "unexpected: relmap $*" >&2; exit 64; }
[ -n "${FAKE_DECIDE:-}" ] && cat "$FAKE_DECIDE"
[ -n "${FAKE_DECIDE_ERR:-}" ] && echo "$FAKE_DECIDE_ERR" >&2
exit "${FAKE_DECIDE_EXIT:-0}"
STUB
# gh: answers only `api -X GET .../runs -f head_sha=SHA ... --jq .total_count`,
# counting SHA as green when it is in $FAKE_GREEN, and logs each call.
cat >"$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
echo "gh $*" >>"$FAKE_GH_LOG"
sha=""
for arg in "$@"; do
  case "$arg" in head_sha=*) sha="${arg#head_sha=}" ;; esac
done
case "$*" in
  *"/actions/workflows/ci.yml/runs"*) ;;
  *) echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;;
esac
case " ${FAKE_GREEN:-} " in
  *" $sha "*) echo 1 ;;
  *) echo 0 ;;
esac
STUB
chmod +x "$work/bin/relmap" "$work/bin/gh"

# The branch is named, not left to git's default: with a default of
# master, `git checkout main` below would make main from origin/main.
git init -q --bare --initial-branch=main "$work/origin.git"
git init -q --initial-branch=main "$work/repo"
git -C "$work/repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m init
git -C "$work/repo" remote add origin "$work/origin.git"
git -C "$work/repo" push -q origin HEAD:refs/heads/main 2>/dev/null

# A history for the named-commit cases: BASE_C on main, then SIDE_C on a
# branch merged with a merge commit, then the head; LOOSE_C is on no
# branch that main holds.
g() { git -C "$work/repo" -c user.name=t -c user.email=t@t "$@"; }
g commit -q --allow-empty -m base
BASE_C="$(g rev-parse HEAD)"
g checkout -q -b side
g commit -q --allow-empty -m side
SIDE_C="$(g rev-parse HEAD)"
g checkout -q main
g merge -q --no-ff side -m merge
g commit -q --allow-empty -m tip
g checkout -q -b loose HEAD~2
g commit -q --allow-empty -m loose
LOOSE_C="$(g rev-parse HEAD)"
g checkout -q -
g push -q origin HEAD:refs/heads/main 2>/dev/null

HEAD_SHA=1111111111111111111111111111111111111111
OLD_SHA=2222222222222222222222222222222222222222

# A decide document of schema $1 holding the decisions given as JSON.
doc() {
  local schema="$1"
  shift
  jq -n --argjson schema "$schema" --arg head "$HEAD_SHA" \
    '{schema: $schema, query: "decide", branch: "main", head: $head,
      channels: ["stable"], decisions: $ARGS.positional}' --jsonargs "$@"
}
release() {
  jq -nc --arg v "$1" --arg c "$2" --arg line "${3:-relmap}" \
    '{decision: "release", line: $line, channel: "stable", version: $v,
      tag: "v\($v)", build_commit: $c, at_head: false, components: [], order: []}'
}

failures=0
# run NAME EXPECT_EXIT JQ_CHECK: runs the plan with the stubs; the
# check is a jq expression over {releases, waiting, count, published,
# "published-count", log}.
run() {
  local name="$1" expect="$2" check="$3" status=0
  : >"$work/out"
  : >"$work/gh.log"
  : >"$work/summary"
  (
    cd "$work/repo"
    PATH="$work/bin:$PATH" GITHUB_OUTPUT="$work/out" GITHUB_SHA="${RUN_SHA:-$HEAD_SHA}" \
      GITHUB_REPOSITORY=o/r GITHUB_REF_NAME=main GITHUB_STEP_SUMMARY="$work/summary" \
      GITHUB_WORKFLOW_REF="o/r/.github/workflows/${RUN_WORKFLOW:-ci.yml}@refs/heads/main" \
      FAKE_GH_LOG="$work/gh.log" "$here/plan.sh"
  ) >"$work/stdout" 2>"$work/stderr" || status=$?
  local verdict=ok
  if [ "$status" != "$expect" ]; then
    verdict="FAIL (exit $status, want $expect)"
  elif [ "$expect" = 0 ]; then
    if ! jq -en --rawfile out "$work/out" --rawfile log "$work/gh.log" "
      (\$out | split(\"\n\") | map(select(length > 0) | capture(\"^(?<key>[^=]*)=(?<value>.*)\$\"))
        | from_entries | .releases |= fromjson | .waiting |= fromjson | .count |= tonumber
        | .published |= fromjson | .\"published-count\" |= tonumber)
      | .log = \$log | $check" >/dev/null; then
      verdict="FAIL (outputs: $(tr '\n' ' ' <"$work/out"))"
    fi
  elif ! grep -q "$check" "$work/stderr"; then
    verdict="FAIL (stderr lacks: $check)"
  fi
  echo "$name: $verdict"
  if [ "$verdict" != ok ]; then
    failures=$((failures + 1))
    sed 's/^/  | /' "$work/stderr"
  fi
}

export FAKE_DECIDE="$work/decide.json"

doc 3 '{"decision":"none","line":"relmap","channel":"stable","version":"0.3.0","tag":"v0.3.0","reason":"released"}' >"$FAKE_DECIDE"
run "nothing to release" 0 '.count == 0 and .releases == [] and .waiting == [] and .published == [] and .["published-count"] == 0 and .log == ""'

published() {
  release "$@" | jq -c '.decision = "published"'
}
doc 3 "$(published 0.2.0 "$OLD_SHA")" "$(release 0.3.0 "$HEAD_SHA")" >"$FAKE_DECIDE"
run "a published release beside a new one" 0 '.count == 1 and .releases[0].version == "0.3.0" and .["published-count"] == 1 and .published[0].version == "0.2.0" and .log == ""'

doc 3 "$(published 0.3.0 "$OLD_SHA")" >"$FAKE_DECIDE"
FAKE_GREEN="" run "a published release needs no gate" 0 '.count == 0 and .waiting == [] and .published[0].decision == "published" and .log == ""'

doc 3 "$(release 0.3.0 "$HEAD_SHA")" >"$FAKE_DECIDE"
run "one release at the run's commit" 0 '.count == 1 and .releases[0].version == "0.3.0" and .waiting == [] and .log == ""'

doc 3 "$(release 0.3.0 "$OLD_SHA")" >"$FAKE_DECIDE"
FAKE_GREEN="$OLD_SHA" run "one release at an older green commit" 0 '.count == 1 and .releases[0].build_commit == "'"$OLD_SHA"'" and (.log | test("head_sha='"$OLD_SHA"'"))'
FAKE_GREEN="" run "one release at an older commit with no green run" 0 '.count == 0 and .waiting[0].version == "0.3.0"'
grep -q "::warning title=release-plan::relmap 0.3.0 (v0.3.0) on stable is built from $OLD_SHA, which has no green run of ci.yml" "$work/stderr" ||
  { echo "  the waiting release's warning is missing"; failures=$((failures + 1)); }

# A release workflow started by the gate's completion: its own commit
# is main's newest, the gate passed INPUT_SHA, and the gate's workflow
# file is the one whose green runs count.
doc 3 "$(release 0.3.0 "$HEAD_SHA")" >"$FAKE_DECIDE"
RUN_SHA="$OLD_SHA" INPUT_SHA="$HEAD_SHA" FAKE_GREEN="" run "the commit the gate passed needs no other run" 0 '.count == 1 and .log == ""'
doc 3 "$(release 0.3.0 "$OLD_SHA")" >"$FAKE_DECIDE"
RUN_WORKFLOW=release.yml INPUT_SHA="$HEAD_SHA" INPUT_GATE_WORKFLOW=ci.yml FAKE_GREEN="$OLD_SHA" run "an older commit is asked of the gate's workflow" 0 '.count == 1 and (.log | test("workflows/ci.yml/runs"))'
RUN_WORKFLOW=release.yml INPUT_SHA="$HEAD_SHA" FAKE_GREEN="$OLD_SHA" run "without the gate's workflow, the run's own is asked" 1 "the green runs of release.yml at $OLD_SHA"

doc 3 "$(release 0.3.0 "$OLD_SHA")" "$(release 0.4.0 "$HEAD_SHA")" "$(release 1.0.0 "$HEAD_SHA" other)" >"$FAKE_DECIDE"
FAKE_GREEN="" run "two versions where the first waits" 0 '.count == 1 and .releases[0].line == "other" and ([.waiting[].version] == ["0.3.0", "0.4.0"])'
explained() {
  grep -q "^Waiting releases:" "$work/stderr" &&
    grep -q "^- relmap 0.3.0 (v0.3.0) on stable is built from $OLD_SHA, $OLD_SHA has no green run of ci.yml to gate.*Way out: start a new run of ci.yml on $OLD_SHA, not a re-run" "$work/stderr" &&
    grep -q "^- relmap 0.4.0 (v0.4.0) on stable waits behind relmap 0.3.0 (v0.3.0) on stable, the earlier release of relmap stable.*Way out: come after it: publish relmap 0.3.0 (v0.3.0) on stable first" "$work/stderr" &&
    grep -q "^### Releases waiting" "$work/summary" &&
    grep -q "^- relmap 0.4.0" "$work/summary"
}
if ! explained; then
  echo "  the waiting releases are not explained"
  failures=$((failures + 1))
fi
FAKE_GREEN="$OLD_SHA" run "two versions where both are publishable" 0 '[.releases[] | "\(.line) \(.version)"] == ["relmap 0.3.0", "relmap 0.4.0", "other 1.0.0"] and .waiting == []'

doc 3 "$(release 0.3.0 "$OLD_SHA")" "$(release 0.3.1 "$OLD_SHA")" >"$FAKE_DECIDE"
FAKE_GREEN="$OLD_SHA" run "two releases of one commit ask once" 0 '.count == 2 and (.log | split("\n") | map(select(length > 0)) | length) == 1'

# A commit named by a person starting the run (verify-sha): the run
# vouches for it, so a release built there publishes without a green
# run; it must be a full id on the head's first-parent history.
doc 3 "$(release 0.3.0 "$BASE_C")" >"$FAKE_DECIDE"
INPUT_VERIFY_SHA=true INPUT_SHA="$BASE_C" FAKE_GREEN="" run "a named build commit on the first-parent history publishes" 0 '.count == 1 and .waiting == [] and .log == ""'
doc 3 "$(release 0.3.0 "$SIDE_C")" >"$FAKE_DECIDE"
INPUT_VERIFY_SHA=true INPUT_SHA="$SIDE_C" run "a named commit of a merged branch fails" 1 "is not on the first-parent history"
doc 3 "$(release 0.3.0 "$LOOSE_C")" >"$FAKE_DECIDE"
INPUT_VERIFY_SHA=true INPUT_SHA="$LOOSE_C" run "a named commit that is no ancestor fails" 1 "is not in this checkout's history\|is not on the first-parent history"
INPUT_VERIFY_SHA=true INPUT_SHA="${BASE_C:0:12}" run "a short named commit fails" 1 "not a full 40-character"
INPUT_VERIFY_SHA=true INPUT_SHA="$(printf '%s' "$BASE_C" | tr a-f A-F)" run "an upper-case named commit fails" 1 "not a full 40-character"
# Without verify-sha (not a run by hand with release) the commit is not
# checked: the workflow passes github.sha then, and a gate's commit may
# be any.
doc 3 "$(release 0.3.0 "$LOOSE_C")" >"$FAKE_DECIDE"
INPUT_SHA="$LOOSE_C" run "the commit is not checked without verify-sha" 0 '.count == 1'
doc 3 "$(release 0.3.0 "$OLD_SHA")" >"$FAKE_DECIDE"
FAKE_GREEN="" run "the hint names the run by hand" 0 '.count == 0'
grep -q "gh workflow run relmap --ref main -f release=true -f sha=$OLD_SHA" "$work/stderr" ||
  { echo "  the hint does not name the run by hand"; failures=$((failures + 1)); }

# decide's head_equivalent: this run's commit builds what the older
# build commit does, judged at the commit decide ran at.
equivalent() {
  release "$@" | jq -c --argjson value "$EQUIVALENT" '.head_equivalent = $value'
}
EQUIVALENT=true
doc 3 "$(equivalent 0.3.0 "$OLD_SHA")" >"$FAKE_DECIDE"
FAKE_GREEN="" run "an equivalent descendant vouches for an older build commit" 0 ".count == 1 and .waiting == [] and .log == \"\""
grep -q "nothing between it and this run's commit $HEAD_SHA reaches its line" "$work/stderr" ||
  { echo "  the vouching is not said"; failures=$((failures + 1)); }
RUN_SHA="3333333333333333333333333333333333333333" FAKE_GREEN="" run "an equivalence judged at another commit vouches for nothing" 0 '.count == 0 and .waiting[0].version == "0.3.0"'
EQUIVALENT=false
doc 3 "$(equivalent 0.3.0 "$OLD_SHA")" >"$FAKE_DECIDE"
FAKE_GREEN="" run "a changed line keeps the gate" 0 '.count == 0 and .waiting[0].version == "0.3.0"'
grep -q "start a new run of ci.yml on $OLD_SHA, not a re-run (a re-run keeps the workflow ref it first used)" "$work/stderr" ||
  { echo "  the hint does not say a re-run keeps its workflow ref"; failures=$((failures + 1)); }
FAKE_GREEN="$OLD_SHA" run "a changed line with a green run at the build commit publishes" 0 '.count == 1'
EQUIVALENT=true
doc 3 "$(equivalent 0.3.0 "$OLD_SHA")" "$(release 0.4.0 "$OLD_SHA")" >"$FAKE_DECIDE"
FAKE_GREEN="" run "an equivalent release does not skip an earlier waiting one" 0 '.count == 1 and .releases[0].version == "0.3.0" and .waiting[0].version == "0.4.0"'

doc 3 '{"decision":"error","line":"relmap","channel":"stable","version":"0.3.0","tag":"v0.3.0","error":"tag-moved","reason":"v0.3.0 is not the release commit"}' >"$FAKE_DECIDE"
FAKE_DECIDE_EXIT=1 FAKE_DECIDE_ERR="error: tag v0.3.0 moved" run "an error decision" 1 "relmap 0.3.0 on stable: tag-moved: v0.3.0 is not the release commit"
grep -q "error: tag v0.3.0 moved" "$work/stderr" ||
  { echo "  decide's stderr is not shown"; failures=$((failures + 1)); }

FAKE_DECIDE=/dev/null FAKE_DECIDE_EXIT=3 FAKE_DECIDE_ERR="error: no map" run "decide cannot decide" 1 "could not decide what main releases (exit 3)"

doc 2 "$(release 0.3.0 "$HEAD_SHA")" >"$FAKE_DECIDE"
run "a schema 2 document" 1 "a document of schema 2; this action reads schema 3"

if [ "$failures" -gt 0 ]; then
  echo "$failures case(s) failed"
  exit 1
fi
echo "every case passed"
