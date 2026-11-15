# Starts a work run of the action $1 over the first work-test directory
# and ends it with SIGKILL once its tool has marked $MARK.
relmap test --work "$PWD/.work-tests/one" --only "$1" &
run=$!
while [ ! -e "$MARK" ]; do
    sleep 0.05
done
kill -KILL "$run"
wait "$run"
rm -f "$MARK"
exit 0
