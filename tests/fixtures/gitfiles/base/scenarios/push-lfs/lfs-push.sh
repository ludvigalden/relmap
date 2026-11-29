# Runs the push and, beside the push's own exit, holds what the case
# names: the argument says which. The push's exit is the script's; what
# does not hold exits 99, whichever way the push went.
nothing_pushed() {
    test -z "$(git -C remote.git for-each-ref 2>/dev/null)"
}
git push -q origin main
code=$?
case "$1" in
    upload) sh lfs-check.sh ;;
    failed) sh lfs-check.sh && nothing_pushed ;;
    refused-first) sh lfs-uncalled.sh ;;
    absent) nothing_pushed ;;
    untracked) sh lfs-uncalled.sh ;;
    *) echo "lfs-push.sh: no such mode $1" >&2; exit 99 ;;
esac || {
    echo "lfs-push.sh: what must hold beside the push does not hold ($1)" >&2
    exit 99
}
exit $code
