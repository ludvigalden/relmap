# As run/provision's installer, once it has made a commit in a
# repository of its own, as an installer that builds from git does.
set -eu
mkdir -p "$1/bin" "$1/source"
cd "$1/source"
git init -q
echo theirs > theirs.txt
git add theirs.txt
git -c user.name=t -c user.email=t@example.com commit -q -m theirs
git ls-files --error-unmatch theirs.txt > /dev/null
printf '#!/bin/sh\nif [ "$1" = --version ]; then echo "%s %s"; else exec stub "$@"; fi\n' "$2" "$3" > "$1/bin/$2"
chmod +x "$1/bin/$2"
