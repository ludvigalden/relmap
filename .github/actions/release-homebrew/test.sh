#!/usr/bin/env bash
# Runs publish.sh against fake-gh (../release-lib/fakes/gh), with no
# network: the sample release's formula written fresh into its tap, a
# re-run after the write fails and once written, a tap at a higher or a
# lower version, a formula changed meanwhile, and the checks that come
# before any write (the GitHub release published, the template's
# placeholders, the tap token).
#
#   .github/actions/release-homebrew/test.sh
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

TAP=tern-dev/homebrew-tap
KEY="$TAP/Formula/tern.rb"
cat >"$work/tern.rb.in" <<'TEMPLATE'
class Tern < Formula
  desc "Tern, the sample of the release actions' tests"
  homepage "https://tern.test"
  version "{{version}}"

  on_macos do
    url "{{url:aarch64-apple-darwin}}"
    sha256 "{{sha256:aarch64-apple-darwin}}"
  end
  on_linux do
    url "{{url:x86_64-unknown-linux-gnu}}"
    sha256 "{{sha256:x86_64-unknown-linux-gnu}}"
  end

  def install
    bin.install "tern"
  end
end
TEMPLATE
TEMPLATE="$work/tern.rb.in"

publish() {
  GH_TOKEN=workflow-token INPUT_TAP_TOKEN=tap-token INPUT_RELEASE="$RELEASE" \
    INPUT_TEMPLATE="$TEMPLATE" "$here/publish.sh"
}
puts() { count_is "^PUT repos/$TAP/contents/" "$1"; }
formula() { jq -j --arg k "$KEY" '.[$k].content // "" | @base64d' "$FAKE_GH_STATE/contents.json"; }
formula_version() { formula | sed -n 's/^  version "\(.*\)"$/\1/p'; }
# The release $1 built, staged, minted and published on GitHub, as the
# pipeline does before the tap.
github_release() {
  RELEASE="$(tern_decision "$1")"
  tern_build "$1"
  for step in stage mint publish; do
    if [ "$step" = mint ]; then
      tern_mint || return 1
    else
      PATH="$work/bin:$PATH" INPUT_STEP="$step" INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" \
        "$here/../release-github/publish.sh" 2>"$work/gh.err" || { cat "$work/gh.err"; return 1; }
    fi
  done
}
# The formula is the template rendered for $1: its version, and each
# platform's release asset url and the sha256 the tag lists.
rendered_ok() {
  local v="$1" linux darwin
  linux="$(sha256sum "$work/files/tern-$v-x86_64-unknown-linux-gnu.tar.gz" | cut -d' ' -f1)"
  darwin="$(sha256sum "$work/files/tern-$v-aarch64-apple-darwin.tar.gz" | cut -d' ' -f1)"
  sed -e "s|{{version}}|$v|" \
    -e "s|{{url:aarch64-apple-darwin}}|https://github.com/tern-dev/tern/releases/download/tern-v$v/tern-$v-aarch64-apple-darwin.tar.gz|" \
    -e "s|{{sha256:aarch64-apple-darwin}}|$darwin|" \
    -e "s|{{url:x86_64-unknown-linux-gnu}}|https://github.com/tern-dev/tern/releases/download/tern-v$v/tern-$v-x86_64-unknown-linux-gnu.tar.gz|" \
    -e "s|{{sha256:x86_64-unknown-linux-gnu}}|$linux|" "$TEMPLATE" >"$work/want.rb"
  formula | cmp -s - "$work/want.rb"
}

fresh
github_release 1.4.0
run "fresh formula" 0 "wrote Formula/tern.rb of $TAP for 1.4.0" publish
check "the formula is the template rendered for 1.4.0" rendered_ok 1.4.0
check "one commit, with the tap token; the release read with the workflow's" eval \
  'puts 1 && grep -q "^PUT repos/$TAP/contents/Formula/tern.rb token=tap-token$" "$work/tokens" && grep -q "^GET repos/tern-dev/tern/releases.* token=workflow-token$" "$work/tokens"'
check "the commit message names the formula and version" eval '[ "$(jq -r --arg k "$KEY" ".[\$k].message" "$FAKE_GH_STATE/contents.json")" = "tern 1.4.0" ]'
check "reports the docs site's unknown target kind" said "of kind cloudflare-pages, which no release action publishes: skipped"
run "re-run once written" 0 "is the formula of 1.4.0 already" publish
check "writes nothing" puts 0

fresh
github_release 1.4.0
FAKE_GH_FAIL='^PUT ' run "the commit fails" 1 "could not write Formula/tern.rb of $TAP" publish
run "re-run after it" 0 "wrote Formula/tern.rb" publish
check "the formula is 1.4.0's" rendered_ok 1.4.0

# A tap at a higher version, then a lower one.
fresh
github_release 1.5.0
run "the formula of 1.5.0" 0 "" publish
github_release 1.4.1
run "1.4.1 after 1.5.0" 0 "is the formula of 1.5.0, higher than 1.4.1: left there" publish
check "warns" said "::warning title=release-homebrew::Formula/tern.rb of $TAP is the formula of 1.5.0"
check "writes nothing, the tap stays at 1.5.0" eval 'puts 0 && [ "$(formula_version)" = 1.5.0 ]'
github_release 1.5.1
run "1.5.1 after 1.5.0" 0 "wrote Formula/tern.rb of $TAP for 1.5.1 (it was 1.5.0)" publish
check "the formula is 1.5.1's" rendered_ok 1.5.1

# The same version from a changed template is written again.
sed 's/desc "Tern, /desc "Tern (changed), /' "$work/tern.rb.in" >"$work/tern2.rb.in"
TEMPLATE="$work/tern2.rb.in" run "the template changed" 0 "wrote Formula/tern.rb" publish
check "one commit" puts 1
TEMPLATE="$work/tern.rb.in"

# A formula that changed between the read and the write.
cat >"$work/bin/gh.race" <<RACE
#!/usr/bin/env bash
case "\$*" in
  *"-X PUT"*) jq --arg k "$KEY" '.[\$k].sha = "raced"' "$FAKE_GH_STATE/contents.json" >"$work/c" && mv "$work/c" "$FAKE_GH_STATE/contents.json" ;;
esac
exec "$fakes/gh" "\$@"
RACE
chmod +x "$work/bin/gh.race"
rm "$work/bin/gh" && mv "$work/bin/gh.race" "$work/bin/gh"
sed 's/desc "Tern, /desc "Tern (changed again), /' "$work/tern.rb.in" >"$work/tern3.rb.in"
TEMPLATE="$work/tern3.rb.in" run "the formula changed meanwhile" 1 "HTTP 409" publish
rm "$work/bin/gh" && ln -s "$fakes/gh" "$work/bin/gh"

# Checks before any write.
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
tern_mint
run "the GitHub release is not published" 1 "the GitHub release tern-v1.4.0 of tern-dev/tern is not published" publish
check "writes nothing" puts 0
fresh
github_release 1.4.0
run "no tap token" 1 "the tap-token input is empty" env INPUT_TAP_TOKEN= INPUT_RELEASE="$RELEASE" INPUT_TEMPLATE="$TEMPLATE" "$here/publish.sh"
check "calls nothing" eval '[ ! -s "$work/log" ]'
sed 's/{{url:aarch64-apple-darwin}}/{{url:aarch64-apple-ios}}/' "$work/tern.rb.in" >"$work/bad.rb.in"
TEMPLATE="$work/bad.rb.in" run "a placeholder of no platform" 1 "placeholders the tap tap has no value for: {{url:aarch64-apple-ios}}" publish
check "writes nothing" puts 0
grep -v '{{version}}' "$work/tern.rb.in" >"$work/bad.rb.in"
TEMPLATE="$work/bad.rb.in" run "a template without the version" 1 "has no {{version}}" publish
sed 's/  version "{{version}}"/  # {{version}}/' "$work/tern.rb.in" >"$work/bad.rb.in"
TEMPLATE="$work/bad.rb.in" run "a template without a version stanza" 1 'declares no version "1.4.0" stanza' publish
check "writes nothing" puts 0
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
run "the tag is not minted" 1 "is not minted in tern-dev/tern: run release-mint" publish

finish
