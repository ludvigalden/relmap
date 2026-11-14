# Stands in for a test tool: `runner.sh MODE [PLACE] NAME...` writes what
# it was given under $SEEN, then passes each named test. MODE plain
# passes the committed probe instead; slow marks $MARK and sleeps; hold
# logs to $LOG around a second's sleep; mute passes a test no work file
# declares; fail fails each named test.
mode=$1
shift
case "$mode" in
overlay)
    cp "$1" "$SEEN/overlay-$(basename "$PWD").json"
    echo "$RELMAP_WORK_DIR" >"$SEEN/dir-$(basename "$PWD").txt"
    shift
    ;;
template)
    cp "$1/conf.txt" "$SEEN/conf-$(basename "$PWD").txt"
    shift
    ;;
copy)
    {
        find . -type f -o -type l | LC_ALL=C sort
        for file in lib.src main.src conf.json conf.toml; do
            if [ -e "$file" ]; then
                echo "== $file"
                cat "$file"
            fi
        done
    } >"$SEEN/copy-$(basename "$PWD").txt"
    ;;
slow)
    stub mark "$MARK" 3
    exit 0
    ;;
hold)
    stub hold "$LOG" "$(basename "$PWD")" 1
    ;;
mute)
    echo "ok 1 - other"
    exit 0
    ;;
fail)
    for name in "$@"; do
        echo "not ok 1 - $name"
    done
    exit 1
    ;;
plain)
    echo "ok 1 - real"
    ;;
esac
for name in "$@"; do
    echo "ok 1 - $name"
done
