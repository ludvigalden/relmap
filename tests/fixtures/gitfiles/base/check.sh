# What git itself decides under the .gitignore relmap wrote: no tracked
# file is ignored, every path of expect-ignored.txt is, and none of
# expect-kept.txt (paths that do not exist yet) is.
fail=0
hidden=$(git ls-files -ci --exclude-standard)
if [ -n "$hidden" ]; then
    echo "FAIL tracked but ignored: $hidden"
    fail=1
fi
while read -r path; do
    git check-ignore -q --no-index "$path" || { echo "FAIL not ignored: $path"; fail=1; }
done < expect-ignored.txt
while read -r path; do
    if git check-ignore -q --no-index "$path"; then
        echo "FAIL ignored: $path"
        fail=1
    fi
done < expect-kept.txt
if [ "$fail" = 0 ]; then
    echo "git agrees with the generated .gitignore"
fi
