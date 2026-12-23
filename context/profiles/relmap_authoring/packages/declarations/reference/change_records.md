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
  changes" below). A `touches` that names nothing fails it with
  `RELMAP-LINK012`;
- `commit HASH...` — the commits that carried the change, always full
  hashes (SHA-1 or SHA-256) in quotes; optional (below, "Records that
  name no commit");
- `detail`, `migration` — longer prose and the migration step a reader
  must run;
- `note UNIT "TEXT"` — context for one unit, merged into its notes at
  release time; a unit the map does not hold fails `relmap vet
changelog` with `RELMAP-LINK009` (see "Released changes" below).

A change with no `category` or `impact` takes the configuration's
defaults. Every change is dated by its commits, included by release
records, and never derived from git state: a commit no change record
names is surfaced by `relmap coverage`, not silently counted.

## Records that name no commit

A record may leave `commit` out. It can then be written in the same
commit as the work it describes, and a rebase invalidates no hash. Its
commits are those of the pull request that introduced it, read from
git each time the changelog is read:

- added by a merge on the first-parent history (a pull request merged
  with a merge commit): the merge and every commit it brought in, so
  the merge needs no `exempt-commit`;
- added on a branch the default branch does not hold yet
  (`origin/HEAD`, else `origin/main`, `origin/master`, `main`,
  `master`): every commit of that branch, from where it left the
  default branch to `HEAD`, merges of the default branch included;
- otherwise (a squash merge, a commit on the default branch itself):
  the commit that added it.

Coverage, release decisions and resolution then read those commits as
if the record named them. A record git does not hold yet (not
committed) covers nothing. Its date directory is its author's: it is
not judged against its commits' day (`RELMAP-PATH005`), since a merge
or rebase would move that day; it must still name a calendar day.

`relmap changes draft --base REF --no-commits` (and `relmap release
prepare --base REF --no-commits`) drafts such records: each lists its
commits' subjects as comments and names no `commit`. A branch drafted
into several records gives each of them every commit of the branch
once committed, as above.

`relmap changes derive` migrates records that name commits: it drops
the `commit` lines of each record added by a pull request merge that
brings in every commit it names and, besides them, only commits
coverage exempts (the merge, `changelog:` commits). Such a record then
reads the same commits plus those exempt ones, so the `commits` lists
of the version files that carry it grow by them. It is a dry run
unless given `--write`, which refuses, changing nothing, where
coverage, an identity or `decide` would differ (see `relmap changes
derive` in the verbs reference).

## Released changes

A sealed record describes the past and is never edited, so what it
names may since have left the map or the configuration.

A pinned release is judged by its version files alone. A pinned release
is a sealed release whose files froze an identity its records still
match (see "Sealed version files" in
[generated files](library_locks_generated.md)). Its record, the changes
its files carry, and, for schema 2 files, its notes are not judged by
any rule that reads present state: names, categories, channels, lines
and text limits. They are judged by the integrity rules instead
(`RELMAP-GEN010`, `RELMAP-GEN011`). So no later map, configuration,
library or map format can make them fail.

One rule reads the change record alone and judges every one, released
or not: a `touches` that names nothing is refused (`RELMAP-LINK012`).
The repair is to name the paths the change touched, the one edit a
released record takes.

For any other sealed record, `vet changelog` judges each name with one
resolver: the one that judges
the work tree, asked again of what the record stands on. That is a
released change's own `commit`s, each followed through the rewrite
records, and each commit's first parent, which holds what the commit
itself deleted; or the commit a sealed release is sealed at, and its
first parent. A change is released when a sealed release carries it:
it includes it, or carries it through the `base` or `promotes` of a
sealed release.

Each kind of name, and what it resolves against at such a commit:

| Kind              | Names                                  | At the commit                                                                 |
| ----------------- | -------------------------------------- | ----------------------------------------------------------------------------- |
| `category`        | a change's `category`                  | the configuration declared it                                                 |
| `touch-path`      | a `touches` path, directory or pattern | a file stood there, a directory held files there, or the pattern selected one |
| `touch-input`     | `touches "input:NAME"`                 | the map declared `input NAME`                                                 |
| `note-unit`       | a change's `note` unit                 | files stood at the unit's path                                                |
| `release-line`    | a release's line                       | the map declared the line                                                     |
| `release-channel` | a release's `channel`                  | the configuration declared it                                                 |
| `line-channel`    | the same channel                       | the release's line listed it                                                  |
| `compat-line`     | a `compat` entry's line                | the map declared the line                                                     |
| `notes-unit`      | a release `notes` file's unit          | files stood there, and the map put the unit in the release's line             |
| `required-compat` | a compat entry the line requires       | the map declared the line without requiring it                                |

The map and the configuration at a commit are read as the work tree's
are, by the relmap that runs: the commit's KDL documents, with every
`import` they make, `map/` or not, and `$relmap/` resolved as that
commit's sources manifest says, or as the library this relmap embeds
where it declares none. A map's library profile is rooted at `profile`,
under which the schema binds no `input` and no line, so it never
decides a map name; the core changelog layer does supply categories
and channels, and supplies this relmap's.

A name none of those commits held, a history git cannot read (a
shallow clone, a missing object), or a map that relmap no longer reads
still fails, and the message ends "and which no commit the change
names held" for a change, "and which the commit the release is sealed
at did not hold" for a release. `vet changelog` reads git only for such
a name. A pending change, and a release with no seal, is judged
against the work tree alone, as its release will be.
