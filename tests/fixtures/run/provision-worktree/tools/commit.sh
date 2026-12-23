# Commits in a linked worktree at $1, whose hook is given GIT_DIR, and
# says what the commit holds and what became of both checkouts.
set -eu
git worktree add -q -b topic "$1"
cd "$1"
echo changed > src/a.txt
git add src/a.txt
git commit -q -m change
git show --format= --name-only HEAD
echo "worktree: [$(git status --porcelain)]"
cd "$OLDPWD"
echo "bare: $(git config core.bare)"
echo "main: [$(git status --porcelain)]"
