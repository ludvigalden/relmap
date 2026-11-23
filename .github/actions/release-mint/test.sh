#!/usr/bin/env bash
# Runs mint.sh against fake-gh (../release-lib/fakes/gh), with no
# network: a fresh mint of the sample release (every file of every
# artifact), a re-run after each of its two writes fails, a re-run once
# minted, and the tags and builds it must refuse.
#
#   .github/actions/release-mint/test.sh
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

mint() {
  INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" "$here/mint.sh"
}
no_writes() { count_is '^(POST|PATCH|PUT|DELETE) ' 0; }
# The minted tag: annotated, at the build commit, the message's first
# line tag_message, then a blank line and the sha256sum lines of every
# file of the release, sorted by name, then a blank line and the OCI
# image's manifest digest line; the sums and oci outputs are the same.
minted_ok() {
  local ref obj
  ref="$(jq -c '.["refs/tags/tern-v1.4.0"]' "$FAKE_GH_STATE/refs.json")"
  [ "$(jq -r .type <<<"$ref")" = tag ] || return 1
  obj="$(jq -c --arg s "$(jq -r .sha <<<"$ref")" '.[$s]' "$FAKE_GH_STATE/tags.json")"
  [ "$(jq -r .object.sha <<<"$obj")" = "$COMMIT" ] || return 1
  (cd "$work/files" && find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum) >"$work/want.sums"
  echo "oci $(tern_image_digest 1.4.0)  tern-api-1.4.0.oci.tar" >"$work/want.oci"
  { echo "blake3:2222"; echo; cat "$work/want.sums"; echo; cat "$work/want.oci"; } >"$work/want.message"
  jq -j .message <<<"$obj" | cmp -s - "$work/want.message" || return 1
  [ "$(wc -l <"$work/want.sums")" -eq 5 ] || return 1
  output_lines sums | cmp -s - "$work/want.sums" || return 1
  output_lines oci | cmp -s - "$work/want.oci"
}
# The lines of the multi-line step output $1 of the last run.
output_lines() {
  awk -v k="$1" '$0 ~ "^" k "<<" { on = 1; next } on && /^EOF_/ { on = 0 } on' "$work/output"
}
# Rewrites the message of the minted tag of tern 1.4.0 with the jq
# filter $1 over it.
tag_message_edit() {
  local sha
  sha="$(jq -r '.["refs/tags/tern-v1.4.0"].sha' "$FAKE_GH_STATE/refs.json")"
  jq --arg s "$sha" ".[\$s].message |= ($1)" "$FAKE_GH_STATE/tags.json" >"$work/t" && mv "$work/t" "$FAKE_GH_STATE/tags.json"
}

RELEASE="$(tern_decision 1.4.0)"

fresh
tern_build 1.4.0
run "fresh mint" 0 "minted the tag tern-v1.4.0 at $COMMIT in tern-dev/tern" mint
check "an annotated tag listing all five files of every artifact" minted_ok
check "one tag object, one ref" eval 'count_is "^POST .*/git/tags$" 1 && count_is "^POST .*/git/refs$" 1'
check "outputs created=true" eval '[ "$(output created)" = true ] && [ "$(output tag)" = tern-v1.4.0 ]'
run "re-run once minted" 0 "nothing to do" mint
check "writes nothing" no_writes
check "outputs created=false and the same sums" eval '[ "$(output created)" = false ] && minted_ok'

fresh
tern_build 1.4.0
FAKE_GH_FAIL='POST .*/git/tags$' run "the tag object fails" 1 "could not create the tag object" mint
run "re-run after it" 0 "minted the tag" mint
check "mints the tag" minted_ok
fresh
tern_build 1.4.0
FAKE_GH_FAIL='POST .*/git/refs$' run "the ref fails" 1 "could not create the tag tern-v1.4.0" mint
run "re-run after it (a stray tag object, no ref)" 0 "minted the tag" mint
check "mints the tag" minted_ok

# GitHub refusing the workflow's token the tag object or ref at a
# release commit whose workflow files differ from the default branch's.
for call in 'POST .*/git/refs$' 'POST .*/git/tags$'; do
  fresh
  tern_build 1.4.0
  FAKE_GH_FORBID="$call" run "GitHub refuses the token ($call)" 1 "workflow files that differ from the default branch's" mint
  check "one error, naming RELMAP_RELEASE_TOKEN and the Workflows permission" eval \
    '[ "$(grep -c "^::error" "$work/stderr")" = 1 ] && said "RELMAP_RELEASE_TOKEN" && said "Workflows read/write"'
  check "mints no tag" eval '[ "$(jq length "$FAKE_GH_STATE/refs.json")" = 0 ]'
  run "re-run with a token that may" 0 "minted the tag" mint
  check "mints the tag" minted_ok
done

fresh
tern_build 1.4.0
run "mint (to rebuild after)" 0 "" mint
tern_build 1.4.0 rebuilt
run "a rebuild with other digests" 1 "lists other digests than the files of tern 1.4.0: tern-1.4.0-aarch64-apple-darwin.tar.gz (built" mint
check "writes nothing" no_writes

fresh
tern_build 1.4.0
rm "$work/files/tern-docs-1.4.0.zip"
run "a file of an artifact missing" 1 "missing: tern-docs-1.4.0.zip" mint
check "calls nothing" eval '[ ! -s "$work/log" ]'
tern_build 1.4.0
echo sums >"$work/files/SHA256SUMS"
run "a SHA256SUMS beside the files is not a file of the release" 0 "minted the tag" mint

# A tag of that name that is not this release's.
for kind in lightweight elsewhere message files; do
  fresh
  tern_build 1.4.0
  run "mint (to replace by a $kind tag)" 0 "" mint
  sha="$(jq -r '.["refs/tags/tern-v1.4.0"].sha' "$FAKE_GH_STATE/refs.json")"
  case "$kind" in
    lightweight)
      echo '{"refs/tags/tern-v1.4.0":{"type":"commit","sha":"'"$COMMIT"'"}}' >"$FAKE_GH_STATE/refs.json"
      want="as a lightweight tag"
      ;;
    elsewhere)
      jq --arg s "$sha" '.[$s].object.sha = "6666666666666666666666666666666666666666"' "$FAKE_GH_STATE/tags.json" >"$work/t" && mv "$work/t" "$FAKE_GH_STATE/tags.json"
      want="points at commit 6666666666666666666666666666666666666666"
      ;;
    message)
      jq --arg s "$sha" '.[$s].message |= sub("^blake3:2222"; "blake3:9999")' "$FAKE_GH_STATE/tags.json" >"$work/t" && mv "$work/t" "$FAKE_GH_STATE/tags.json"
      want="says 'blake3:9999'"
      ;;
    files)
      jq --arg s "$sha" '.[$s].message |= sub("\n[^\n]*tern-docs[^\n]*"; "")' "$FAKE_GH_STATE/tags.json" >"$work/t" && mv "$work/t" "$FAKE_GH_STATE/tags.json"
      want="lists other files than tern 1.4.0 carries"
      ;;
  esac
  run "the tag exists: $kind" 1 "$want" mint
  check "writes nothing" no_writes
done

# The OCI lines: a tag minted before them stands, one with other
# digests is another build, and an archive that is no image layout has
# no digest to list.
fresh
tern_build 1.4.0
run "mint (to drop its OCI lines)" 0 "" mint
tag_message_edit 'sub("\n\noci [^\n]*\n$"; "\n")'
run "a tag minted before the OCI lines" 0 "minted before release-mint listed OCI manifest digests" mint
check "writes nothing, warns once and outputs the OCI lines built" eval \
  'no_writes && [ "$(grep -c "^::warning" "$work/stderr")" = 1 ] && [ "$(output_lines oci | wc -l)" -eq 1 ]'
fresh
tern_build 1.4.0
run "mint (to change its OCI digest)" 0 "" mint
tag_message_edit 'sub("oci sha256:[0-9a-f]+"; "oci sha256:\("0" * 64)")'
run "a tag listing another OCI digest" 1 "lists other OCI manifest digests than the image layouts of tern 1.4.0" mint
check "writes nothing" no_writes
fresh
tern_build 1.4.0
run "mint (to add a line after the OCI lines)" 0 "" mint
tag_message_edit '. + "signed-off: someone\n"'
run "a tag with a line that is no OCI line after the digests" 1 "no 'oci sha256:DIGEST  FILE' lines" mint
check "writes nothing" no_writes
fresh
tern_build 1.4.0
echo "not a layout" >"$work/files/tern-api-1.4.0.oci.tar"
run "an OCI archive that is no image layout" 1 "could not unpack .*tern-api-1.4.0.oci.tar" mint
check "calls nothing" eval '[ ! -s "$work/log" ]'

fresh
tern_build 1.4.0
RELEASE="$(tern_decision 1.4.0 published)"
run "a published decision with no tag" 1 "decide says tern 1.4.0 is published, but tern-dev/tern has no tag" mint
check "writes nothing" no_writes
RELEASE="$(tern_decision 1.4.0)"
run "mint (for the published decision)" 0 "" mint
RELEASE="$(tern_decision 1.4.0 published)"
run "a published decision with its tag" 0 "nothing to do" mint

# A release of no files (a source tag): its tag alone, listing nothing.
fresh
rm -rf "$work/files" && mkdir -p "$work/files"
RELEASE="$(tern_source_decision 1.4.0)"
run "a release of no files" 0 "minted the tag tern-v1.4.0" mint
check "an annotated tag whose message is the tag_message alone" eval \
  '[ "$(jq -r '"'"'.[] | .message'"'"' "$FAKE_GH_STATE/tags.json")" = blake3:2222 ] && [ -z "$(output sums)" ]'
run "re-run once minted" 0 "nothing to do" mint
check "writes nothing" no_writes
echo stray >"$work/files/stray.tar.gz"
run "a file beside a release of no files" 1 "unexpected: stray.tar.gz" mint
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
run "a release with files against a tag that lists none" 1 "lists other files than tern 1.4.0 carries" mint

# A download that matched no artifact: an empty files directory, for a
# release that names files.
fresh
RELEASE="$(tern_decision 1.4.0)"
rm -rf "$work/files" && mkdir -p "$work/files"
run "an empty download directory" 1 "$work/files holds no files, and should hold" mint
check "writes nothing" no_writes

RELEASE='{"decision":"none","line":"tern"}'
run "a none decision" 1 "not a release or published decision" mint
check "calls nothing" eval '[ ! -s "$work/log" ]'

finish
