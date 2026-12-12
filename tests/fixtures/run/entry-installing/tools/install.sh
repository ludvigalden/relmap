# Fills a tool's directory with rt at the version given, once the
# repository's let-go file is there; it says it has begun first.
set -eu
touch "$3/../installing"
while [ ! -e "$3/../let-go" ]; do sleep 0.1; done
mkdir -p "$1/bin"
printf '#!/bin/sh\necho "rt %s"\n' "$2" > "$1/bin/rt"
chmod +x "$1/bin/rt"
