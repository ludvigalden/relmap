#!/bin/sh
# An engine that is told the order asked for and runs its cases in the
# order handed. With a file `order-dependent`, two.txt passes only when
# one.txt ran before it in the same invocation.
order="$1"
shift
echo "$order: $*" >> batches.log
seen=no
code=0
for case in "$@"; do
    if [ -f order-dependent ] && [ "$case" = two.txt ] && [ "$seen" = no ]; then
        echo "FAILED $case"
        code=1
    else
        echo "ok $case"
    fi
    [ "$case" = one.txt ] && seen=yes
done
exit "$code"
