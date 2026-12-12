# Release records

A release record names its line; the line and the version together
identify it, and a version is declared by exactly one release record —
a second declaration fails `relmap vet changelog` with
`KDLITH-REF002`.

Two file shapes carry a record, both under
`changelog/releases/YYYY/MM/DD/`, dated like every changelog record:

- the flat form `<line>-<version>.kdl`;
- the directory form `<line>-<version>/release.kdl`, for releases with
  curated per-component notes files beside it.

A repository that has released nothing yet needs no
`changelog/releases/` directory: an absent one reads as no releases,
so `coverage`, `version`, `latest`, `decide` and `export` answer from
the changes and the history alone. A `changelog/releases` path that
exists but is no directory, or cannot be read, still fails them, and
the message names the unreadable path.

A file stem never starts with a digit, so a release file is always
line-prefixed. The path and the record must agree: a record whose
path names one `<line>-<version>` but declares another — say
`tern-0.3.4/release.kdl` declaring `0.3.3` — fails `relmap vet
changelog` with `RELMAP-PATH002`. A `release.kdl` whose parent
directory begins with a digit — `2026/10/02/0.3.0/release.kdl` —
fails with `RELMAP-PATH001`.

The two shapes above are the conventional ones, but they are not the
only ones relmap reads. A `release.kdl` in any other directory under a
date — say `2026/10/02/curated/release.kdl` — passes `relmap vet
changelog` and is a real release of the line and version it declares:
`relmap list releases` lists it, exports carry it, and it can change
the version `relmap version` presents. Keep release records in the two
conventional shapes so that a stray file does not become a release.
A `release.kdl` nested inside a `<line>-<version>` directory is read
as a notes file for the unit its path below `<line>-<version>` names.

```kdl
release demo version="0.1.0" channel=stable {
    summary "First demo release"
    paragraph "The console gains a widget and the ledger caches rate tables."
    includes add-console-widget ledger-cache
    compat runtime ">=1.0.0 <2.0.0"
    section added {
        item "Add a widget to the console" covers=add-console-widget
    }
    section performance {
        item "Cache parsed rate tables per process" covers=ledger-cache
    }
    defer ledger-cache reason="held for the next release"
}
```

- `version` — the released version, semver without build metadata:
  metadata marks presented builds, never recorded releases;
- `channel NAME` — a channel the configuration declares;
- `summary` and `paragraph` — the one-liner and the paragraph; both are
  required, and their configured limits apply;
- `branch` — the branch an ephemeral release was cut on;
- `base` — an earlier prerelease of the same line this one builds on;
- `promotes` — the prerelease a stable release takes over by
  reference: the promoted record's changes are carried, never copied;
- `includes CHANGE...` — the changes the release carries; every
  reference must resolve;
- `defer CHANGE... reason=TEXT` — pending changes held back, with the
  reason;
- `compat LINE "RANGE"` — the range of another line this release
  supports; required when the release's line declares
  `compat with=LINE required=#true` (`RELMAP-LINK011` otherwise).
  RANGE uses npm comparators: one or more sets joined by `||`, each a
  space-separated list of comparators that must all hold, each `>=`,
  `<` or `=` followed by a full `MAJOR.MINOR.PATCH` version with an
  optional prerelease (`">=1.0.0 <2.0.0 || =3.0.0"`). Any other form,
  such as `^1.0.0`, `~1.0.0`, `1.x` or a bare version, fails with
  `RELMAP-REL004`, in `vet changelog` and in every verb that reads the
  release records;
- `section NAME { item "TEXT" covers=CHANGE }` — grouped items keyed by
  the configuration's categories; an item names the change it covers,
  which must be a declared change (`KDLITH-REF001` otherwise), or omits
  `covers` to add release prose that lists in its section beside the
  covered items and that a component filter never drops;
- `built digest="blake3:…"` — the line's built digest when the record
  was written: the hash of what the line's `fingerprint` action
  printed (`reference/release_lines.md`, Releases by fingerprint).
  `relmap changes release` writes it for a line that declares a
  fingerprint, and the next run compares the line's digest with it.
  Like a seal it is not content: it leaves the release's identity
  unchanged;
- `sealed at=HASH` — marks the release ready to publish; HASH names the
  commit the record was sealed at, which bounds its line's coverage.
  A bare `sealed`, with no `at`, names no commit, so it can be written
  in the same commit as the record and no rebase invalidates it: relmap
  takes the commit that wrote the seal on the first-parent history, the
  record's release commit (the merge that brings it in, once merged),
  or HEAD while the seal is not committed yet.
  A record without it is open: it may sit on the branch collecting
  changes, and `relmap decide` does not publish it. A seal is not
  content: it leaves the release's identity unchanged, so adding it
  regenerates no version file. A name a sealed record uses that the
  map or the configuration has dropped since passes `relmap vet
changelog` where that commit held it (see "Released changes" in
  [change records](change_records.md)).
- `yanked reason="TEXT"` — on a sealed release only
  (`RELMAP-REL005`): the release must not run anywhere any more.
  Merging the record with it is the approval, as a release's is. Like
  a seal it is not content: the identity and the version files stay as
  they are. The release below it that is not yanked is then the
  channel's current release: the delivery export stops naming the
  yanked one, `relmap decide` never publishes a yanked release it has
  not published (`none`, `release is yanked`), and every deployment
  running it rolls back to the highest published release that is not
  yanked (`reference/deployments.md`). Registry channel tags, npm
  deprecation and the forge's release are left as they are.

A release's release commit is the commit of the branch's first-parent
history that introduced its record's seal as it stands: of the newest
run of first-parent commits that touched the record (in the directory
form, anything under its directory) and left its `sealed` as it is
now, the oldest. That is usually the commit that sealed it, or the
merge that brought the sealed record in. A later rewrite of the record
that keeps its seal, such as a reformatting of every record, does not
move it; a new seal (another `sealed at=`) does, so a record resealed
before publication is built where it was resealed. `relmap decide`
builds the release at that commit, and its tag must name it, or an
ancestor of it whose record is the same file (in the directory form,
the same directory): a later commit of the first-parent history that
only brought the record in as it stood, such as a merge pushed as the
branch whose other parent held it, does not move a published release.
Nor does a tag at a later commit that brought the record in as it
stands on its own first-parent line: a release sealed on a branch is
tagged at the merge, and read from that branch, or from one made from
it, its release commit is the branch's seal commit, which the merge
holds. A tag at the newest first-parent commit that touched the record, or at
such an ancestor of it, names the release too: that is where relmap
placed release commits before. Any other tag is `tag-moved`
(`RELMAP-DEP017`), for `decide` and for a deployment alike.

## Writing and sealing records

`relmap changes release --write` writes the next open record of each
line whose changes wait, with `includes` naming every change the line
needs that no release of it carries, at the version the largest bump
gives. For a line that declares a fingerprint, the record keeps the
line's `built digest`; when that digest equals the one of the line's
current release, a carry record is written in place of a release
(Carry records, below). Write its `summary` and `paragraph` (or pass `--summary` and
`--paragraph`), commit it, then `relmap changes seal --write` adds
`sealed at=` with the commit that recorded it. `relmap changes seal
--write --no-commit` writes a bare `sealed` instead, before the record
is committed, so the record and its seal land in one commit and the
merge of its pull request is where it is sealed. `seal` refuses a record
that leaves a change its line needs unaccounted: a sealed record with
no `includes` is a release `relmap decide` refuses as `unreleased-code`
for every commit it holds.

## Carry records

A carry record names changes a line carries without a version: its
fingerprint printed the same digest as its current release was built
with, so its artifact is unchanged and no release was written.
`relmap changes release --write` writes one at
`changelog/releases/YYYY/MM/DD/carries/<line>-<version>.kdl`, VERSION
being the release whose build the line still ships; a second run the
same day adds its changes to the same file.

```kdl
carry web version="1.4.0" {
    includes shared-model-field
    built digest="blake3:9f2c…"
}
```

- `version` — the line's release whose build is unchanged; a version
  the line has no record of fails `relmap vet changelog` with
  `RELMAP-REL006`, and a line the map does not declare with
  `RELMAP-LINK003`;
- `includes CHANGE...` — the changes the line carries; at least one;
- `built digest` — the digest the fingerprint printed, equal to the
  release's.

A change a carry record names counts as released for its line on the
release's channel: `relmap pending` leaves it out, `changes seal`
counts it accounted for, and `relmap decide` never reports it as
`unreleased-code` of a later release of the line. A carry is no
release: it has no tag, publishes nothing and needs no seal.

## Notes files

In the directory form, `notes UNIT` files beside `release.kdl` curate
one component's rendering, replacing the notes its included changes
carry. The unit must be a component of the line, or `relmap vet
changelog` fails with `RELMAP-LINK010`.

```kdl
notes "tools/cli" {
    paragraph "Curated notes replace the notes the included changes carry."
    item "The widget is off by default" covers=add-console-widget
}
```
