#!/usr/bin/env bash
# Hands a release's built files from the build jobs to the jobs that
# publish them, through the Actions cache: see README.md beside this
# file.
#
#   files.sh stage   INPUT_DIR (the built files), INPUT_SLOT
#   files.sh confine RUNNER_TEMP, GITHUB_PATH
#   files.sh take    INPUT_DIR (where the files go), INPUT_COUNT
#
# stage copies the files into .relmap-files/<slot> under the working
# directory with a SHA256SUMS of them, for actions/cache/save.
# confine puts a tar first on PATH that, where RELMAP_FILES_SLOT names a
# slot, unpacks that slot's directory of an entry and nothing else. take
# checks each of the INPUT_COUNT slots actions/cache/restore brought
# back against its SHA256SUMS and moves the files into INPUT_DIR: a
# missing slot, a file that does not match its sum, or two slots
# holding one name with different bytes fail it.
set -euo pipefail

root=.relmap-files
fail() {
  echo "::error title=relmap release files::$*" >&2
  exit 1
}
is_count() { [[ "$1" =~ ^[0-9]+$ ]]; }

# sha256sum where there is one; macOS has shasum.
sha() {
  if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

stage() {
  local dir="${INPUT_DIR:?}" slot="${INPUT_SLOT:?}" out f n=0
  is_count "$slot" || fail "slot '$slot' is not a number"
  [ -d "$dir" ] || fail "$dir is not a directory"
  out="$root/$slot"
  rm -rf "$out"
  mkdir -p "$out"
  for f in "$dir"/* "$dir"/.[!.]* "$dir"/..?*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    [ -f "$f" ] && [ ! -L "$f" ] || fail "$dir holds ${f##*/}, which is not a plain file"
    [ "${f##*/}" != SHA256SUMS ] || fail "$dir holds a file named SHA256SUMS, the name the hand-off keeps for itself"
    cp -p -- "$f" "$out/"
    n=$((n + 1))
  done
  [ "$n" -gt 0 ] || fail "$dir holds no file"
  (cd "$out" && for f in *  .[!.]* ..?*; do [ -f "$f" ] && sha -- "$f"; done; true) >"$root/SHA256SUMS.$slot"
  mv "$root/SHA256SUMS.$slot" "$out/SHA256SUMS"
  echo >&2 "staged $n file(s) of build slot $slot"
}

# actions/cache unpacks with the first tar on PATH (gtar on macOS, where
# there is one).
confine() {
  local dir="${RUNNER_TEMP:?}/relmap-files-tar" name real
  mkdir -p "$dir"
  for name in tar gtar; do
    real="$(PATH="${PATH//"$dir:"/}" command -v "$name")" || continue
    cat >"$dir/$name" <<TAR
#!/usr/bin/env bash
real=$(printf %q "$real")
TAR
    cat >>"$dir/$name" <<'TAR'
[ -n "${RELMAP_FILES_SLOT:-}" ] || exec "$real" "$@"
unpack=""
for arg; do
  shift
  case "$arg" in
    -P | --absolute-names) continue ;;
    -x* | --extract) unpack=1 ;;
  esac
  set -- "$@" "$arg"
done
[ -z "$unpack" ] || set -- "$@" ".relmap-files/$RELMAP_FILES_SLOT"
exec "$real" "$@"
TAR
    chmod +x "$dir/$name"
  done
  echo "$dir" >>"${GITHUB_PATH:?}"
}

take() {
  local dir="${INPUT_DIR:?}" count="${INPUT_COUNT:?}" slot in name sum have n=0
  is_count "$count" || fail "count '$count' is not a number"
  mkdir -p "$dir"
  for ((slot = 0; slot < count; slot++)); do
    in="$root/$slot"
    [ ! -L "$root" ] && [ ! -L "$in" ] && [ ! -L "$in/SHA256SUMS" ] || fail "build slot $slot is a link"
    [ -f "$in/SHA256SUMS" ] || fail "the files of build slot $slot are not in the cache: was it built on a runner of another cache (a GitHub-hosted runner beside Ubicloud's), or evicted? Re-run the build job"
    (cd "$in" && sha -c SHA256SUMS >/dev/null 2>&1) ||
      fail "the files of build slot $slot do not match their SHA256SUMS"
    # Only what the sums name: nothing else of the entry is taken.
    while read -r sum name; do
      name="${name#\*}"
      case "$name" in */* | . | .. | "") fail "slot $slot names a file '$name' outside its directory" ;; esac
      [[ "$sum" =~ ^[0-9a-f]{64}$ ]] || fail "slot $slot has no sum of $name"
      [ -f "$in/$name" ] && [ -z "$(find "$in/$name" -prune \( -type l -o -links +1 \))" ] || fail "$name of slot $slot is not a plain file"
      if [ -e "$dir/$name" ]; then
        have="$(sha -- "$dir/$name" | cut -d' ' -f1)"
        [ "$have" = "$sum" ] || fail "$name was built twice with different bytes (slot $slot and an earlier one)"
        continue
      fi
      mv -- "$in/$name" "$dir/$name"
      n=$((n + 1))
    done <"$in/SHA256SUMS"
  done
  rm -rf "$root"
  echo >&2 "took $n file(s) of $count build slot(s), each checked against its SHA256SUMS"
}

case "${1:-}" in
  stage) stage ;;
  confine) confine ;;
  take) take ;;
  *) fail "usage: files.sh stage|confine|take" ;;
esac
