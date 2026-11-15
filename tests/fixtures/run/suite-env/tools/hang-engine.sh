#!/bin/sh
# An engine that reports its first case and then hangs. With a file
# `leave-residue` it leaves `residue` behind first.
[ -f leave-residue ] && : > residue
echo "ok $1"
exec sleep 600
