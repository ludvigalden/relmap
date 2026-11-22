#!/usr/bin/env bash
# Holds deploy-lib/contract/ to relmap's tests/fixtures/contract/deploy,
# the documents relmap's own fixture cases freeze: the same files, each
# JSON document the same once `jq -S .` lays both out (the copy is laid
# out as prettier lays out JSON), each other file byte for byte. The
# deploy actions' tests replay the copy through the fake relmap, so a
# copy that drifted would test the actions against documents relmap no
# longer prints.
#
#   .github/actions/deploy-lib/test.sh
#
# Prints one line per file and exits nonzero when one differs.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
copy="$here/contract"
frozen="$(cd "$here/../../.." && pwd)/tests/fixtures/contract/deploy"
[ -d "$frozen" ] || {
  echo "deploy-lib: $frozen is not there: run this in a checkout of relmap" >&2
  exit 2
}
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

failures=0
same() {
  local name="$1"
  case "$name" in
    *.json)
      jq -S . "$frozen/$name" >"$work/frozen" 2>/dev/null &&
        jq -S . "$copy/$name" >"$work/copy" 2>/dev/null &&
        cmp -s "$work/frozen" "$work/copy"
      ;;
    *) cmp -s "$frozen/$name" "$copy/$name" ;;
  esac
}
for path in "$frozen"/* "$copy"/*; do
  name="$(basename "$path")"
  case " ${seen:-} " in *" $name "*) continue ;; esac
  seen="${seen:-} $name"
  if [ ! -f "$frozen/$name" ]; then
    echo "contract/$name: FAIL (relmap's contract has no such file: remove the copy)"
  elif [ ! -f "$copy/$name" ]; then
    echo "contract/$name: FAIL (not copied: cp tests/fixtures/contract/deploy/$name .github/actions/deploy-lib/contract/)"
  elif same "$name"; then
    echo "contract/$name: ok"
    continue
  else
    echo "contract/$name: FAIL (differs from tests/fixtures/contract/deploy/$name: copy it again)"
    diff "$work/frozen" "$work/copy" 2>/dev/null | head -n 20 | sed 's/^/  | /' || true
  fi
  failures=$((failures + 1))
done

if [ "$failures" -gt 0 ]; then
  echo "$failures file(s) of the contract copy differ from relmap's"
  exit 1
fi
echo "every case passed"
