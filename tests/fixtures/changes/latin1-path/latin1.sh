# Commits the tree, then a file whose name is Latin-1, not UTF-8, as an
# old archive may hold one.
set -eu
git init -q -b main
git add -A
git commit -q -m "chore: start"
name=$(printf 'caf\351.txt')
echo old > "$name"
git add -A
git commit -q -m "chore: add an old file"
