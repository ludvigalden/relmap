#!/usr/bin/env bash
# Runs publish.sh against fake npm and fake-gh (../release-lib/fakes),
# with no network: the sample release's npm package published fresh, a
# re-run after each of its writes fails, a re-run once published, a
# registry holding another build, channel tags that would move back,
# and the tarball and tag checks that come before any write.
#
#   .github/actions/release-npm/test.sh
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

publish() {
  INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" "$here/publish.sh"
}
npm_writes() { count_is '^npm (publish|dist-tag) ' "$1"; }
tags_are() { [ "$(jq -c '.["@tern/runtime"] // {}' "$FAKE_NPM_STATE/dist-tags.json")" = "$1" ]; }
has_version() { [ -f "$FAKE_NPM_STATE/tarballs/@tern+runtime@$1.tgz" ]; }
same_bytes() { cmp -s "$FAKE_NPM_STATE/tarballs/@tern+runtime@$1.tgz" "$work/files/tern-runtime-$1.tgz"; }
# A release of version $1 with channel tags $2, built and minted.
prepare() {
  RELEASE="$(tern_decision "$1" release "$2")"
  tern_build "$1"
  tern_mint
}

fresh
prepare 1.4.0 "latest 1"
run "fresh publish" 0 "published @tern/runtime@1.4.0 to npm under the tag latest" publish
check "the registry has the tarball byte for byte" same_bytes 1.4.0
check "latest and 1 point at 1.4.0" tags_are '{"latest":"1.4.0","1":"1.4.0"}'
check "publishes with --access public --tag latest, no --provenance outside Actions" eval \
  'count_is "^npm publish .*tern-runtime-1.4.0.tgz --tag latest --access public$" 1'
check "one publish, one dist-tag add" eval 'npm_writes 2 && count_is "^npm dist-tag add @tern/runtime@1.4.0 1$" 1'
check "reports the docs site's unknown target kind" said "the target pages of kind cloudflare-pages, which no release action publishes: skipped"
run "re-run once published" 0 "in the registry with this tarball's integrity: not published again" publish
check "writes nothing" npm_writes 0

fresh
prepare 1.4.0 "latest 1"
ACTIONS_ID_TOKEN_REQUEST_URL=https://token.test INPUT_REPOSITORY_PRIVATE=false \
  run "public repository with an OIDC token" 0 "published" publish
check "publishes with --provenance" eval 'count_is "^npm publish .* --provenance$" 1'

fresh
prepare 1.4.0 "latest 1"
ACTIONS_ID_TOKEN_REQUEST_URL=https://token.test INPUT_REPOSITORY_PRIVATE=true \
  run "private repository with an OIDC token" 0 "the repository is private: publishing without --provenance" publish
check "publishes without --provenance" eval 'count_is "^npm publish " 1 && count_is "--provenance" 0'

fresh
prepare 1.4.0 "latest 1"
ACTIONS_ID_TOKEN_REQUEST_URL=https://token.test \
  run "unknown visibility with an OIDC token" 0 "the repository's visibility is unknown: publishing without --provenance" publish
check "publishes without --provenance" eval 'count_is "^npm publish " 1 && count_is "--provenance" 0'

fresh
prepare 1.4.0 "latest 1"
ACTIONS_ID_TOKEN_REQUEST_URL=https://token.test INPUT_REPOSITORY_PRIVATE=false INPUT_PROVENANCE=false \
  run "provenance false with an OIDC token" 0 "published" publish
check "publishes without --provenance" eval 'count_is "^npm publish " 1 && count_is "--provenance" 0'

fresh
prepare 1.4.0 "latest 1"
ACTIONS_ID_TOKEN_REQUEST_URL=https://token.test INPUT_REPOSITORY_PRIVATE=true INPUT_PROVENANCE=true \
  run "provenance true in a private repository" 0 "published" publish
check "publishes with --provenance as told" eval 'count_is "^npm publish .* --provenance$" 1'

fresh
prepare 1.4.0 "latest 1"
INPUT_PROVENANCE=true run "provenance true without an OIDC token" 1 "provenance is true, but the job has no OIDC token: give it the permission id-token: write" publish
check "calls npm for nothing" eval 'count_is "^npm " 0'

fresh
prepare 1.4.0 "latest 1"
INPUT_PROVENANCE=yes run "a provenance that is not auto, true or false" 1 "the provenance input is yes, not auto, true or false" publish
check "calls npm for nothing" eval 'count_is "^npm " 0'

fresh
prepare 1.4.0 "latest 1"
FAKE_NPM_FAIL='^npm publish' run "npm publish fails" 1 "npm publish of @tern/runtime@1.4.0 to npm failed" publish
check "nothing is in the registry" eval '! has_version 1.4.0'
run "re-run after it" 0 "published @tern/runtime@1.4.0" publish
check "publishes" eval 'same_bytes 1.4.0 && tags_are '"'"'{"latest":"1.4.0","1":"1.4.0"}'"'"
fresh
prepare 1.4.0 "latest 1"
FAKE_NPM_FAIL='^npm dist-tag add' run "the dist-tag fails" 1 "could not point the dist-tag 1 of @tern/runtime at 1.4.0" publish
run "re-run after it" 0 "pointed the dist-tag 1 of @tern/runtime at 1.4.0" publish
check "publishes nothing again, adds the one tag" eval 'npm_writes 1 && tags_are '"'"'{"latest":"1.4.0","1":"1.4.0"}'"'"

# The registry holds 1.4.0 from another build.
fresh
prepare 1.4.0 "latest 1"
tern_build 1.4.0 other
"$fakes/npm" publish "$work/files/tern-runtime-1.4.0.tgz" --tag latest >/dev/null
tern_build 1.4.0
run "the registry has another build of the version" 1 "the registry holds other builds of tern 1.4.0: @tern/runtime@1.4.0 (the registry has sha512-" publish
check "writes nothing" npm_writes 0

# A patch of an older line: latest and 1 are at 1.5.0 already.
fresh
prepare 1.5.0 "latest 1"
run "publish 1.5.0" 0 "" publish
prepare 1.4.1 "latest 1"
run "publish 1.4.1 after 1.5.0" 0 "the dist-tag latest of @tern/runtime points at 1.5.0, higher than 1.4.1: left there" publish
check "warns for both tags" eval 'said "::warning title=release-npm::the dist-tag 1 of @tern/runtime points at 1.5.0"'
check "publishes under the parking tag, which goes again" eval \
  'count_is "^npm publish .* --tag relmap-publishing" 1 && count_is "^npm dist-tag rm @tern/runtime relmap-publishing$" 1'
check "the tags stay at 1.5.0" tags_are '{"latest":"1.5.0","1":"1.5.0"}'
check "1.4.1 is in the registry" same_bytes 1.4.1
FAKE_NPM_FAIL='dist-tag rm' prepare 1.4.2 "latest 1"
FAKE_NPM_FAIL='dist-tag rm' run "the parking tag's removal fails" 1 "could not remove the dist-tag relmap-publishing" publish
run "re-run removes it" 0 "removed the dist-tag relmap-publishing" publish
check "the tags stay at 1.5.0" tags_are '{"latest":"1.5.0","1":"1.5.0"}'

# A prerelease channel: next moves, latest is not named.
fresh
prepare 1.5.0 "latest"
run "publish 1.5.0" 0 "" publish
prepare 1.6.0-rc.1 "next"
run "publish 1.6.0-rc.1 to next" 0 "published @tern/runtime@1.6.0-rc.1 to npm under the tag next" publish
check "latest stays, next is the prerelease" tags_are '{"latest":"1.5.0","next":"1.6.0-rc.1"}'
prepare 1.6.0-beta.2 "next"
run "an older prerelease does not take next" 0 "points at 1.6.0-rc.1, higher than 1.6.0-beta.2" publish
check "next stays" tags_are '{"latest":"1.5.0","next":"1.6.0-rc.1"}'

# Checks before any write.
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
run "the tag is not minted" 1 "the tag tern-v1.4.0 of tern 1.4.0 is not minted in tern-dev/tern: run release-mint" publish
check "calls npm for nothing" eval 'count_is "^npm " 0'
tern_mint
tern_build 1.4.0 rebuilt
run "a rebuild the tag does not list" 1 "the files are not the build the tag was minted from" publish
check "calls npm for nothing" eval 'count_is "^npm " 0'
tern_build 1.4.0
jq -n '{name: "@tern/other", version: "1.4.0"}' >"$work/build/package/package.json"
tar -C "$work/build" -czf "$work/wrong.tgz" package
fresh
prepare 1.4.0 "latest"
cp "$work/wrong.tgz" "$work/files/tern-runtime-1.4.0.tgz"
RELEASE="$(tern_decision 1.4.0)"
rm -rf "$FAKE_GH_STATE" && mkdir -p "$FAKE_GH_STATE" && tern_mint
run "a tarball of another package" 1 "is the npm package @tern/other@1.4.0, not @tern/runtime@1.4.0" publish
check "writes nothing" npm_writes 0

fresh
RELEASE="$(tern_decision 1.4.0 | jq -c 'del(.components[0].publish[] | select(.kind == "npm-tarball"))')"
tern_build 1.4.0
run "no npm-registry target" 0 "goes to an npm-registry target: nothing to do" publish
check "calls nothing" eval '[ ! -s "$work/log" ]'

# A download that matched no artifact: an empty files directory.
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
tern_mint
rm -rf "$work/files" && mkdir -p "$work/files"
run "an empty download directory" 1 "$work/files holds no files, and should hold" publish
check "calls npm for nothing" eval 'count_is "^npm " 0'

finish
