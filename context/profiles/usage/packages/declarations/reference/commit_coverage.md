# Commit coverage (draft)

Every commit since a line's last release must be referenced by some
change record; uncovered commits block the release. With no earlier
release, the whole history is in scope.

Commits whose subject starts with `changelog:`, `chore:`, or `docs:`
(or the scoped forms `changelog(…):`, `chore(…):`, `docs(…):`) are
exempt by default. A repository can add patterns or override the
defaults in `map/changelog.kdl`. Squash and merge commits are exempt
from the rule that a change and its code land in separate commits.
