#!/bin/sh
# Write the change record SLUG naming the commits each REV names, filed
# under the UTC day of HEAD's commit, as `changes draft` files a record
# that names commits. Run from the repository root.
#
#   record.sh SLUG REV...
set -eu
slug=$1
shift
day=$(TZ=UTC git log -1 --format=%cd --date=format-local:%Y/%m/%d)
dir="changelog/changes/$day"
mkdir -p "$dir"
{
    printf 'change %s {\n' "$slug"
    printf '    summary "Wren, recorded after its work"\n'
    printf '    category added\n'
    printf '    impact public\n'
    printf '    touches "src/lib.rs"\n'
    # Several commits are written as one node continued over lines.
    lead='    commit'
    for rev in "$@"; do
        [ "$lead" = '    commit' ] || printf ' \\\n'
        printf '%s "%s"' "$lead" "$(git rev-parse "$rev")"
        lead='           '
    done
    printf '\n'
    printf '}\n'
} >"$dir/$slug.kdl"
