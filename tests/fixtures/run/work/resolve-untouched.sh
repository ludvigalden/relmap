# A work run over two references. The resolver's store and the work-test
# directories are byte for byte what they were before it, and the
# resolver was one process given both references: any difference ends
# this with its own exit code, else with the run's.
stub snapshot "$STUB_WORK_STORE" "$SNAP/store.before"
stub snapshot "$DIRS" "$SNAP/dirs.before"
relmap test --work a a-child --only demo.ov
code=$?
stub snapshot "$STUB_WORK_STORE" "$SNAP/store.after"
stub snapshot "$DIRS" "$SNAP/dirs.after"
cmp "$SNAP/store.before" "$SNAP/store.after" || exit 90
cmp "$SNAP/dirs.before" "$SNAP/dirs.after" || exit 91
[ "$(wc -l <"$STUB_WORK_LOG")" -eq 1 ] || exit 92
exit "$code"
