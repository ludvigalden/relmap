#!/usr/bin/env bash
# The build job of the main-build workflow: runs the caller's build
# script, packs what it wrote into one archive, runs the programs
# unpacked from that archive, and describes the build in build.json. It
# publishes nothing. See README.md beside this file.
#
# Inputs (environment):
#   INPUT_TOOL       the tool's name; the archive is named after it
#   INPUT_COMPONENT  the relmap component whose version and release line
#                    the build presents
#   INPUT_BUILD      the build script (bash -euo pipefail, in the checkout)
#   INPUT_VERSION    the command that prints the tool's version
#   INPUT_CHECK      the tool's own check, a script like INPUT_BUILD
#   INPUT_DIR        where the archive and build.json are written
#   INPUT_TRIPLE     the platform the runner builds
# relmap, git, jq and tar on PATH. The scripts get, besides:
#   OUT              the directory the build script writes the programs to
#   PRESENTED        what `relmap version` presents, with the commit as
#                    build metadata, for a tool that takes its version at
#                    link time
#   RELMAP_BIN       relmap, for a build script that asks for the version
# and first on PATH the tools the repository's map pins (cargo, go).
set -euo pipefail

fail() {
  echo "::error title=main-build::$*" >&2
  exit 1
}

tool="${INPUT_TOOL:?}" component="${INPUT_COMPONENT:?}" dir="${INPUT_DIR:?}" triple="${INPUT_TRIPLE:?}"
[[ "$tool" =~ ^[a-z][a-z0-9-]*$ ]] || fail "tool is '$tool', not a tool's name"
commit="$(git rev-parse HEAD)"
short="${commit:0:12}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

RELMAP_BIN="$(command -v relmap)" || fail "relmap is not on PATH"
export RELMAP_BIN
"$RELMAP_BIN" tools shims --out "$work/shims" >/dev/null
tools="$work/shims:$PATH"

version_json="$("$RELMAP_BIN" version "$component" --json)" || fail "relmap version $component failed"
presented="$(jq -r .presented <<<"$version_json")"
line="$(jq -r .line <<<"$version_json")"
case "$presented" in
  *+*) PRESENTED="$presented.g$short" ;;
  *) PRESENTED="$presented+g$short" ;;
esac

# The newest release this commit contains: the line's newest record
# where the changelog here has it sealed, since a seal follows the
# release's build commit, whether or not its tag is minted yet; else the
# highest release tag merged into the commit.
release="$("$RELMAP_BIN" latest "$line" --channel stable --json |
  jq -r '[.results[] | select(.sealed) | .version][0] // empty')" || fail "relmap latest $line failed"
if [ -z "$release" ]; then
  release="$(git tag --merged HEAD --list 'v[0-9]*' | sed -nE 's/^v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' | sort -V | tail -n 1)"
fi

mkdir "$work/out"
echo "building $tool at $commit ($PRESENTED)"
OUT="$work/out" PRESENTED="$PRESENTED" PATH="$tools" bash -euo pipefail -c "${INPUT_BUILD:?}" </dev/null

# Plain files at the top level, nothing else, so a reader can unpack the
# archive without looking for a surprise in it.
odd="$(find "$work/out" -mindepth 1 -maxdepth 1 ! -type f | head -n 1)"
[ -z "$odd" ] || fail "the build wrote ${odd##*/}, which is not a plain file"
files="$(cd "$work/out" && find . -type f | sed 's|^\./||' | LC_ALL=C sort)"
[ -n "$files" ] || fail "the build wrote nothing into OUT"
[ -x "$work/out/$tool" ] || fail "the build wrote no program $tool"

archive="$tool-main-$short-$triple.tar.gz"
mkdir -p "$dir"
case "$files" in *' '*) fail "a file the build wrote has a space in its name" ;; esac
# shellcheck disable=SC2086 # a name a word
tar -C "$work/out" --owner=0 --group=0 --numeric-owner -czf "$work/$archive" $files

# What is published is what is run: the programs unpacked from the
# archive, with the runner's own PATH behind them.
mkdir "$work/smoke"
tar -C "$work/smoke" -xzf "$work/$archive"
export PATH="$work/smoke:$PATH"
said="$(timeout 60 bash -euo pipefail -c "${INPUT_VERSION:-$tool --version}" </dev/null)" ||
  fail "$archive: '${INPUT_VERSION:-$tool --version}' failed"
version="$(head -n 1 <<<"$said")"
version="${version#"$tool "}"
[[ "$version" =~ ^v?[0-9]+\.[0-9]+\.[0-9]+ ]] || fail "$archive holds a $tool that says: $said"
# A program that names a commit must name this one: a build taken from
# a cache would name another.
if [[ "$version" =~ [+.]g([0-9a-f]{12})($|[^0-9a-f]) ]] && [ "${BASH_REMATCH[1]}" != "$short" ]; then
  fail "$archive holds a $tool of another commit: $version, not $short"
fi
if [ -n "${INPUT_CHECK:-}" ]; then
  timeout 300 bash -euo pipefail -c "$INPUT_CHECK" </dev/null || fail "$archive: the check of $tool failed"
fi

mv "$work/$archive" "$dir/$archive"
jq -n --arg tool "$tool" --arg commit "$commit" --arg version "$version" --arg release "$release" \
  --arg file "$archive" --arg sha256 "$(sha256sum "$dir/$archive" | cut -d' ' -f1)" \
  '{schema: 1, tool: $tool, commit: $commit, version: $version,
    release: (if $release == "" then null else $release end), file: $file, sha256: $sha256}' >"$dir/build.json"
echo "built $archive ($(($(stat -c %s "$dir/$archive") / 1024)) KiB), $tool $version, which contains release ${release:-none}:"
# shellcheck disable=SC2086 # a name a word
printf '  %s\n' $files
