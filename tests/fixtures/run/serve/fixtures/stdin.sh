#!/bin/sh
# Passes the carried library $1 on standard input, as a program does,
# with the rest of the arguments after `tools path`.
library=$1
shift
exec relmap tools path "$@" --library - < "$library"
