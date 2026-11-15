#!/bin/sh
# Runs the tests with the evidence tree under the directory given, and
# says what the run kept of its providers' commands and where the
# records point for the whole output of the probe.
set -u
ev="$1"
shift
relmap test --evidence "$ev" --json "$@" >run.out 2>run.err
echo "exit $?"
run=$(ls "$ev" | head -n 1)
(cd "$ev/$run" && find . -path '*providers*' -type f | sort | sed 's/^\.\//kept /')
if [ -f "$ev/$run/providers/demo.net/probe.stderr" ]; then
    sed 's/^/the probe wrote: /' "$ev/$run/providers/demo.net/probe.stderr"
    grep -c "\"log\":\"[^\"]*$run/providers/demo.net/probe.stderr\"" run.out | sed 's/^/records that name the log: /'
fi
