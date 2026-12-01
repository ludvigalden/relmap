#!/bin/sh
# Commit what the case staged (over HEAD, after a git reset), then seal
# each release record FILE at that commit: a sealed release of a commit
# made here.
# Usage: seal.sh FILE...
set -eu
export GIT_AUTHOR_NAME="tern fixture" GIT_AUTHOR_EMAIL="fixture@tern.invalid"
export GIT_COMMITTER_NAME="tern fixture" GIT_COMMITTER_EMAIL="fixture@tern.invalid"
git commit -q --allow-empty -m "chore: the case's commit"
commit=$(git rev-parse HEAD)
for file in "$@"; do
    sed -e "s/sealed at=\"[0-9a-f]*\"/sealed at=\"$commit\"/" "$file" > "$file.next"
    mv "$file.next" "$file"
done
