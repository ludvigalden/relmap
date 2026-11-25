#!/bin/sh
# Runs relmap with the arguments, then fails unless the local lock is
# byte for byte lock.before: how a case sees a lock left as it was.
relmap "$@" || exit $?
cmp -s map.local/tools.lock.kdl lock.before || {
    echo "the local lock changed"
    exit 1
}
