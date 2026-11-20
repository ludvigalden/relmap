# Makes each named directory a git repository of one commit that holds
# its src/, with a fixed identity and date, so the commit's hash is the
# one the change records name.
set -eu
for repo in "$@"; do
    git -C "$repo" init --quiet --object-format=sha1 --initial-branch=main
    git -C "$repo" add src
    GIT_AUTHOR_NAME=fixture GIT_AUTHOR_EMAIL=fixture@example.invalid \
        GIT_COMMITTER_NAME=fixture GIT_COMMITTER_EMAIL=fixture@example.invalid \
        GIT_AUTHOR_DATE="1791021600 +0000" GIT_COMMITTER_DATE="1791021600 +0000" \
        git -C "$repo" commit --quiet --message "feat: first words"
done
