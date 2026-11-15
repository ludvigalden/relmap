# Two work runs of one work copy at once: the second waits for the
# first's lock.
relmap test --work "$PWD/.work-tests/one" --only demo.cp-hold &
first=$!
relmap test --work "$PWD/.work-tests/one" --only demo.cp-hold
wait "$first"
exit 0
