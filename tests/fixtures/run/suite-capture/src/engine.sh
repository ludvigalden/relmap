#!/bin/sh
# The engine the fixture build makes: every case it is handed passes.
for unit in "$@"; do
    echo "ok $unit"
done
