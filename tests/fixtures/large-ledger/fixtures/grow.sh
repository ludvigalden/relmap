#!/bin/sh
# grow.sh CHANGES: this tree as a git repository whose changelog/ holds
# CHANGES change records, 20 release records and 10 rewrite records, all
# filed on the day of its commits. In the order documents are read the
# changes come first, then the releases, then the rewrites, so with more
# than 1,024 changes a reader that took the first 1,024 documents, then
# the next, would part each release from the change it names: release
# 0.1.N includes change-N, and the last one change-CHANGES as well. The first 10 changes name commits that only
# the rewrite records lead to the commit that stands.
set -eu
changes=$1
day=2026/01/02
export GIT_AUTHOR_DATE='2026-01-02T12:00:00Z' GIT_COMMITTER_DATE='2026-01-02T12:00:00Z'
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=Fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
git init -q -b main
git add src
git commit -q -m 'feat: the crate'
head=$(git rev-parse HEAD)
mkdir -p "changelog/changes/$day" "changelog/releases/$day" "changelog/rewrites/$day"
awk -v changes="$changes" -v head="$head" -v day="$day" 'BEGIN {
    for (i = 1; i <= changes; i++) {
        file = "changelog/changes/" day "/change-" i ".kdl"
        printf "change change-%d {\n    summary \"Change %d is made\"\n    category fixed\n    impact public\n    touches src\n    commit \"%s\"\n}\n", i, i, (i <= 10 ? sprintf("%040d", i) : head) > file
        close(file)
    }
    for (i = 1; i <= 20; i++) {
        file = "changelog/releases/" day "/app-0.1." i ".kdl"
        printf "release app version=\"0.1.%d\" channel=stable {\n    summary \"Release %d\"\n    paragraph \"Release %d carries change %d to whoever runs the crate.\"\n    includes change-%d%s\n    sealed at=\"%s\"\n}\n", i, i, i, i, i, (i == 20 ? " change-" changes : ""), head > file
        close(file)
    }
    for (i = 1; i <= 10; i++) {
        file = "changelog/rewrites/" day "/rewrite-" i ".kdl"
        printf "rewrite rewrite-%d mode=hook {\n    reason \"rewritten by git rebase\"\n    replace from=\"%040d\" to=\"%s\" committed=\"2026-01-02T12:00:00Z\"\n}\n", i, i, head > file
        close(file)
    }
}'
git add changelog map
git commit -q -m 'changelog: the ledger'
