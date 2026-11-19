# Fills the tool's directory with one executable: it answers --version
# and hands everything else to the stub.
set -eu
mkdir -p "$1/bin"
printf '#!/bin/sh\nif [ "$1" = --version ]; then echo "rt 3.1.4"; else exec stub "$@"; fi\n' > "$1/bin/rt"
chmod +x "$1/bin/rt"
