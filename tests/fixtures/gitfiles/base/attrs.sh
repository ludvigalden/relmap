# The attributes git gives each path under the .gitattributes relmap
# wrote, one line per path and attribute set.
for path in "$@"; do
    git check-attr text eol binary diff merge filter linguist-generated linguist-documentation -- "$path" | grep -v ': unspecified$'
done
