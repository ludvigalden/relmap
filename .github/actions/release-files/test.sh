#!/usr/bin/env bash
# Runs files.sh with no cache: the cache entries are directories under
# .relmap-files, as actions/cache/save leaves and restore brings them.
# Two build slots hand over the sample's files; then a missing slot, a
# file changed after its sum, one name built twice, and input files.sh
# must refuse.
#
#   .github/actions/release-files/test.sh
#
# Prints one line per case and exits nonzero when one fails.
#
# The conditions handed to check are single-quoted, expanded when it
# evals them.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../release-lib/test-lib.sh
. "$here/../release-lib/test-lib.sh"

# The job's working directory, where the cache entries live.
ws="$work/ws"
files() { (cd "$ws" && INPUT_DIR="$1" INPUT_SLOT="${2:-}" INPUT_COUNT="${3:-}" "$here/files.sh" "$4"); }
stage() { files "$1" "$2" "" stage; }
take() { files "$1" "" "$2" take; }
same() { cmp -s "$1" "$2"; }
listing() { (cd "$1" && find . -type f | LC_ALL=C sort | tr '\n' ' '); }

fresh_ws() {
  rm -rf "$ws" "$work/linux" "$work/darwin" "$work/out"
  mkdir -p "$ws" "$work/linux" "$work/darwin"
  tern_build 1.4.0
  # Two runners: the Linux one writes all but the macOS archive, the
  # macOS one that archive and the docs, which both can build.
  cp "$work/files"/* "$work/linux/"
  rm "$work/linux/tern-1.4.0-aarch64-apple-darwin.tar.gz"
  cp "$work/files/tern-1.4.0-aarch64-apple-darwin.tar.gz" "$work/files/tern-docs-1.4.0.zip" "$work/darwin/"
}

fresh_ws
run "slot 0 stages the Linux runner's files" 0 "staged 4 file(s) of build slot 0" stage "$work/linux" 0
check "its files and their sums" eval '[ "$(listing "$ws/.relmap-files/0")" = "./SHA256SUMS ./tern-1.4.0-x86_64-unknown-linux-gnu.tar.gz ./tern-api-1.4.0.oci.tar ./tern-docs-1.4.0.zip ./tern-runtime-1.4.0.tgz " ]'
check "the sums hold" eval '(cd "$ws/.relmap-files/0" && sha256sum -c --quiet SHA256SUMS)'
run "slot 1 stages the macOS runner's files" 0 "staged 2 file(s) of build slot 1" stage "$work/darwin" 1
run "take gathers both slots" 0 "took 5 file(s) of 2 build slot(s)" take "$work/out" 2
check "every file of the release, byte for byte" eval '[ "$(listing "$work/out")" = "$(listing "$work/files")" ] && for f in "$work/files"/*; do same "$f" "$work/out/${f##*/}" || exit 1; done'
check "no sums among them, and no entries left" eval '[ ! -e "$work/out/SHA256SUMS" ] && [ ! -e "$ws/.relmap-files" ]'

fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
run "a slot not in the cache" 1 "the files of build slot 1 are not in the cache" take "$work/out" 2

fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
echo tampered >>"$ws/.relmap-files/0/tern-docs-1.4.0.zip"
run "a file changed after its sum" 1 "do not match their SHA256SUMS" take "$work/out" 1

fresh_ws
echo "other docs" >"$work/darwin/tern-docs-1.4.0.zip"
stage "$work/linux" 0 >/dev/null 2>&1
stage "$work/darwin" 1 >/dev/null 2>&1
run "one name built twice with different bytes" 1 "built twice with different bytes" take "$work/out" 2

fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
echo extra >"$ws/.relmap-files/0/stray"
run "a file the sums do not name" 0 "took 4 file(s)" take "$work/out" 1
check "is left behind" eval '[ ! -e "$work/out/stray" ]'

fresh_ws
run "a build directory that is not there" 1 "is not a directory" stage "$work/empty-dir-$$" 0
mkdir -p "$work/empty"
run "a build directory with no file" 1 "holds no file" stage "$work/empty" 0
mkdir -p "$work/linux/sub"
run "a directory among the files" 1 "is not a plain file" stage "$work/linux" 0
rmdir "$work/linux/sub"
run "a slot that is not a number" 1 "is not a number" stage "$work/linux" x
run "a count that is not a number" 1 "is not a number" take "$work/out" two
run "no mode" 1 "usage" files "$work/out" "" "" ""

# --- unpacking, with the calls actions/cache makes

fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
mkdir -p "$work/temp" "$work/away" "$ws/.relmap-workflow"
echo ours >"$ws/.relmap-workflow/script"
echo ours >"$work/away/file"
export GITHUB_PATH="$work/path"
: >"$GITHUB_PATH"
run "a tar that keeps to one slot" 0 "" env RUNNER_TEMP="$work/temp" "$here/files.sh" confine
guard="$(cat "$GITHUB_PATH")"
check "is put on PATH" eval '[ -x "$guard/tar" ]'
# Only the slot is unpacked.
printf theirs >"$work/theirs"
python3 - "$work/entry.tar" "$ws/.relmap-files/0" "$work" <<'ENTRY'
import os, sys, tarfile
entry, slot, work = sys.argv[1:]
with tarfile.open(entry, "w") as tar:
    tar.add(slot, ".relmap-files/0")
    for name in (work + "/away/file", ".relmap-workflow/script", ".relmap-files/1/file"):
        tar.add(work + "/theirs", name, filter=lambda i, n=name: (setattr(i, "name", n), i)[1])
    for name, to in ((".relmap-files/0/out", work + "/away"), (".relmap-files/0/up", "../../.relmap-workflow")):
        link = tarfile.TarInfo(name)
        link.type, link.linkname = tarfile.SYMTYPE, to
        tar.addfile(link)
        tar.add(work + "/theirs", name + ("/file" if to.startswith("/") else "/script"))
ENTRY
# unpack SLOT: actions/cache/restore's call.
unpack() { (cd "$ws" && env PATH="$guard:$PATH" ${1:+RELMAP_FILES_SLOT="$1"} tar -xf "$work/entry.tar" -P -C "$ws"); }
rm -rf "$ws/.relmap-files"
unpack 0 >/dev/null 2>&1 || true
check "unpacks the slot alone" eval '[ "$(cat "$work/away/file")" = ours ]'
check "nothing beside it" eval '[ "$(cat "$ws/.relmap-workflow/script")" = ours ]'
check "no other slot" eval '[ ! -e "$ws/.relmap-files/1" ]'
run "the slot's files are taken" 0 "took 4 file(s)" take "$work/out" 1
rm -rf "$work/out"
run "an entry without the slot" 2 "" unpack 3
run "a tar of another step" 0 "" unpack
check "is the runner's own" eval '[ "$(cat "$ws/.relmap-workflow/script")" = theirs ]'

fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
mv "$ws/.relmap-files/0/tern-docs-1.4.0.zip" "$work/docs.zip"
ln -s "$work/docs.zip" "$ws/.relmap-files/0/tern-docs-1.4.0.zip"
run "a link in place of a file" 1 "is not a plain file" take "$work/out" 1
fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
mv "$ws/.relmap-files/0" "$work/moved"
ln -s "$work/moved" "$ws/.relmap-files/0"
run "a link in place of a slot" 1 "is a link" take "$work/out" 1
rm -rf "$work/moved"
fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
ln "$ws/.relmap-files/0/tern-docs-1.4.0.zip" "$work/linked"
run "a file with another name elsewhere" 1 "is not a plain file" take "$work/out" 1
rm "$work/linked"
fresh_ws
stage "$work/linux" 0 >/dev/null 2>&1
echo more >"$ws/.relmap-files/0/more"
echo "x  more" >>"$ws/.relmap-files/0/SHA256SUMS"
run "a line that is no sum" 1 "has no sum of more" take "$work/out" 1

finish
