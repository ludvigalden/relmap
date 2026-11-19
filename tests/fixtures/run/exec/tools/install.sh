# Fills a tool's directory with rt and rt-extra at the version given:
# each answers --version with that version and hands everything else to
# the stub.
set -eu
mkdir -p "$1/bin"
for name in rt rt-extra; do
    printf '#!/bin/sh\nif [ "$1" = --version ]; then echo "rt %s"; else exec stub "$@"; fi\n' "$2" > "$1/bin/$name"
    chmod +x "$1/bin/$name"
done
