#!/usr/bin/env bash
# Runs publish.sh against fake crane and fake-gh (../release-lib/fakes),
# with no network: the sample release's OCI image pushed fresh, a
# re-run after each of its writes fails, a re-run once pushed, a
# registry holding another build, channel tags that would move back,
# and the layout and tag checks that come before any write.
#
#   .github/actions/release-oci/test.sh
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

REF=ghcr.io/tern-dev/api
publish() {
  INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" "$here/publish.sh"
}
crane_writes() { count_is '^crane (push|tag) ' "$1"; }
at() { [ "$(jq -r --arg r "$REF" --arg t "$1" '.[$r][$t] // ""' "$FAKE_CRANE_STATE/tags.json")" = "$2" ]; }
prepare() {
  RELEASE="$(tern_decision "$1" release "$2")"
  tern_build "$1" "${3:-}"
  tern_mint
}

fresh
prepare 1.4.0 "latest 1"
digest="$(tern_image_digest 1.4.0)"
run "fresh push" 0 "pushed $REF:1.4.0 at $digest" publish
check "1.4.0, latest and 1 are the layout's manifest" eval 'at 1.4.0 "$digest" && at latest "$digest" && at 1 "$digest"'
check "one push, two tags by digest" eval 'crane_writes 3 && count_is "^crane tag $REF@$digest latest$" 1'
check "reports the docs site's unknown target kind" said "of kind cloudflare-pages, which no release action publishes: skipped"
run "re-run once pushed" 0 "is in the registry at $digest: not pushed again" publish
check "writes nothing" crane_writes 0

fresh
prepare 1.4.0 "latest 1"
FAKE_CRANE_FAIL='^crane push' run "the push fails" 1 "crane push of $REF:1.4.0 to ghcr failed" publish
check "the registry has nothing" eval 'at 1.4.0 ""'
run "re-run after it" 0 "pushed $REF:1.4.0" publish
check "pushes and tags" eval 'at 1.4.0 "$digest" && at latest "$digest" && at 1 "$digest"'
fresh
prepare 1.4.0 "latest 1"
FAKE_CRANE_FAIL='^crane tag .* 1$' run "the second channel tag fails" 1 "could not point $REF:1 at 1.4.0" publish
run "re-run after it" 0 "$REF:latest points at 1.4.0 already" publish
check "pushes nothing again, adds the one tag" eval 'crane_writes 1 && at 1 "$digest"'

# The registry holds 1.4.0 from another build.
fresh
prepare 1.4.0 "latest 1" other
run "push the other build" 0 "" publish
rm -rf "$FAKE_GH_STATE" && mkdir -p "$FAKE_GH_STATE"
prepare 1.4.0 "latest 1"
run "the registry has another build of the version" 1 "the registry holds other builds of tern 1.4.0: $REF:1.4.0 (the registry has sha256:" publish
check "writes nothing" crane_writes 0

# A patch of an older line: latest and 1 are at 1.5.0 already.
fresh
prepare 1.5.0 "latest 1"
newer="$(tern_image_digest 1.5.0)"
run "push 1.5.0" 0 "" publish
prepare 1.4.1 "latest 1"
older="$(tern_image_digest 1.4.1)"
run "push 1.4.1 after 1.5.0" 0 "$REF:latest points at 1.5.0, higher than 1.4.1: left there" publish
check "warns for both tags" said "::warning title=release-oci::$REF:1 points at 1.5.0"
check "pushes 1.4.1, the tags stay at 1.5.0" eval 'at 1.4.1 "$older" && at latest "$newer" && at 1 "$newer" && crane_writes 1'
# A channel tag at a lower version moves up.
prepare 1.5.1 "latest 1"
run "push 1.5.1" 0 "pointed $REF:latest at 1.5.1" publish
check "the tags move to 1.5.1" eval 'at latest "$(tern_image_digest 1.5.1)" && at 1 "$(tern_image_digest 1.5.1)"'

# Checks before any write.
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
run "the tag is not minted" 1 "is not minted in tern-dev/tern: run release-mint" publish
check "calls crane for nothing" eval 'count_is "^crane " 0'
tern_mint
tern_build 1.4.0 rebuilt
run "a rebuild the tag does not list" 1 "the files are not the build the tag was minted from" publish
check "calls crane for nothing" eval 'count_is "^crane " 0'

# A layout of two manifests is refused: by release-mint, which reads
# each layout's manifest digest into the tag, and by release-oci, for a
# tag minted before release-mint did (its message holds no OCI lines).
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
mkdir -p "$work/two" && tar -C "$work/two" -xf "$work/files/tern-api-1.4.0.oci.tar"
jq '.manifests += .manifests' "$work/two/index.json" >"$work/two/i" && mv "$work/two/i" "$work/two/index.json"
tar -C "$work/two" -cf "$work/files/tern-api-1.4.0.oci.tar" .
run "release-mint refuses a layout of two manifests" 1 "names 2 manifests" \
  env INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" "$here/../release-mint/mint.sh"
check "calls nothing" eval '[ ! -s "$work/log" ]'
(cd "$work/files" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum) >"$work/legacy.sums"
jq -n --rawfile sums "$work/legacy.sums" --arg c "$COMMIT" \
  '{tag: "tern-v1.4.0", message: ("blake3:2222\n\n" + $sums), object: $c, type: "commit"}' >"$work/legacy.json"
PATH="$work/bin:$PATH" gh api -X POST repos/tern-dev/tern/git/tags --input "$work/legacy.json" >"$work/legacy.tag"
jq -n --arg sha "$(jq -r .sha "$work/legacy.tag")" '{ref: "refs/tags/tern-v1.4.0", sha: $sha}' >"$work/legacy.ref"
PATH="$work/bin:$PATH" gh api -X POST repos/tern-dev/tern/git/refs --input "$work/legacy.ref" >/dev/null
run "a layout of two manifests under a tag minted before the OCI lines" 1 "names 2 manifests" publish
check "writes nothing" crane_writes 0

fresh
RELEASE="$(tern_decision 1.4.0 | jq -c 'del(.components[0].publish[] | select(.kind == "oci-image"))')"
tern_build 1.4.0
run "no oci-registry target" 0 "goes to an oci-registry target: nothing to do" publish
check "calls nothing" eval '[ ! -s "$work/log" ]'

# A download that matched no artifact: an empty files directory.
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
tern_mint
rm -rf "$work/files" && mkdir -p "$work/files"
run "an empty download directory" 1 "$work/files holds no files, and should hold" publish
check "calls crane for nothing" eval 'count_is "^crane " 0'

finish
