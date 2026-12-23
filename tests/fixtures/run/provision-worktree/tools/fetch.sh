# Fills a directory from a git repository it makes there.
set -eu
mkdir -p "$1"
cd "$1"
git init -q
echo theirs > theirs.txt
git add theirs.txt
git -c user.name=t -c user.email=t@example.com commit -q -m theirs
