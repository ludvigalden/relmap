# Builds a tool that says whether a file is there, beside a git
# repository of the build's own.
set -eu
sh tools/fetch.sh "$1" >&2
printf '#!/bin/sh\ntest -f "$1"\n' > "$1/built"
chmod +x "$1/built"
printf '{"reason":"artifact","name":"built","executable":"%s"}\n' "$PWD/$1/built"
