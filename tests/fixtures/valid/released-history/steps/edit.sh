#!/bin/sh
# Edit FILE in place with the sed script SCRIPT, as any sed does.
# Usage: edit.sh FILE SCRIPT
set -eu
sed -e "$2" "$1" > "$1.next"
mv "$1.next" "$1"
