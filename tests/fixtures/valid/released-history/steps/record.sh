#!/bin/sh
# Commit what the case staged (over HEAD, after a git reset), then write report-pdf-export, which the
# sealed tern 0.3.0 includes, naming that commit and TOUCH (and the
# note unit NOTE and the category CATEGORY, when given): a released
# record of a commit made here.
# Usage: record.sh TOUCH [NOTE [CATEGORY]]
set -eu
export GIT_AUTHOR_NAME="tern fixture" GIT_AUTHOR_EMAIL="fixture@tern.invalid"
export GIT_COMMITTER_NAME="tern fixture" GIT_COMMITTER_EMAIL="fixture@tern.invalid"
git commit -q --allow-empty -m "chore: the case's commit"
commit=$(git rev-parse HEAD)
note=${2:-tools/tern}
category=${3:-added}
cat > changelog/changes/2026/09/28/report-pdf-export.kdl <<RECORD
change report-pdf-export {
    summary "Export reports as PDF"
    category $category
    impact public
    touches "$1"
    commit "$commit"
    note "$note" "tern report --format pdf writes a PDF next to the CSV."
}
RECORD
