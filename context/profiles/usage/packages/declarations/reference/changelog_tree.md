# The changelog tree (draft)

All records are date-partitioned by UTC date so recent history is read
without walking the whole tree:

| Record  | Path                                                                                                                  |
| ------- | --------------------------------------------------------------------------------------------------------------------- |
| change  | `changelog/changes/YYYY/MM/DD/<slug>.kdl`                                                                             |
| release | `changelog/releases/YYYY/MM/DD/<version>.kdl`, or `<version>/release.kdl` when the release carries more than one file |
| rewrite | `changelog/rewrites/YYYY/MM/DD/<slug>.kdl`                                                                            |

- A **change** references one or more commits and is committed after
  the code it describes. Its date is the date of its last referenced
  commit and never moves afterwards.
- A **release** carries a one-line summary, a paragraph summary, and
  categorized items. A line's first release takes its declared initial
  version (0.1.0 by default).
- A **rewrite** corrects commit references after a squash or rebase,
  either through an old-to-new map or a fallback; rewrites are resolved
  before any reference is checked.
- **Locks** are optional per-period archives (per month or year, per
  record family) that serve as both index and contents for the locked
  period. An invalid lock is simply rebuilt from its sources.

Per-version commit maps are regenerated in the same commit whenever a
changelog file changes.
