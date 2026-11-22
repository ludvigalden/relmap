#!/usr/bin/env bash
# Runs targets.sh on the sample release of ../release-lib, with no
# network: the full sample, a release of source tags alone, both at
# once, no decisions, taps of two owners, and input it must refuse.
#
#   .github/actions/release-targets/test.sh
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

targets() {
  INPUT_RELEASES="$RELEASES" "$here/targets.sh"
}
is() { [ "$(output "$1")" = "$2" ]; }
every_kind() {
  local kind
  for kind in github-release npm-registry oci-registry object-store homebrew-tap; do
    is "$kind" "$1" || return 1
  done
}
registries() { awk '/^oci-registries<</ { on = 1; next } on && /^EOF_/ { on = 0 } on' "$work/output"; }

RELEASES="$(tern_decision 1.4.0)"
run "the sample release" 0 "ship 5 file(s) to cloudflare-pages github-release homebrew-tap npm-registry object-store oci-registry" targets
check "five files, to every known kind" eval 'is files 5 && every_kind true'
check "its registry and its tap" eval \
  '[ "$(registries)" = ghcr.io ] && is tap-owner tern-dev && is tap-repositories homebrew-tap'

RELEASES="$(tern_source_decision 1.4.0)"
run "a release of source tags alone" 0 "ship 0 file(s)" targets
check "no file, to no kind" eval 'is files 0 && every_kind false && [ -z "$(registries)" ] && is tap-owner ""'

RELEASES="$(jq -nc --argjson a "$(tern_source_decision 1.3.0 published)" --argjson b "$(tern_decision 1.4.0)" '[$a, $b]')"
run "a published source tag and a release" 0 "2 decision(s) ship 5 file(s)" targets
check "what the release ships" eval 'is files 5 && every_kind true'

RELEASES='[]'
run "no decisions" 0 "0 decision(s) ship 0 file(s)" targets
check "no file, to no kind" eval 'is files 0 && every_kind false'

RELEASES="$(tern_decision 1.4.0 | jq -c '.components[0].publish[1].targets += [{name: "tap2", kind: "homebrew-tap", repo: "other/homebrew-tap", formula: "tern"}]')"
run "taps of two owners" 1 "belong to several owners" targets

RELEASES='not json'
run "input that is not JSON" 1 "is not JSON" targets
RELEASES='{"decision":"none","line":"tern"}'
run "a none decision" 1 "other than release or published decisions" targets

finish
