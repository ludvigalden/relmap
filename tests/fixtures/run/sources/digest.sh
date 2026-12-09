# The tree digest recomputed with coreutils alone, as the store contract
# of kdlith (context.internal/reference/44_hosts_sources_and_foreign_schemas.md,
# 5.1 "The tree digest") gives it, so that nothing of kdlith's or relmap's
# own code stands behind the figure. Run as `sh digest.sh DIR`; it prints
# the hex digest and `  -`.
cd "$1" || exit 1
bad=$(find . \( ! -type f ! -type d \) -o -name '*\\*' -o -name "$(printf '*\n*')" | head -n 1)
[ -z "$bad" ] && find . -print0 | iconv -f UTF-8 -t UTF-8 >/dev/null 2>&1 ||
  { echo 'the tree has no digest' >&2; exit 1; }
find . -type f -printf '%P\n' | LC_ALL=C sort |
  while IFS= read -r p; do printf '%s  %s\n' "$(sha256sum < "$p" | cut -d' ' -f1)" "$p"; done |
  sha256sum
