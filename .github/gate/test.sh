#!/usr/bin/env bash
# Runs select.sh against stubs, with no network and no GitHub: a `gh`
# that answers the artifacts query from a list of gated trees, a
# `relmap` that says how many fixture cases the change selects, and a
# scratch repository of three commits. Each case states the event and
# what select.sh must output.
#
#   .github/gate/test.sh
#
# Prints one line per case and exits nonzero when one fails.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"

# gh: answers `api -X GET repos/R/actions/artifacts -f name=gated-tree-T
# ...` with 1 when T is in $FAKE_GATED, else 0.
cat >"$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
name=""
for arg in "$@"; do
  case "$arg" in name=*) name="${arg#name=}" ;; esac
done
case "$*" in *"/actions/artifacts"*) ;; *) echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;; esac
case " ${FAKE_GATED:-} " in
  *" ${name#gated-tree-} "*) echo 1 ;;
  *) echo 0 ;;
esac
STUB
# relmap: `plan test ... --changed --base B` prints a suite line
# selecting $FAKE_SELECTED cases, or fails when FAKE_PLAN_FAIL is set.
cat >"$work/bin/relmap" <<'STUB'
#!/usr/bin/env bash
case "$*" in *"plan test --only relmap.fixtures --changed --base "*) ;; *) echo "unexpected: relmap $*" >&2; exit 64 ;; esac
[ -z "${FAKE_PLAN_FAIL:-}" ] || { echo "error: no" >&2; exit 1; }
echo "suite relmap.fixtures  discovered 10 (coarse)  selected ${FAKE_SELECTED:-10}  unaffected 0  excluded 0  unresolved 0"
STUB
chmod +x "$work/bin/gh" "$work/bin/relmap"

repo="$work/repo"
git init -q "$repo"
commit() {
  mkdir -p "$repo/$(dirname "$1")"
  echo "$2" >>"$repo/$1"
  git -C "$repo" add -A
  git -C "$repo" -c user.name=t -c user.email=t@t commit -q -m "$1"
  git -C "$repo" rev-parse HEAD
}
A="$(commit src/a.rs one)"
B="$(commit changelog/b.kdl two)"
C="$(commit .github/workflows/ci.yml three)"
tree() { git -C "$repo" rev-parse "$1^{tree}"; }

failed=0
# case NAME WANT [VAR=VALUE...]: runs select.sh at C with the variables
# given and compares its outputs, joined by spaces, with WANT.
case_() {
  local name="$1" want="$2" got
  shift 2
  : >"$work/out"
  if ! (cd "$repo" && env -i PATH="$work/bin:$PATH" HOME="$HOME" GITHUB_REPOSITORY=o/r \
    GITHUB_OUTPUT="$work/out" "$@" "$here/select.sh" >"$work/log" 2>&1); then
    echo "FAIL $name: select.sh failed"
    sed 's/^/  /' "$work/log"
    failed=1
    return
  fi
  got="$(tr '\n' ' ' <"$work/out" | sed 's/ $//')"
  if [ "$got" = "$want" ]; then
    echo "ok   $name"
  else
    echo "FAIL $name"
    echo "  want: $want"
    echo "  got:  $got"
    sed 's/^/  log: /' "$work/log"
    failed=1
  fi
}

case_ "push of a gated tree runs neither" \
  "fixtures=false actions=false record=true" \
  EVENT=push BEFORE="$B" FAKE_GATED="$(tree "$C")"
case_ "push after a gated head selects: none reached, .github changed" \
  "fixtures=false actions=true record=true" \
  EVENT=push BEFORE="$B" FAKE_GATED="$(tree "$B")" FAKE_SELECTED=0
case_ "push after a gated head selects: cases reached" \
  "fixtures=true actions=true record=true" \
  EVENT=push BEFORE="$A" FAKE_GATED="$(tree "$A")" FAKE_SELECTED=4
case_ "push after an ungated head runs everything" \
  "fixtures=true actions=true record=true" \
  EVENT=push BEFORE="$B" FAKE_GATED=""
case_ "push of a new branch (no previous head) runs everything" \
  "fixtures=true actions=true record=true" \
  EVENT=push BEFORE=0000000000000000000000000000000000000000 FAKE_GATED="$(tree "$A")"
case_ "push whose selection fails runs the whole suite" \
  "fixtures=true actions=true record=true" \
  EVENT=push BEFORE="$B" FAKE_GATED="$(tree "$B")" FAKE_PLAN_FAIL=1
case_ "pull request on a gated base records" \
  "fixtures=false actions=true record=true" \
  EVENT=pull_request BASE="$B" DRAFT=false FAKE_GATED="$(tree "$B")" FAKE_SELECTED=0
case_ "pull request on an ungated base selects, records nothing" \
  "fixtures=true actions=true record=false" \
  EVENT=pull_request BASE="$A" DRAFT=false FAKE_GATED="" FAKE_SELECTED=3
case_ "draft pull request runs no fixtures and records nothing" \
  "fixtures=false actions=false record=false" \
  EVENT=pull_request BASE="$C" DRAFT=true FAKE_GATED="$(tree "$C")"

# move-major.sh against a gh that serves $FAKE_TAGS (one ref per line),
# resolves v<version> through an annotated tag to a commit, and logs
# its writes.
cat >"$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
echo "gh $*" >>"$FAKE_GH_LOG"
case "$*" in
  *"git/matching-refs/tags/"*) printf '%s\n' $FAKE_TAGS ;;
  *"git/ref/tags/v0 "*|*"git/ref/tags/v0") [ -n "${FAKE_V0:-}" ] || exit 1; echo "{}" ;;
  *"git/ref/tags/v"*"--jq .object.sha"*) echo tagobject ;;
  *"git/ref/tags/v"*"--jq .object.type"*) echo tag ;;
  *"git/tags/tagobject"*) echo "c0ffee commit" ;;
  *"-X PATCH"*|*"-X POST"*) ;;
  *) echo "unexpected: gh $*" >&2; exit 64 ;;
esac
STUB
chmod +x "$work/bin/gh"

# major NAME VERSION TAGS V0 WANT: runs move-major.sh and compares its
# writes to WANT ("" for none).
major() {
  local name="$1" got
  : >"$work/gh.log"
  if ! env -i PATH="$work/bin:$PATH" GITHUB_REPOSITORY=o/r GH_TOKEN=t VERSION="$2" \
    FAKE_TAGS="$3" FAKE_V0="$4" FAKE_GH_LOG="$work/gh.log" "$here/move-major.sh" >"$work/log" 2>&1; then
    echo "FAIL $name: move-major.sh failed"; sed 's/^/  /' "$work/log"; failed=1; return
  fi
  got="$(grep -E -- '-X (PATCH|POST)' "$work/gh.log" | sed 's/^gh api //' || true)"
  if [ "$got" = "$5" ]; then echo "ok   $name"; else
    echo "FAIL $name"; echo "  want: $5"; echo "  got:  $got"; failed=1
  fi
}
major "the newest release creates v0" 0.4.0 "refs/tags/v0.3.0 refs/tags/v0.4.0" "" \
  "-X POST repos/o/r/git/refs -f ref=refs/tags/v0 -f sha=c0ffee"
major "the newest release moves v0" 0.10.0 "refs/tags/v0.9.0 refs/tags/v0.10.0 refs/tags/v0" 1 \
  "-X PATCH repos/o/r/git/refs/tags/v0 -f sha=c0ffee -F force=true"
major "an older release leaves v0" 0.3.1 "refs/tags/v0.3.1 refs/tags/v0.4.0" 1 ""

exit "$failed"
