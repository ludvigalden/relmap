#!/bin/sh
# An engine that says which cases it was handed, in the order handed,
# and reports each as passed. A case named in the file `failing` fails.
# With a file `make-noise` it leaves `noisy` behind, and with a file
# `leave-residue` it leaves `residue`: what a check after it can find.
suite="$1"
shift
echo "$suite: $*" >> batches.log
[ -f make-noise ] && : > noisy
[ -f leave-residue ] && : > residue
code=0
for case in "$@"; do
    if [ -f failing ] && grep -qx "$case" failing; then
        echo "FAILED $case"
        code=1
    else
        echo "ok $case"
    fi
done
exit "$code"
