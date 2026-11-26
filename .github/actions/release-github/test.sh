#!/usr/bin/env bash
# Runs publish.sh against fake-gh (../release-lib/fakes/gh), a GitHub
# kept in a directory, with no network, as relmap's publish job runs it:
# the stage step, release-mint, then the publish step. A fresh release,
# a run again after a failure in each of them, and the states they must
# refuse. Each case starts from the state the previous steps left, as a
# re-run would.
#
#   .github/actions/release-github/test.sh
#
# Prints one line per case and exits nonzero when one fails.
#
# The conditions handed to check are single-quoted, expanded when it
# evals them.
# shellcheck disable=SC2016
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
fakes="$here/../release-lib/fakes"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"
ln -s "$fakes/gh" "$work/bin/gh"

COMMIT=3333333333333333333333333333333333333333
OTHER=4444444444444444444444444444444444444444
TAGOBJ=abababababababababababababababababababab
TARGETS="x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-apple-darwin aarch64-apple-darwin"

# A release decision of schema 3 for relmap $1 built from $2.
decision() {
  local version="$1" commit="$2"
  jq -nc --arg v "$version" --arg c "$commit" --arg triples "$TARGETS" '
    ($triples | split(" ")) as $t
    | {decision: "release", line: "relmap", channel: "stable", version: $v,
      tag: "v\($v)", build_commit: $c, at_head: false,
      identity: "blake3:aaaa", tag_message: "blake3:bbbb",
      release: "changelog/releases/2026/11/22/relmap-\($v).kdl",
      components: [{component: "tools-relmap",
        record: "changelog/versions/tools-relmap/\($v).json", identity: "blake3:cccc",
        publish: [{artifact: "relmap-archive", kind: "tarball", checksum: "sha256",
          version_embedded: true,
          files: [$t[] | {platform: ., name: "relmap-\($v)-\(.).tar.gz"}],
          targets: [{name: "github", kind: "github-release", repo: "o/r"}]}]}],
      order: ["relmap-archive"]}'
}

# Built files of version $1 in $work/files, their content salted with
# $2 so a rebuild can differ.
build() {
  rm -rf "$work/files"
  mkdir -p "$work/files"
  for t in $TARGETS; do
    echo "relmap $1 $t ${2:-}" >"$work/files/relmap-$1-$t.tar.gz"
  done
}

fresh() {
  rm -rf "$work/state"
  mkdir -p "$work/state"
}

failures=0
# STEPS: what run runs, in order, stopping at the first failure: the
# stage step, release-mint, the publish step.
STEPS="stage mint publish"
# run NAME EXPECT_EXIT [STDERR_PATTERN]: the STEPS for $RELEASE.
run() {
  local name="$1" expect="$2" pattern="${3:-}" status=0 step
  : >"$work/log"
  : >"$work/stderr"
  for step in $STEPS; do
    if [ "$step" = mint ]; then
      PATH="$work/bin:$PATH" FAKE_GH_STATE="$work/state" FAKE_GH_LOG="$work/log" \
        GITHUB_REPOSITORY=o/r INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" \
        "$here/../release-mint/mint.sh" >"$work/stdout" 2>>"$work/stderr" || status=$?
    else
      PATH="$work/bin:$PATH" FAKE_GH_STATE="$work/state" FAKE_GH_LOG="$work/log" \
        INPUT_STEP="$step" INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" \
        "$here/publish.sh" >"$work/stdout" 2>>"$work/stderr" || status=$?
    fi
    [ "$status" = 0 ] || break
  done
  verdict=ok
  if [ "$status" != "$expect" ]; then
    verdict="FAIL (exit $status, want $expect)"
  elif [ -n "$pattern" ] && ! grep -q -- "$pattern" "$work/stderr"; then
    verdict="FAIL (stderr lacks: $pattern)"
  fi
  report "$name"
}

# step_run NAME EXPECT_EXIT PATTERN: publish.sh once, with the step
# input $STEPS as it is.
step_run() {
  local name="$1" expect="$2" pattern="$3" status=0
  : >"$work/log"
  PATH="$work/bin:$PATH" FAKE_GH_STATE="$work/state" FAKE_GH_LOG="$work/log" \
    INPUT_STEP="$STEPS" INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" \
    "$here/publish.sh" >"$work/stdout" 2>"$work/stderr" || status=$?
  verdict=ok
  if [ "$status" != "$expect" ]; then
    verdict="FAIL (exit $status, want $expect)"
  elif ! grep -q -- "$pattern" "$work/stderr"; then
    verdict="FAIL (stderr lacks: $pattern)"
  fi
  report "$name"
}

# check NAME CONDITION...: a further assertion on the last run.
check() {
  local name="$1"
  shift
  verdict=ok
  "$@" || verdict="FAIL"
  report "  $name"
}

report() {
  echo "$1: $verdict"
  if [ "$verdict" != ok ]; then
    failures=$((failures + 1))
    sed 's/^/  | /' "$work/stderr"
    sed 's/^/  > /' "$work/log"
  fi
}

calls() { grep -Ec -- "$1" "$work/log" || true; }
no_writes() { [ "$(calls '^(POST|PATCH|DELETE) ')" = 0 ]; }
writes() { [ "$(calls "$1")" = "$2" ]; }
no_calls() { [ ! -s "$work/log" ]; }
no_tags() { [ "$(jq length "$work/state/refs.json")" = 0 ]; }

# A tag v0.3.0 already in the repository: an annotated one with the
# message $1 at the commit $2.
annotated_tag() {
  jq -n --arg sha "$TAGOBJ" --arg message "$1" --arg commit "$2" \
    '{($sha): {sha: $sha, tag: "v0.3.0", message: $message, object: {type: "commit", sha: $commit}}}' \
    >"$work/state/tags.json"
  jq -n --arg sha "$TAGOBJ" '{"refs/tags/v0.3.0": {type: "tag", sha: $sha}}' >"$work/state/refs.json"
}

# The end state of a good publish of version $1: one published release
# carrying the files and SHA256SUMS with the digests the annotated tag
# at $COMMIT lists, and the tag's first line the decision's message.
published_ok() {
  local version="$1" rel ref obj sum name id
  rel="$(jq -c --arg t "v$version" '[.[] | select(.tag_name == $t)]' "$work/state/releases.json")"
  [ "$(jq length <<<"$rel")" = 1 ] || return 1
  [ "$(jq -r '.[0].draft' <<<"$rel")" = false ] || return 1
  [ "$(jq '.[0].assets | length' <<<"$rel")" = 7 ] || return 1
  ref="$(jq -c --arg r "refs/tags/v$version" '.[$r]' "$work/state/refs.json")"
  [ "$(jq -r .type <<<"$ref")" = tag ] || return 1
  obj="$(jq -c --arg s "$(jq -r .sha <<<"$ref")" '.[$s]' "$work/state/tags.json")"
  [ "$(jq -r .object.sha <<<"$obj")" = "$COMMIT" ] || return 1
  [ "$(jq -r .message <<<"$obj" | head -n 1)" = "blake3:bbbb" ] || return 1
  jq -r .message <<<"$obj" | sed '1,/^$/d' | sed '/^$/d' >"$work/tag.sums"
  [ "$(wc -l <"$work/tag.sums")" -eq 6 ] || return 1
  # Every asset's digest is the tag's line for it; SHA256SUMS is the list.
  while read -r sum name; do
    id="$(jq -r --arg n "$name" '.[0].assets[] | select(.name == $n) | .id' <<<"$rel")"
    [ "$(sha256sum "$work/state/assets/$id" | cut -d' ' -f1)" = "$sum" ] || return 1
  done <"$work/tag.sums"
  id="$(jq -r '.[0].assets[] | select(.name == "SHA256SUMS") | .id' <<<"$rel")"
  cmp -s "$work/state/assets/$id" "$work/tag.sums" || return 1
  LC_ALL=C sort -k2 -c "$work/tag.sums"
}

RELEASE="$(decision 0.3.0 "$COMMIT")"

for mode in digest download; do
  if [ "$mode" = download ]; then
    export FAKE_GH_NO_DIGEST=1
    echo "-- assets without a digest field, read by downloading them"
  else
    echo "-- assets with GitHub's digest field"
  fi

  fresh
  build 0.3.0
  run "fresh publish" 0 "published relmap 0.3.0"
  check "one release, its files and the annotated tag agree" published_ok 0.3.0
  check "seven uploads, one tag, one ref, one publish" eval \
    'writes "^POST .*/assets\?name=" 7 && writes "POST .*/git/tags$" 1 && writes "POST .*/git/refs$" 1 && writes "^PATCH " 1'
  run "re-run after d (published)" 0 "nothing to do"
  check "changes nothing" no_writes

  # a: the check fails before any call.
  fresh
  build 0.3.0
  rm "$work/files/relmap-0.3.0-x86_64-apple-darwin.tar.gz"
  echo extra >"$work/files/notes.txt"
  run "a fails: a file missing, one unexpected" 1 "missing: relmap-0.3.0-x86_64-apple-darwin.tar.gz ; unexpected: notes.txt"
  check "calls nothing" no_calls
  build 0.3.0
  run "re-run after a" 0 "published relmap 0.3.0"
  check "publishes" published_ok 0.3.0

  # b: an upload fails part way.
  fresh
  build 0.3.0
  FAKE_GH_FAIL='name=relmap-0.3.0-x86_64-apple-darwin' run "b fails at the fourth upload" 1 "could not upload relmap-0.3.0-x86_64-apple-darwin.tar.gz"
  check "minted no tag" no_tags
  run "re-run after b" 0 "published relmap 0.3.0"
  check "reuses the draft and its three assets" eval \
    'writes "POST .*/releases$" 0 && writes "^POST .*/assets\?name=" 4'
  check "publishes" published_ok 0.3.0

  # b: an asset an upload left incomplete, and a stray one.
  fresh
  build 0.3.0
  FAKE_GH_FAIL='PATCH ' run "d fails (to leave a draft)" 1 "could not publish"
  jq '(.[0].assets[0].state) = "starter" | .[0].assets += [{id: 999, name: "stray.txt", state: "uploaded", digest: "sha256:00"}]' \
    "$work/state/releases.json" >"$work/r.json" && mv "$work/r.json" "$work/state/releases.json"
  run "re-run with an incomplete and a stray asset" 0 "deleted stray.txt"
  check "replaces the incomplete asset only" eval 'writes "^POST .*/assets\?name=" 1 && writes "^DELETE " 2'
  check "publishes" published_ok 0.3.0

  # c: creating the tag object or the ref fails.
  fresh
  build 0.3.0
  FAKE_GH_FAIL='POST .*/git/tags$' run "c fails at the tag object" 1 "could not create the tag object"
  run "re-run after c (no tag object)" 0 "minted the tag v0.3.0"
  check "uploads nothing again" eval 'writes "^POST .*/assets\?name=" 0'
  check "publishes" published_ok 0.3.0
  fresh
  build 0.3.0
  FAKE_GH_FAIL='POST .*/git/refs$' run "c fails at the ref" 1 "could not create the tag v0.3.0"
  run "re-run after c (a tag object, no ref)" 0 "minted the tag v0.3.0"
  check "publishes" published_ok 0.3.0

  # d: publishing fails after the tag is minted.
  fresh
  build 0.3.0
  FAKE_GH_FAIL='PATCH ' run "d fails" 1 "could not publish the draft release"
  run "re-run after d (draft, tag minted)" 0 "the tag v0.3.0 exists at $COMMIT"
  check "mints nothing and uploads nothing" eval \
    'writes "POST .*/git/" 0 && writes "^POST .*/assets\?name=" 0 && writes "^PATCH " 1'
  check "publishes" published_ok 0.3.0

  fresh
  build 0.3.0
  FAKE_GH_FAIL='PATCH ' run "d fails, then the files are rebuilt with other digests" 1 "could not publish"
  build 0.3.0 rebuilt
  run "re-run keeps the draft's assets, and mint refuses the rebuild" 1 "lists other digests than the files of relmap 0.3.0"
  check "uploads nothing and publishes nothing" eval 'writes "^POST .*/assets\?name=" 0 && writes "^PATCH " 0'
  STEPS=publish run "the publish step alone publishes the draft the tag lists" 0 "published relmap 0.3.0"
  check "publishes what the tag lists" published_ok 0.3.0

  fresh
  build 0.3.0
  FAKE_GH_FAIL='PATCH ' run "d fails, the draft is deleted, the files rebuilt" 1 "could not publish"
  echo '[]' >"$work/state/releases.json"
  build 0.3.0 rebuilt
  run "re-run refuses files the tag does not list" 1 "neither the built file nor the draft holds it"
  check "uploads nothing" eval 'writes "^POST .*/assets\?name=" 0'

  # The tag exists, but is not this release's.
  for kind in elsewhere lightweight message; do
    fresh
    build 0.3.0
    case "$kind" in
      elsewhere)
        annotated_tag "blake3:bbbb" "$OTHER"
        want="points at commit $OTHER"
        ;;
      lightweight)
        echo '{"refs/tags/v0.3.0":{"type":"commit","sha":"'"$COMMIT"'"}}' >"$work/state/refs.json"
        want="as a lightweight tag"
        ;;
      message)
        annotated_tag "blake3:9999" "$COMMIT"
        want="says 'blake3:9999'"
        ;;
    esac
    run "the tag exists: $kind" 1 "$want"
    check "changes nothing" no_writes
  done

  # A published release whose asset is not what its tag lists.
  fresh
  build 0.3.0
  run "publish (to tamper with)" 0
  jq '(.[0].assets[] | select(.name == "relmap-0.3.0-x86_64-unknown-linux-gnu.tar.gz") | .id) as $id
      | (.[0].assets[] | select(.id == $id) | .digest) = "sha256:0000"' \
    "$work/state/releases.json" >"$work/r.json" && mv "$work/r.json" "$work/state/releases.json"
  id="$(jq -r '.[0].assets[] | select(.name == "relmap-0.3.0-x86_64-unknown-linux-gnu.tar.gz") | .id' "$work/state/releases.json")"
  echo tampered >"$work/state/assets/$id"
  run "published release with another digest" 1 "does not carry what its tag lists: relmap-0.3.0-x86_64-unknown-linux-gnu.tar.gz (sha256"
  check "changes nothing" no_writes

  # GitHub refuses the workflow's token the draft, its publishing or the
  # ref at a release commit whose workflow files differ from the default
  # branch's: one error, naming the cause and the token to store.
  for call in '^POST .*/releases$' '^PATCH ' 'POST .*/git/refs$'; do
    fresh
    build 0.3.0
    FAKE_GH_FORBID="$call" run "GitHub refuses the token ($call)" 1 "workflow files that differ from the default branch's"
    check "one error, naming RELMAP_RELEASE_TOKEN and the Workflows permission" eval \
      '[ "$(grep -c "^::error" "$work/stderr")" = 1 ] && grep -q "RELMAP_RELEASE_TOKEN" "$work/stderr" && grep -q "Workflows read/write" "$work/stderr"'
    check "publishes nothing" eval '[ "$(jq "map(select(.draft | not)) | length" "$work/state/releases.json")" = 0 ]'
    # Told which token it was given, the error says which one GitHub
    # refused.
    for source in "workflow:No release token is visible to this job" \
      "secret:the token in the secret RELMAP_RELEASE_TOKEN was refused" \
      "app:the GitHub App's token (RELMAP_APP_ID) was refused"; do
      RELMAP_RELEASE_TOKEN_SOURCE="${source%%:*}" FAKE_GH_FORBID="$call" \
        run "the ${source%%:*} token refused ($call)" 1 "${source#*:}"
      check "one error, naming the Workflows permission" eval \
        '[ "$(grep -c "^::error" "$work/stderr")" = 1 ] && grep -q "Workflows read/write" "$work/stderr"'
    done
    run "re-run with a token that may" 0 "published relmap 0.3.0"
    check "publishes" published_ok 0.3.0
  done

  # The steps in the wrong order, or misnamed.
  fresh
  build 0.3.0
  STEPS=publish run "publish before stage and mint" 1 "run release-mint between the stage and publish steps"
  check "changes nothing" no_writes
  STEPS=stage run "stage alone" 0 "staged relmap 0.3.0"
  check "mints no tag" no_tags
  STEPS=publish run "publish before mint" 1 "run release-mint between the stage and publish steps"
  check "changes nothing" no_writes
  STEPS="mint publish" run "then mint and publish" 0 "published relmap 0.3.0"
  check "publishes" published_ok 0.3.0
  fresh
  build 0.3.0
  STEPS=mint run "mint with no draft" 0 "minted the tag v0.3.0"
  STEPS=publish run "publish with a tag but no draft" 1 "no draft release of v0.3.0 to publish: run the stage step first"
  check "changes nothing" no_writes
  STEPS="stage publish" run "stage under the minted tag, then publish" 0 "published relmap 0.3.0"
  check "publishes" published_ok 0.3.0
  for bad in "" release; do
    fresh
    build 0.3.0
    STEPS="$bad" step_run "the step input is '$bad'" 1 "give stage (before release-mint) or publish (after it)"
    check "calls nothing" no_calls
  done

  # A download that matched no artifact leaves the files directory
  # empty; stage says so before anything else.
  fresh
  build 0.3.0
  rm -rf "$work/files" && mkdir -p "$work/files"
  STEPS=stage run "stage from an empty download directory" 1 "$work/files holds no files, and should hold"
  check "calls nothing" no_calls

  # The publish step just after the mint: GitHub answered 404 for the
  # minted ref once (relmap 0.7.0's first run). The step looks again.
  fresh
  build 0.3.0
  STEPS="stage mint" run "stage and mint" 0
  FAKE_GH_LAG='GET .*/git/ref/tags/' FAKE_GH_LAG_COUNT=2 STEPS=publish \
    run "publish while the minted ref is not yet served" 0 "published relmap 0.3.0"
  check "publishes" published_ok 0.3.0
  rm -f "$work/state/lagged"
  RELMAP_TAG_WAIT=1 FAKE_GH_LAG='GET .*/git/ref/tags/' FAKE_GH_LAG_COUNT=5 STEPS=publish \
    run "publish when the ref stays unserved" 1 "is not in o/r: run release-mint"
  rm -f "$work/state/lagged"

  # Two releases in a row, as the publish job runs them.
  fresh
  build 0.3.0
  run "first of two releases" 0 "published relmap 0.3.0"
  RELEASE="$(decision 0.3.1 "$COMMIT")"
  build 0.3.1
  run "second of two releases" 0 "published relmap 0.3.1"
  check "both are published" eval 'published_ok 0.3.0 && published_ok 0.3.1'
  RELEASE="$(decision 0.3.0 "$COMMIT")"
done

if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed"
  exit 1
fi
echo "every case passed"
