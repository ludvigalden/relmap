# Two work runs of one work copy at once: the second waits for the
# first's lock.
relmap test --work --only demo.cp-hold pkg/a &
first=$!
relmap test --work --only demo.cp-hold pkg/a
wait "$first"
exit 0
