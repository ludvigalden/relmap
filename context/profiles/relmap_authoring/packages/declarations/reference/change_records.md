# Change records

One change per file, under
`changelog/changes/YYYY/MM/DD/<slug>.kdl`. The slug must agree with the
file's stem, and a stem never starts with a digit. The date directory
is the UTC committer date of the change's newest commit, so the file's
place is decided by the commits it names, never edited after the fact:
a rewrite record corrects a ref without moving or re-dating the change
file that carries it.

Stated once: a change record's date is the UTC calendar day of the
newest committer timestamp among the commits it names as written; a
named commit the repository does not hold takes the `committed`
timestamp its rewrite record stores. The rule is enforced. `relmap vet
changelog` fails a change or rewrite record outside a date directory
(`RELMAP-PATH003`) and any record under directories that name no
calendar day (`RELMAP-PATH004`); `relmap refs check` and the pre-commit
hook, which read the commits, fail a change record under another day
than its own (`RELMAP-PATH005`) and name the directory it belongs in.
`relmap changes place --write` moves every such record, and `relmap
changes draft --base REF --write` writes the records of a branch's
uncovered commits where they belong, each with an empty `summary` for
the author (`running/reference/verbs.md` in the usage profile). A
record that gains a newer commit moves with it: edit the record, then
run `relmap changes place --write`.

```kdl
change add-console-widget {
    summary "Add a widget to the console"
    category added
    impact public
    touches "apps/console/src/widget.ts"
    commit "c0ffee0000000000000000000000000000000010"
    commit "c0ffee0000000000000000000000000000000012"
    detail "The widget renders the rate table inline."
    note "apps/console" "Shown only for beta tenants."
}
```

- `summary` — one line; the change-summary limit applies (72 graphemes
  in the built-in configuration);
- `category NAME` — a category the changelog configuration declares;
  omitted, the configured default applies;
- `impact none|internal|public|breaking` — what the change does where
  it reaches: recorded only, rebuild without release, release, or
  release with a breaking bump;
- `touches PATH...` — repository paths, patterns, or unit keys,
  resolved against the map: a component's path, an input as
  `input:NAME`, the repository itself as `@repo`, or a file a
  workspace claims as its marker or manifest, such as a root
  `Cargo.toml` or lockfile. `@repo` is the unit coverage reports a
  path under when it belongs to no component or input; it and a
  workspace's own files reach no unit, so they release nothing by
  themselves. When a map stands, a path none of these claims fails
  `relmap vet changelog` with `RELMAP-LINK008` (see "Released
  changes" below);
- `commit HASH...` — the commits that carried the change, always full
  hashes (SHA-1 or SHA-256) in quotes;
- `detail`, `migration` — longer prose and the migration step a reader
  must run;
- `note UNIT "TEXT"` — context for one unit, merged into its notes at
  release time; a unit the map does not hold fails `relmap vet
changelog` with `RELMAP-LINK009` (see "Released changes" below).

A change with no `category` or `impact` takes the configuration's
defaults. Every change is dated by its commits, included by release
records, and never derived from git state: a commit no change record
names is surfaced by `relmap coverage`, not silently counted.

## Released changes

A change a sealed release carries (it includes it, or carries it
through the `base` or `promotes` of a sealed release) describes the
past, and its record is never edited. What it names may since have
left the map, so `vet changelog` judges a touch the map no longer
claims, and a note's unit the map no longer holds, at the change's
own `commit`s, each followed through the rewrite records, and at each
commit's first parent, which holds what the commit itself deleted. It
passes when one of those trees held it:

- `input:NAME` — the map documents of that tree declared `input NAME`;
- any other path — a file at the path, a directory holding files
  there, or a file the pattern selects.

So a component, file or input a released change touched can be
removed without editing the sealed record. A name none of those trees
held, or a history git cannot read (a shallow clone, a missing
object), still fails, and the message says no commit the change names
held it. This is the only git `vet changelog` reads, and only for such
a name. A pending change is judged against the map alone, as its
release will be.
