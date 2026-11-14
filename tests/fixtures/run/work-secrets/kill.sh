# Starts a work run of the action $1 and ends it with SIGKILL once its
# tool has marked $MARK.
relmap test --work --only "$1" pkg/a &
run=$!
while [ ! -e "$MARK" ]; do
    sleep 0.05
done
kill -KILL "$run"
wait "$run"
rm -f "$MARK"
exit 0
