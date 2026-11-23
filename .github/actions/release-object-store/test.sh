#!/usr/bin/env bash
# Runs publish.sh against fake aws, gcloud and az and fake-gh
# (../release-lib/fakes), with no network: the sample release's objects
# uploaded fresh to an S3, a Cloud Storage and an Azure Blob store, a
# re-run after an upload fails in each, a re-run once uploaded, objects
# of another digest or with no digest, one that appears between the
# probe and the upload, and the checks that come before any write.
#
#   .github/actions/release-object-store/test.sh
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
uploads() { count_is '^(aws s3api put-object|gcloud storage cp|az storage blob upload) ' "$1"; }
S3="$FAKE_STORE_STATE/s3/tern-dist/releases/tern/1.4.0"
GS="$FAKE_STORE_STATE/gs/tern-mirror/tern/1.4.0/linux.tar.gz"
AZ="$FAKE_STORE_STATE/az/ternstore/releases/tern/1.4.0/darwin.tar.gz"
LINUX=tern-1.4.0-x86_64-unknown-linux-gnu.tar.gz
DARWIN=tern-1.4.0-aarch64-apple-darwin.tar.gz
# The object $1 is the built file $2, with its sha256 as metadata.
holds() {
  cmp -s "$1" "$work/files/$2" &&
    [ "$(jq -r .sha256 "$1.meta.json")" = "$(sha256sum "$work/files/$2" | cut -d' ' -f1)" ]
}
all_there() {
  holds "$S3/$LINUX" "$LINUX" && holds "$S3/$DARWIN" "$DARWIN" && holds "$GS" "$LINUX" && holds "$AZ" "$DARWIN"
}

RELEASE="$(tern_decision 1.4.0)"

fresh
tern_build 1.4.0
tern_mint
run "fresh upload" 0 "uploaded $LINUX to s3://tern-dist/releases/tern/1.4.0/$LINUX" publish
check "four objects in three clouds, each with its sha256" all_there
check "create-only uploads" eval 'count_is "put-object .* --if-none-match \*" 2 && count_is "gcloud storage cp .* --if-generation-match=0" 1 && count_is "az storage blob upload .* --if-none-match \*" 1'
check "the Azure blob and the Cloud Storage object are addressed by their urls" eval \
  'said "uploaded $DARWIN to https://ternstore.blob.core.windows.net/releases/tern/1.4.0/darwin.tar.gz" && said "gs://tern-mirror/tern/1.4.0/linux.tar.gz"'
check "reports the docs site's unknown target kind" said "of kind cloudflare-pages, which no release action publishes: skipped"
run "re-run once uploaded" 0 "holds $LINUX already: not uploaded again" publish
check "uploads nothing" uploads 0

for fail in 'put-object .*darwin' 'gcloud storage cp' 'az storage blob upload'; do
  fresh
  tern_build 1.4.0
  tern_mint
  FAKE_STORE_FAIL="$fail" run "an upload fails ($fail)" 1 "could not upload" publish
  run "re-run after it" 0 "" publish
  check "every object is there" all_there
done

# Another object where one goes, or one that says nothing of itself.
for kind in digest none; do
  fresh
  tern_build 1.4.0
  tern_mint
  mkdir -p "$(dirname "$GS")"
  echo other >"$GS"
  case "$kind" in
    digest)
      echo '{"sha256":"0000"}' >"$GS.meta.json"
      want="gs://tern-mirror/tern/1.4.0/linux.tar.gz (sha256 0000, $LINUX is"
      ;;
    none)
      echo '{}' >"$GS.meta.json"
      want="gs://tern-mirror/tern/1.4.0/linux.tar.gz (an object with no sha256 metadata)"
      ;;
  esac
  run "an object of another $kind" 1 "$want" publish
  check "uploads nothing, the object stays" eval 'uploads 0 && [ "$(cat "$GS")" = other ]'
done

# An object that appears after the probe: the precondition keeps it.
fresh
tern_build 1.4.0
tern_mint
rm "$work/bin/aws"
cat >"$work/bin/aws" <<RACE
#!/usr/bin/env bash
case "\$*" in
  *put-object*darwin*)
    mkdir -p "$S3" && echo racer >"$S3/$DARWIN" && echo '{"sha256":"race"}' >"$S3/$DARWIN.meta.json" ;;
esac
exec "$fakes/aws" "\$@"
RACE
chmod +x "$work/bin/aws"
run "an object appears between the probe and the upload" 1 "appeared while this run uploaded it" publish
check "the racer's object stays" eval '[ "$(cat "$S3/$DARWIN")" = racer ]'
rm "$work/bin/aws"
ln -s "$fakes/aws" "$work/bin/aws"

# Checks before any write.
fresh
tern_build 1.4.0
run "the tag is not minted" 1 "is not minted in tern-dev/tern: run release-mint" publish
check "calls no cloud" eval 'count_is "^(aws|gcloud|az) " 0'
tern_mint
tern_build 1.4.0 rebuilt
run "a rebuild the tag does not list" 1 "the files are not the build the tag was minted from" publish
check "calls no cloud" eval 'count_is "^(aws|gcloud|az) " 0'

fresh
tern_build 1.4.0
RELEASE="$(tern_decision 1.4.0 | jq -c '(.components[0].publish[].targets[] | select(.name == "dist") | .url) = "ftp://tern-dist/releases"')"
tern_mint
run "a url of no known scheme" 1 "the object store url ftp://tern-dist/releases is none of" publish
check "uploads nothing" uploads 0
RELEASE="$(tern_decision 1.4.0 | jq -c '(.components[0].publish[].targets[] | select(.name == "dist") | .objects[0].file) = "tern-docs-1.4.0.zip"')"
run "an object of a file the target's artifacts do not deliver" 1 "which no artifact of tern 1.4.0 delivers to dist" publish
check "calls no cloud" eval 'count_is "^(aws|gcloud|az) " 0'
RELEASE="$(tern_decision 1.4.0)"
run "only the target named" 0 "" env INPUT_TARGET=mirror-az INPUT_RELEASE="$RELEASE" INPUT_FILES="$work/files" "$here/publish.sh"
check "uploads the one Azure blob" eval 'uploads 1 && holds "$AZ" "$DARWIN"'

# A download that matched no artifact: an empty files directory.
fresh
RELEASE="$(tern_decision 1.4.0)"
tern_build 1.4.0
tern_mint
rm -rf "$work/files" && mkdir -p "$work/files"
run "an empty download directory" 1 "$work/files holds no files, and should hold" publish
check "calls no cloud" eval 'count_is "^(aws|gcloud|az) " 0'

finish
