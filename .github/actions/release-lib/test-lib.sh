# shellcheck shell=bash disable=SC2034,SC2154
# What the release actions' test.sh scripts share: the fakes on PATH,
# a sample release of every target kind, its built files, and the
# case runner. Sourced by a test.sh after it sets `here`.
#
# The sample is the line tern of decide's schema 3 contract: a CLI
# tarball for two platforms (to a GitHub release, a Homebrew tap and
# three object stores), an npm package, an OCI image, and a docs site
# going to a kind no release action knows.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

fakes="$(cd "$here/../release-lib/fakes" && pwd)"
lib="$(cd "$here/../release-lib" && pwd)"
work="$(mktemp -d)"
# KEEP_WORK=1 keeps the scratch directory, to look at a failed case.
trap '[ -n "${KEEP_WORK:-}" ] && echo "kept $work" >&2 || rm -rf "$work"' EXIT
mkdir -p "$work/bin"
# A fake that cannot run would let the real tool on PATH answer, and
# write to a real registry: stop before any case.
for fake in gh npm crane aws gcloud az; do
  [ -x "$fakes/$fake" ] || { echo "the fake $fakes/$fake is not executable" >&2; exit 2; }
  ln -s "$fakes/$fake" "$work/bin/$fake"
done

COMMIT=5555555555555555555555555555555555555555
export GITHUB_REPOSITORY=tern-dev/tern
export FAKE_GH_STATE="$work/state/gh"
export FAKE_NPM_STATE="$work/state/npm"
export FAKE_CRANE_STATE="$work/state/crane"
export FAKE_STORE_STATE="$work/state/store"
# Every fake logs to the one file, a line per call.
export FAKE_GH_LOG="$work/log" FAKE_NPM_LOG="$work/log" FAKE_CRANE_LOG="$work/log" FAKE_STORE_LOG="$work/log"
export FAKE_GH_TOKENS="$work/tokens"
export GITHUB_OUTPUT="$work/output"

# A decision of the sample: tern $1 (default 1.4.0) as decision $2
# (default release), with the channel tags $3 (default "latest 1").
tern_decision() {
  local v="${1:-1.4.0}" word="${2:-release}" tags="${3-latest 1}"
  jq -nc --arg v "$v" --arg word "$word" --arg c "$COMMIT" --arg tags "$tags" '
    ($tags | split(" ") | map(select(length > 0))) as $tags
    | {decision: $word, line: "tern", channel: "stable", version: $v,
       tag: "tern-v\($v)", build_commit: $c, at_head: false,
       identity: "blake3:1111", tag_message: "blake3:2222",
       release: "changelog/releases/2026/11/22/tern-\($v).kdl",
       order: ["cli-tarball", "runtime-npm", "api-image", "docs-site"],
       components: [{component: "tools-tern", record: "changelog/versions/tools-tern/\($v).json",
         identity: "blake3:3333",
         publish: [
           {artifact: "docs-site", kind: "site", package: null, checksum: null, version_embedded: false,
            files: [{platform: null, name: "tern-docs-\($v).zip"}],
            targets: [{name: "pages", kind: "cloudflare-pages"}]},
           {artifact: "cli-tarball", kind: "tarball", package: null, checksum: "sha256", version_embedded: true,
            files: [{platform: "x86_64-unknown-linux-gnu", name: "tern-\($v)-x86_64-unknown-linux-gnu.tar.gz"},
                    {platform: "aarch64-apple-darwin", name: "tern-\($v)-aarch64-apple-darwin.tar.gz"}],
            targets: [
              {name: "github", kind: "github-release", repo: "tern-dev/tern"},
              {name: "tap", kind: "homebrew-tap", repo: "tern-dev/homebrew-tap", formula: "tern"},
              {name: "dist", kind: "object-store", url: "s3://tern-dist/releases",
               objects: [{file: "tern-\($v)-x86_64-unknown-linux-gnu.tar.gz", key: "tern/\($v)/tern-\($v)-x86_64-unknown-linux-gnu.tar.gz"},
                         {file: "tern-\($v)-aarch64-apple-darwin.tar.gz", key: "tern/\($v)/tern-\($v)-aarch64-apple-darwin.tar.gz"}]},
              {name: "mirror-gs", kind: "object-store", url: "gs://tern-mirror/",
               objects: [{file: "tern-\($v)-x86_64-unknown-linux-gnu.tar.gz", key: "tern/\($v)/linux.tar.gz"}]},
              {name: "mirror-az", kind: "object-store", url: "https://ternstore.blob.core.windows.net/releases/tern",
               objects: [{file: "tern-\($v)-aarch64-apple-darwin.tar.gz", key: "\($v)/darwin.tar.gz"}]}]},
           {artifact: "runtime-npm", kind: "npm-tarball", package: "@tern/runtime", checksum: null, version_embedded: true,
            files: [{platform: null, name: "tern-runtime-\($v).tgz"}],
            targets: [{name: "npm", kind: "npm-registry", access: "public", channel_tags: $tags}]},
           {artifact: "api-image", kind: "oci-image", package: "tern-api", checksum: null, version_embedded: true,
            files: [{platform: null, name: "tern-api-\($v).oci.tar"}],
            targets: [{name: "ghcr", kind: "oci-registry", registry: "ghcr.io", repository: "tern-dev/api", channel_tags: $tags}]}]}]}'
}

# A decision of tern $1 (default 1.4.0) as decision $2 (default
# release) whose one artifact is a source tag: it names no files, so
# the tag is the whole release.
tern_source_decision() {
  tern_decision "${1:-1.4.0}" "${2:-release}" | jq -c '.order = ["source"]
    | .components[0].publish = [{artifact: "source", kind: "source-tag", package: null,
        checksum: null, version_embedded: true, files: [],
        targets: [{name: "github", kind: "github-release", repo: "tern-dev/tern"}]}]'
}

# The built files of tern $1 in $work/files, their content salted with
# $2 so a rebuild can differ; built byte for byte the same otherwise.
tern_build() {
  local v="$1" salt="${2:-}" dir="$work/files" layout hex
  rm -rf "$dir" "$work/build"
  mkdir -p "$dir" "$work/build/package" "$work/build/layout/blobs/sha256"
  echo "tern $v linux $salt" >"$dir/tern-$v-x86_64-unknown-linux-gnu.tar.gz"
  echo "tern $v darwin $salt" >"$dir/tern-$v-aarch64-apple-darwin.tar.gz"
  echo "docs $v" >"$dir/tern-docs-$v.zip"
  jq -n --arg v "$v" --arg s "$salt" '{name: "@tern/runtime", version: $v, description: $s}' \
    >"$work/build/package/package.json"
  tar -C "$work/build" --mtime=@0 --owner=0 --group=0 --numeric-owner --sort=name -cf - package |
    gzip -n >"$dir/tern-runtime-$v.tgz"
  layout="$work/build/layout"
  jq -nc --arg v "$v" --arg s "$salt" '{schemaVersion: 2, mediaType: "application/vnd.oci.image.manifest.v1+json",
    annotations: {"org.opencontainers.image.version": $v, salt: $s}}' >"$work/build/manifest.json"
  hex="$(sha256sum "$work/build/manifest.json" | cut -d' ' -f1)"
  cp "$work/build/manifest.json" "$layout/blobs/sha256/$hex"
  echo '{"imageLayoutVersion":"1.0.0"}' >"$layout/oci-layout"
  jq -nc --arg d "sha256:$hex" '{schemaVersion: 2, manifests: [{mediaType: "application/vnd.oci.image.manifest.v1+json", digest: $d, size: 1}]}' \
    >"$layout/index.json"
  tar -C "$layout" --mtime=@0 --owner=0 --group=0 --numeric-owner --sort=name -cf "$dir/tern-api-$v.oci.tar" .
}

# The OCI manifest digest of the built tern $1.
tern_image_digest() {
  local dir="$work/peek"
  rm -rf "$dir"
  mkdir -p "$dir"
  tar -C "$dir" -xf "$work/files/tern-api-$1.oci.tar"
  jq -r '.manifests[0].digest' "$dir/index.json"
}

# Mints the tag of $RELEASE from $work/files with release-mint.
tern_mint() {
  PATH="$work/bin:$PATH" INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" \
    "$here/../release-mint/mint.sh" >/dev/null 2>"$work/mint.err" || {
    sed 's/^/  mint| /' "$work/mint.err"
    return 1
  }
}

fresh() {
  rm -rf "$work/state" "$work/output"
  mkdir -p "$FAKE_GH_STATE" "$FAKE_NPM_STATE" "$FAKE_CRANE_STATE" "$FAKE_STORE_STATE"
  : >"$work/output"
}

failures=0
# run NAME EXPECT_EXIT PATTERN COMMAND...: one run of COMMAND with the
# fakes first on PATH; PATTERN (a grep pattern, or empty) must be in
# its stderr.
run() {
  local name="$1" expect="$2" pattern="$3" status=0
  shift 3
  : >"$work/log"
  : >"$work/tokens"
  : >"$work/output"
  PATH="$work/bin:$PATH" "$@" >"$work/stdout" 2>"$work/stderr" || status=$?
  verdict=ok
  if [ "$status" != "$expect" ]; then
    verdict="FAIL (exit $status, want $expect)"
  elif [ -n "$pattern" ] && ! grep -q -- "$pattern" "$work/stderr"; then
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

finish() {
  if [ "$failures" -gt 0 ]; then
    echo "$failures check(s) failed"
    exit 1
  fi
  echo "every case passed"
}

calls() { grep -Ec -- "$1" "$work/log" || true; }
count_is() { [ "$(calls "$1")" = "$2" ]; }
said() { grep -q -- "$1" "$work/stderr"; }
# The value of the step output $1 of the last run.
output() {
  awk -v k="$1" 'index($0, k "=") == 1 { print substr($0, length(k) + 2) }' "$work/output"
}
