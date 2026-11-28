# Rewrite records

A rewrite record re-points commit refs that a squash, rebase or amend
left dangling. The change and release files keep the refs their
authors wrote; the correction lives under
`changelog/rewrites/YYYY/MM/DD/<slug>.kdl`, dated like every changelog
record. A rewrite never re-dates or edits the records it corrects.

The mode decides what the record holds. A `hook` record is written by
the post-rewrite git hook; a `manual` record is written by an operator
from known pairs; both hold replace pairs only. A `fallback` record
re-points every unresolved ref of the changes it names and holds
exactly one fallback.

The hook and `relmap rewrites add` lay out each record they write with
the format actions that select it (`core.kdl-format` for a map that
imports the core library), the fix forms `relmap fix` runs, so the
record passes the pre-commit format check as written.

```kdl
rewrite widget-amend mode=manual {
    reason "the widget commit was amended before the changelog commit"
    replace from="c0ffee0000000000000000000000000000000012" to="c0ffee0000000000000000000000000000000013" committed="2026-11-07T18:00:00Z"
}
```

```kdl
rewrite feature-squash mode=fallback {
    reason "feature/widget was squash-merged as c0ffee...0019"
    fallback to="c0ffee0000000000000000000000000000000019" {
        changes "widget-*"
        replaced "c0ffee0000000000000000000000000000000014" committed="2026-11-06T09:00:00Z"
        replaced "c0ffee0000000000000000000000000000000015" committed="2026-11-06T15:00:00Z"
    }
}
```

- `replace from=HASH to=HASH committed=TIMESTAMP` — one old commit and
  its replacement. The old commit's committer timestamp is stored,
  since the commit may no longer exist, and the records referencing it
  stay dated by it;
- `fallback to=HASH` — the commit every unresolved ref of the scoped
  changes re-points to. `changes` names change slugs or slug patterns;
  a fallback never reaches beyond the changes it names. `replaced`
  lists each replaced commit with its committer date.

`relmap rewrites add NAME` writes either shape, reading each replaced
commit's committer timestamp from git while git still holds it:
`--replace OLD=NEW...` for a manual record, `--fallback NEW --changes
PATTERN...` for a fallback that lists every ref of the named changes
that does not resolve today. `relmap refs check` prints the command
for each ref it cannot resolve. A replaced commit the repository no
longer holds is given with `--committed HASH=TIMESTAMP`.

Where an operator could map refs one by one, the manual record wins
over a fallback: prefer explicit pairs, and keep the fallback for the
refs nobody mapped. A rewrite record replacing a commit no change or
release ref names is reported by `relmap vet changelog` as information
(`RELMAP-RWR005`), so a stale correction does not fail the tree but
never hides either.
