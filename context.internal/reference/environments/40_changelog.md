# E8 and E9. Change records for a branch

## Today (verified)

Agents are instructed (devenv `bootstrap/claude-md/changelog.md`) to
write change records as the last step before a pull request: one
record per noticeable change of the whole pull request, listing every
commit that carried it, under `changelog/changes/YYYY/MM/DD/` by the
newest commit's UTC committer date, then `relmap vet changelog`,
`relmap refs check` and `relmap coverage`. All by hand. Four things go
wrong, each observed:

1. **The date folder is checked by nothing.** A record under the wrong
   day, a day that does not exist (`2026/13/45`), or no date folder at
   all passes `vet changelog`, `refs check`, `coverage` and
   `map --check`. 27 of relmap's 44 records were a day off
   (`10_verified.md`). The rule itself is written down
   (`change_records.md` in the authoring profile); only its
   enforcement is missing.
2. **Scope.** `coverage` reports every commit since each line's last
   sealed release. On ctxmod's `main` that is 26 uncovered commits
   today, so every branch there fails `coverage` for commits it did not
   make.
3. **Shallow checkouts.** A cloud session clones 50 commits deep. There
   `refs check` reports commits that exist as `(no such commit)` (3 in
   relmap, 149 of 313 in ctxmod) and exits 1, and suggests rewrite
   records for commits that need none. Nothing says the clone is
   shallow.
4. **The suggested fix is not a command.** `refs check` prints
   `suggest relmap rewrites add …`; relmap has no `rewrites` verb. And
   `coverage` prints `suggest declare commit … in
changelog/changes/YYYY/MM/DD/<slug>.kdl` with the date left as
   letters, though the same row carries the commit's date.

What already exists and is reused below:

- the coverage assessment takes a **watermark** and drops every commit
  the watermark reaches (`coverage::assess`,
  `changelog_model::candidates_from`); `decide --assume-covered` is
  its only caller with one;
- the run verbs' `--base REF`, defaulting to the merge base of `HEAD`
  with the branch's upstream, else with `origin/HEAD`
  (`run/commits.rs`);
- the pre-commit hook resolves the commits of every staged change
  record (`RELMAP-HOOK001`), so it has their dates at hand;
- an uncovered row of `coverage` carries the commit's date, its paths
  and the units they belong to.

## E8. Design — recommended

### 1. Enforce the date folder

The rule, stated once so every check and verb below shares it:

> A change record's date is the UTC calendar day of the newest
> committer timestamp among the commits it names **as written**. A
> named commit the repository does not hold takes the `committed`
> timestamp its rewrite record stores. A rewrite never re-dates a
> record.

Three new diagnostics.

| Code             | Name               | Level | Raised by                         | When                                                                                              |
| ---------------- | ------------------ | ----- | --------------------------------- | ------------------------------------------------------------------------------------------------- |
| `RELMAP-PATH003` | `record-not-dated` | error | `vet changelog`                   | a change or rewrite document is not at `<family>/YYYY/MM/DD/<slug>.kdl`                           |
| `RELMAP-PATH004` | `no-such-date`     | error | `vet changelog`                   | the three directories do not name a calendar day (any family)                                     |
| `RELMAP-PATH005` | `change-misfiled`  | error | `refs check`, the pre-commit hook | the folder is not the record's date by the rule above; the message names the folder it belongs in |

- The first two need no git and so sit in `vet changelog`, which reads
  none. They also cover release records for `PATH004`.
- `PATH005` needs commit dates. `refs check` already resolves every
  ref and reads the dates rewrite records store; it gains the
  comparison and one line per misfiled record:

      misfiled changelog/changes/2026/11/17/skip-rows.kdl belongs in changelog/changes/2026/11/18 (newest commit 402eff91… committed 2026-11-18T16:47:23Z)

  and its summary line gains `misfiled=<n>`. The hook raises it for a
  staged record, where it costs nothing extra.

- A record with a commit that cannot be dated (unresolved, and no
  rewrite stores its date) is not judged: `refs check` already fails
  on the unresolved ref, and one failure with one cause is enough.
- **Error, not a warning to grow into.** After the move in `9b8aa48`
  relmap has no misfiled record and ctxmod never had one, so no
  repository known to use relmap breaks; a warning would have let the
  27 through again. A repository that must adopt the check gradually
  can run `relmap changes place --write` once.

### 2. `relmap coverage --base REF`

Only the commits in `REF..HEAD`.

- `REF` is any revision. The watermarks are the merge bases of `HEAD`
  and `REF` (`git merge-base --all`), because the walk only knows
  commits `HEAD` reaches: a `REF` that has moved ahead of the branch is
  not among them and would bound nothing. With every merge base as a
  floor, the scope is exactly the set git calls `REF..HEAD`.
- The text and the JSON say so: `base <REF> at <commit>…`, and
  `"base": {"ref": "origin/main", "commits": ["…"]}`.
- A `REF` that names no commit, or shares no history with `HEAD`, is
  a new `RELMAP-COV010` (`unknown-base`), exit 1.
- Without `--base` nothing changes. Coverage does not take the run
  verbs' default base: its unqualified answer is the one releases are
  decided on.
- `decide --assume-covered` keeps its stricter rule (`HEAD` or an
  ancestor): it asserts an earlier run, where `--base` only narrows a
  question.

### 3. `relmap changes draft --base REF [--write]`

`changes` is a new verb group, named after the record family, as
`refs` and the suggested `rewrites` are. (Revision 1 said `relmap
changelog draft`.)

Proposes records for the commits of `REF..HEAD` that coverage finds
uncovered: neither exempt nor named by a record.

- **Grouping.** One draft per distinct set of units the uncovered
  commits change, the units being the ones `coverage` already prints
  for a row. Commits with the same set share a draft. This is a
  starting point: what is one change to a reader is the author's call,
  and merging two drafts is deleting one and moving its `commit`
  lines.
- **What a draft holds:** `commit` for each of its commits, oldest
  first; `touches` with the unit paths (never a path the map does not
  claim, which would fail `RELMAP-LINK008`); and its place, by the
  rule above.
- **What it leaves to the author:** `summary` is written empty, with
  the subject of each commit as a comment beside it. An empty summary
  does not vet, so a draft cannot pass `vet changelog`, or the hook,
  unedited. `category` and `impact` are left out, which means the
  configuration's defaults until the author writes them. The slug is
  `draft-<last path segment of the first unit>-<short hash>`, to be
  renamed together with the file.
- Without `--write` it prints each draft with its path. With it, it
  writes the files, creating the date directory, and refuses a path
  that exists.
- Commits already named by a record are not its business: a later
  iteration that adds a commit to an existing change is an edit of that
  record, followed by `changes place`.

### 4. `relmap changes place [--write]`

Lists every change record whose folder is not its date (the
`PATH005` set) with where it belongs. With `--write` it moves each
file, removes a date directory it emptied, and re-creates the standing
locks of the periods it moved records out of and into, as the hooks
do for a lock that is stale. It stages nothing and commits nothing.

It refuses a move that would put a change after a release that
includes it (`RELMAP-REL001` would follow): that is a release dated
too early, not a filing mistake, and it is said as such.

### 5. Make the suggestions true

- `coverage`'s `suggest` line fills in the date:
  `declare commit … in changelog/changes/2026/11/18/<slug>.kdl`, and
  names `relmap changes draft`.
- `refs check`'s `suggest relmap rewrites add …` either becomes a real
  verb or stops being printed as a command. Recommended: build
  `relmap rewrites add NAME (--replace OLD=NEW… | --fallback NEW
--changes PATTERN…)`, which writes the record the suggestion
  describes, with each replaced commit's `committed` timestamp read
  from git while it still can be. It is the squash-merge path every
  pull request workflow hits, and the third verb of the same small
  group.

### devenv

`claude-md/changelog.md` shrinks to: `relmap changes draft --base
origin/<base> --write`, edit the drafts, `relmap changes place
--write` after a later iteration, then `relmap vet changelog`,
`relmap refs check` and `relmap coverage --base origin/<base>`. The
record template and the date-path instructions go.

### Verification

- each row of the misfiling table in `10_verified.md` as a fixture:
  earlier, later, impossible day, no date folder, with the code named
  above;
- a record whose newest commit was replaced by a rewrite record stays
  where the stored `committed` date puts it, before and after the old
  commit is gone;
- a commit at 23:30 in a zone east of UTC and one at 00:30: each is
  filed by its UTC day;
- `coverage --base` on a branch that merged its base after diverging
  (the merge-not-rebase workflow devenv instructs): only the branch's
  own commits are in scope; with a base ahead of the branch, the same;
- `changes draft` on a branch with exempt and non-exempt commits:
  drafts for the latter only, and no draft vets until edited;
- `changes place --write` after a record gains a newer commit: the
  file moves, `refs check` and `lock --check` pass.

## E9. Shallow checkouts — recommended (new)

A checkout whose history is cut is not something relmap can repair,
and it is not something it should misreport either.

### relmap

- A verb that reads commits (`refs check`, `list refs`, `coverage`,
  `decide`, `explain`, `lock suggest`, the hooks, and the commit checks
  of `check`) asks git once whether the repository is shallow
  (`git rev-parse --is-shallow-repository`).
- In a shallow repository, a commit git does not hold is reported as
  `(not in this shallow clone)` instead of `(no such commit)`, no
  rewrite record is suggested for it, and the run ends with one line:

      relmap: this checkout is shallow (51 commits); refs and coverage cannot be judged past its boundary. Deepen it: git fetch --unshallow

  `refs check` then exits 3, not 1: the result vouches for nothing,
  which is what exit 3 means everywhere else, and a consumer can tell
  "the changelog is wrong" from "I could not look".

- `coverage` in a shallow repository whose scope reaches the boundary
  does the same. With `--base` and every merge base present, the scope
  is complete and it judges normally: a branch's own commits are
  almost always inside 50.

One place already says it, for one case
(`tools/relmap/src/run/committed.rs`: "its objects are not in this
repository (a shallow clone)").

### devenv

Deepens every checkout that has a `changelog/` during setup
(`git fetch --unshallow`; it worked through the cloud proxy in the
session this was verified in), and reports a checkout it could not
deepen. relmap's line above is the fallback for a checkout nobody
deepened.

### Verification

A fixture repository cloned at depth 2: `refs check` exits 3 with the
line and no rewrite suggestion; the same repository cloned whole
exits 0; `coverage --base` with the merge base inside the depth
judges normally.
