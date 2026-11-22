#!/usr/bin/env bash
# Holds deploy-lib/contract/ to relmap's tests/fixtures/contract/deploy,
# the documents relmap's own fixture cases freeze: every JSON document
# there is copied, the same once `jq -S .` lays both out (the copy is
# laid out as prettier lays out JSON), and the copy holds nothing else.
# The text files there (the tag message and grammar, the prepared
# layout) describe the contract and are not copied. The deploy actions'
# tests replay the copy through the fake relmap, so a copy that drifted
# would test the actions against documents relmap no longer prints.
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
  jq -S . "$frozen/$1" >"$work/frozen" 2>/dev/null &&
    jq -S . "$copy/$1" >"$work/copy" 2>/dev/null &&
    cmp -s "$work/frozen" "$work/copy"
}
for path in "$frozen"/*.json "$copy"/*; do
  name="$(basename "$path")"
  case " ${seen:-} " in *" $name "*) continue ;; esac
  seen="${seen:-} $name"
  if [ "${name%.json}" = "$name" ]; then
    echo "contract/$name: FAIL (the copy holds relmap's JSON documents only: remove it)"
  elif [ ! -f "$frozen/$name" ]; then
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
