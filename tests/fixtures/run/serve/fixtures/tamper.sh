#!/bin/sh
# Changes a byte of every served lp under the store $1: what a disk
# fault or a person editing the store would leave.
for file in "$1"/entries/served/*/*/*/bin/lp; do
    echo x >> "$file"
done
