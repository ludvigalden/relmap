# Fills a tool's directory with one executable: it answers --version
# with the name and version it is given and hands everything else to
# the stub.
set -eu
mkdir -p "$1/bin"
printf '#!/bin/sh\nif [ "$1" = --version ]; then echo "%s %s"; else exec stub "$@"; fi\n' "$2" "$3" > "$1/bin/$2"
chmod +x "$1/bin/$2"
