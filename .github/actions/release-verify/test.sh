#!/usr/bin/env bash
# Runs verify.sh against every fake (../release-lib/fakes), with no
# network: the sample release published to all its targets by the
# release actions, then each target in turn missing a piece or holding
# something else, a release whose tag is not minted, and several
# decisions at once.
#
#   .github/actions/release-verify/test.sh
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

cat >"$work/tern.rb.in" <<'TEMPLATE'
class Tern < Formula
  version "{{version}}"
  on_macos do
    url "{{url:aarch64-apple-darwin}}"
    sha256 "{{sha256:aarch64-apple-darwin}}"
  end
  on_linux do
    url "{{url:x86_64-unknown-linux-gnu}}"
    sha256 "{{sha256:x86_64-unknown-linux-gnu}}"
  end
end
TEMPLATE

verify() {
  INPUT_RELEASES="$VERIFY" "$here/verify.sh"
}
no_writes() { count_is '^(POST|PATCH|PUT|DELETE) |^npm (publish|dist-tag)|^crane (push|tag)|put-object|storage cp|blob upload' 0; }
is() { [ "$(output "$1")" = "$2" ]; }

# Publishes tern $1 to every target, as a pipeline would: stage, mint,
# GitHub, npm, OCI, the object stores, and the tap last.
publish_all() {
  local v="$1" step
  RELEASE="$(tern_decision "$v")"
  tern_build "$v"
  for step in stage mint publish npm oci object-store homebrew; do
    case "$step" in
      mint) tern_mint ;;
      stage | publish)
        INPUT_STEP="$step" INPUT_FILES="$work/files" "$here/../release-github/publish.sh" ;;
      homebrew)
        INPUT_TAP_TOKEN=tap INPUT_TEMPLATE="$work/tern.rb.in" "$here/../release-homebrew/publish.sh" ;;
      *) INPUT_FILES="$work/files" "$here/../release-$step/publish.sh" ;;
    esac
  done
}
publish_quietly() {
  PATH="$work/bin:$PATH" INPUT_RELEASE="$(tern_decision "$1")" RELEASE="$(tern_decision "$1")" \
    publish_all "$1" >/dev/null 2>"$work/publish.err" || { cat "$work/publish.err"; return 1; }
}

fresh
publish_quietly 1.4.0
VERIFY="$(tern_decision 1.4.0 published)"
run "every target complete" 0 "complete: true" verify
check "outputs complete, nothing missing, nothing incomplete" eval \
  'is complete true && is missing "[]" && is incomplete "[]" && is conflicts "[]"'
check "the docs site's unknown kind is unverified, with a warning" eval \
  'is unverified "[\"pages\"]" && said "which release-verify cannot probe: not verified"'
check "probes every target" eval 'for t in github tap dist mirror-gs mirror-az npm ghcr; do said ": $t (.*) is complete" || return 1; done'
check "writes nothing" no_writes
check "downloads the npm tarball to compare it with the tag" eval 'count_is "^npm pack @tern/runtime@1.4.0 " 1'

# One target at a time misses a piece; publishing again would add it.
missing_case() {
  local name="$1" target="$2" pattern="$3"
  run "$name" 0 "$pattern" verify
  check "  only $target is missing, and the decision is incomplete" eval \
    "is complete false && is missing '[\"$target\"]' && [ \"\$(output incomplete | jq -c 'map([.version, .missing])')\" = '[[\"1.4.0\",[\"$target\"]]]' ]"
  check "  writes nothing" no_writes
}
snapshot() { rm -rf "$work/saved" && cp -a "$work/state" "$work/saved"; }
restore() { rm -rf "$work/state" && cp -a "$work/saved" "$work/state"; }
snapshot

jq 'map(.draft = true)' "$FAKE_GH_STATE/releases.json" >"$work/r" && mv "$work/r" "$FAKE_GH_STATE/releases.json"
missing_case "the GitHub release is a draft" github "the release of tern-v1.4.0 in tern-dev/tern is a draft"
restore
jq '.["tern-dev/homebrew-tap/Formula/tern.rb"].content |= (@base64d | sub("version \"1.4.0\""; "version \"1.3.0\"") | @base64)' \
  "$FAKE_GH_STATE/contents.json" >"$work/c" && mv "$work/c" "$FAKE_GH_STATE/contents.json"
missing_case "the tap is at an older version" tap "is the formula of 1.3.0"
restore
rm "$FAKE_STORE_STATE/gs/tern-mirror/tern/1.4.0/linux.tar.gz"
missing_case "a Cloud Storage object is not there" mirror-gs "gs://tern-mirror/tern/1.4.0/linux.tar.gz is not there"
restore
jq '.["@tern/runtime"]["1"] = "1.3.0"' "$FAKE_NPM_STATE/dist-tags.json" >"$work/t" && mv "$work/t" "$FAKE_NPM_STATE/dist-tags.json"
missing_case "an npm dist-tag at an older version" npm "the dist-tag 1 of @tern/runtime points at 1.3.0"
restore
rm "$FAKE_NPM_STATE/tarballs/@tern+runtime@1.4.0.tgz"
missing_case "the npm version is not there" npm "the npm registry has no @tern/runtime@1.4.0"
restore
jq '.["ghcr.io/tern-dev/api"] |= del(.latest)' "$FAKE_CRANE_STATE/tags.json" >"$work/t" && mv "$work/t" "$FAKE_CRANE_STATE/tags.json"
missing_case "an OCI channel tag is not there" ghcr "ghcr.io/tern-dev/api:latest is absent, not 1.4.0"
restore

# A tap and channel tags at a higher version are complete.
jq '.["tern-dev/homebrew-tap/Formula/tern.rb"].content |= (@base64d | sub("version \"1.4.0\""; "version \"1.5.0\"") | @base64)' \
  "$FAKE_GH_STATE/contents.json" >"$work/c" && mv "$work/c" "$FAKE_GH_STATE/contents.json"
jq '.["@tern/runtime"].latest = "1.5.0"' "$FAKE_NPM_STATE/dist-tags.json" >"$work/t" && mv "$work/t" "$FAKE_NPM_STATE/dist-tags.json"
run "the tap and a dist-tag at a higher version" 0 "complete: true" verify
restore

# Something else where a target holds the release: a person's to fix.
echo other >"$FAKE_STORE_STATE/az/ternstore/releases/tern/1.4.0/darwin.tar.gz"
echo '{"sha256":"0000"}' >"$FAKE_STORE_STATE/az/ternstore/releases/tern/1.4.0/darwin.tar.gz.meta.json"
run "an object of another digest" 1 "a target holds something other than its release" verify
check "names it in conflicts, and complete is false" eval 'is conflicts "[\"mirror-az\"]" && is complete false'
restore
id="$(jq -r '.[0].assets[] | select(.name == "tern-1.4.0-x86_64-unknown-linux-gnu.tar.gz") | .id' "$FAKE_GH_STATE/releases.json")"
jq --argjson id "$id" '(.[0].assets[] | select(.id == $id) | .digest) = "sha256:0000"' \
  "$FAKE_GH_STATE/releases.json" >"$work/r" && mv "$work/r" "$FAKE_GH_STATE/releases.json"
run "a published GitHub asset of another digest" 1 "does not carry what its tag lists" verify
check "names it in conflicts" eval 'is conflicts "[\"github\"]"'
restore
"$fakes/npm" dist-tag rm @tern/runtime latest >/dev/null
cp "$work/files/tern-docs-1.4.0.zip" "$FAKE_NPM_STATE/tarballs/@tern+runtime@1.4.0.tgz"
run "an npm tarball of another build" 1 "is not the file tern-runtime-1.4.0.tgz the tag lists" verify
restore
other_digest="sha256:$(printf '%064d' 0)"
jq --arg d "$other_digest" '.["ghcr.io/tern-dev/api"]["1.4.0"] = $d' "$FAKE_CRANE_STATE/tags.json" >"$work/t" &&
  mv "$work/t" "$FAKE_CRANE_STATE/tags.json"
run "an OCI version tag at another manifest than the tag lists" 1 "ghcr.io/tern-dev/api:1.4.0 is the manifest $other_digest; the tag tern-v1.4.0 lists sha256:" verify
check "names it in conflicts" eval 'is conflicts "[\"ghcr\"]"'
restore
# A tag minted before release-mint listed manifest digests: the image
# is checked for presence only, and said so.
sha="$(jq -r '.["refs/tags/tern-v1.4.0"].sha' "$FAKE_GH_STATE/refs.json")"
jq --arg s "$sha" '.[$s].message |= sub("\n\noci [^\n]*\n$"; "\n")' "$FAKE_GH_STATE/tags.json" >"$work/t" &&
  mv "$work/t" "$FAKE_GH_STATE/tags.json"
jq --arg d "$other_digest" '.["ghcr.io/tern-dev/api"]["1.4.0"] = $d | .["ghcr.io/tern-dev/api"].latest = $d | .["ghcr.io/tern-dev/api"]["1"] = $d' \
  "$FAKE_CRANE_STATE/tags.json" >"$work/t" && mv "$work/t" "$FAKE_CRANE_STATE/tags.json"
run "a tag without OCI lines" 0 "is checked for presence only" verify
check "the image is complete" eval 'is complete true && said ": ghcr (oci-registry) is complete"'
restore

# A target that cannot be asked fails the step: no verdict without a
# probe.
for probe in '^crane digest:could not ask the registry' '^npm view:could not ask the npm registry' \
  '^aws s3api head-object:could not look up s3://' '^gcloud storage objects describe:could not look up gs://'; do
  fail_on="${probe%%:*}"
  FAKE_NPM_FAIL="$fail_on" FAKE_CRANE_FAIL="$fail_on" FAKE_STORE_FAIL="$fail_on" \
    run "a probe that fails (${fail_on#^})" 1 "${probe#*:}" verify
  check "says nothing is complete" eval '[ -z "$(output complete)" ]'
done
FAKE_GH_FAIL='releases' run "GitHub that cannot be asked" 1 "could not list the releases" verify
check "says nothing is complete" eval '[ -z "$(output complete)" ]'

# A release decision whose tag is not minted: every known target misses
# it; several decisions at once.
RELEASE="$(tern_decision 1.5.0)"
VERIFY="$(jq -nc --argjson a "$(tern_decision 1.4.0 published)" --argjson b "$RELEASE" '[$a, $b]')"
run "a published and an unminted release" 0 "the tag tern-v1.5.0 is not minted in tern-dev/tern" verify
check "only 1.5.0 is incomplete, with every known target" eval \
  '[ "$(output incomplete | jq -c "map([.version, .decision, (.missing | sort)])")" = "[[\"1.5.0\",\"release\",[\"dist\",\"ghcr\",\"github\",\"mirror-az\",\"mirror-gs\",\"npm\",\"tap\"]]]" ]'
# A release of no files (a source tag) is complete once its tag is
# minted: its GitHub target gets the tag alone, no GitHub release.
fresh
VERIFY="$(tern_source_decision 1.4.0 published)"
run "a release of no files before its tag" 0 "the tag tern-v1.4.0 is not minted" verify
check "its target is missing" eval 'is complete false && is missing "[\"github\"]"'
rm -rf "$work/files" && mkdir -p "$work/files"
RELEASE="$(tern_source_decision 1.4.0)"
tern_mint
run "a release of no files once its tag is minted" 0 "complete: true" verify
check "asks for no GitHub release" eval 'count_is "releases" 0 && is unverified "[]"'

VERIFY='[]'
run "no decisions" 0 "complete: true" verify
check "outputs complete" eval 'is complete true && is incomplete "[]"'
VERIFY='{"decision":"none"}'
run "a none decision" 1 "not a release or published decision" verify

finish
