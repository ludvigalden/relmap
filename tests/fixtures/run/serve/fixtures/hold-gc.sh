#!/bin/sh
# Holds each served entry's hold file of the store $1 shared, as a
# program that uses a path does, while `store gc` collects everything.
for hold in "$1"/entries/served/*/*/*.hold; do
    exec flock -s "$hold" relmap store gc --older-than 0
done
