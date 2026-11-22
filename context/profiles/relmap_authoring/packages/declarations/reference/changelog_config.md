# The changelog configuration

The configuration lives in `changelog/config.kdl`, one `changelog`
block. Every layer contributes one block: the built-in defaults are the
core layer, which a repository's block imports and overrides as the
repo layer. Keyed entries (`category`, `channel`, `exempt`,
`exempt-commit`) merge by name, a value both layers set takes the repository's, and declaration
order is display order across layers. `relmap config` prints the merged
result with the layer each value was taken from.

```kdl
changelog {
    import "$relmap/profiles/core/changelog.kdl"

    category dependencies label="Dependencies" bump=patch

    channel rc prerelease="rc" branch="main"
    channel preview prerelease="pre.{branch-slug}" branch="feature/*" ephemeral=#true
    channel maintenance branch="release/*" maintenance=#true

    exempt revert subject="Revert \""
    exempt risky subject="merge: " {
        unless {
            line "api"
            path "contracts/**"
        }
    }
    exempt stale subject="wip: " enabled=#false
    exempt-commit "c0ffee0000000000000000000000000000000029" reason="the bump changes no behaviour a user sees"

    zero-major breaking=major
    limits unit=graphemes {
        release-summary max=72
        change-summary max=50
    }
    defaults category=added impact=internal

    coverage {
        since "c0ffee0000000000000000000000000000000009"
    }

    locks granularity=month
    same-commit-code error

    metadata {
        window 3
    }

    markdown path="CHANGELOG.md"
}
```

## Categories

`category NAME label=TEXT bump=MAJOR|MINOR|PATCH|NONE` — what a public
change in the category implies. The built-in core layer declares
breaking, added, changed, fixed, performance, security, docs and
internal.

`zero-major breaking=BUMP` — how a breaking change bumps a 0.x version
(the built-in default is minor). A change is breaking here when its
impact is `breaking` or its category's bump is `major`, so a
`category breaking` change on a 0.x line takes this bump too; from 1.0
on it takes the major bump.

## Limits

`limits unit=graphemes` with `release-summary`, `release-paragraph`
and `change-summary` `max=N` ceilings. The built-in defaults are 49,
249 and 72.

## Defaults

`defaults category=NAME impact=IMPACT` — what a change that omits the
field gets (the built-in defaults are `changed` and `public`).

## Channels

`channel NAME branch=PATTERN prerelease=TEMPLATE ephemeral=#BOOL
maintenance=#BOOL` — `branch` is required: it is the branch pattern the
channel may publish from, and a channel without it fails to read
(`KDLITH-BND004`). The other properties are optional. A channel without
a prerelease template releases stable versions; the template may use
`{branch-slug}`. Ephemeral releases are
kept for audit and left out of exports. Maintenance releases patch an
older version and take no place in the metadata export's window.

## Coverage exemptions

`exempt NAME subject=PREFIX scoped=#BOOL negate=#BOOL enabled=#BOOL` —
a commit whose subject starts with the prefix needs no change record;
`(*)` in the prefix stands for any one scope, and a scoped exemption
also matches the `type(scope): ` form of a `type: ` prefix. `negate`
keeps every matched commit from being exempt by subject; `enabled`
turns an entry off without deleting it. An `unless` guard holds for a
commit that reaches one of the named lines or changes a path one of
the patterns matches, and blocks the exemption there. An exemption
whose subject carries the breaking marker is rejected
(`RELMAP-COV001`): a breaking change is never exempt by subject.

`exempt-commit HASH reason=TEXT` — one commit, named by its full hash,
needs no change record; the reason is required. It applies before any
subject pattern, so no negated pattern takes it away, and every run
that judges the commit says it with its reason (`RELMAP-COV013`, info).
A hash the repository's history does not hold fails the run
(`RELMAP-COV011`), and an abbreviated hash is rejected when the
configuration is read. A commit a change references as well is
accounted for by the reference, and its exemption, which excuses
nothing, is a warning (`RELMAP-COV012`). A commit behind the line's
last sealed release is not judged, so its exemption is not said.

The core layer exempts `changelog: `, `chore: ` and `docs: `, each
scoped. The `changelog` exemption fixes the subject of a commit that
only writes changelog records:

- `changelog: ` for change records (`changelog: record the pattern
scan`), the common case;
- `changelog(release): ` for release records (`changelog(release):
record the 0.2.0 release`);
- `changelog(<kind>): ` for the other, rarer records, named by their
  directory: `changelog(rewrite): ` for rewrite records,
  `changelog(config): ` for `changelog/config.kdl`.

Never `docs(changelog): `: it passes only through the `docs` exemption,
which a repository may narrow, and it files the records as
documentation.

`coverage { policy ERROR|WARN|IGNORE; since HASH }` — the coverage
policy, and the floor coverage starts at: the later of this commit and
the line's last sealed release. `since` only narrows.

## Locks, hooks and exports

- `locks granularity=MONTH|YEAR` — the period a committed lock archive
  covers (see `reference/library_locks_generated.md`);
- `same-commit-code ERROR|WARN|IGNORE` — whether a changelog commit
  may stage the code it describes;
- `metadata { window N }` — the metadata export's window: the last N
  stable releases of each line, maintenance releases left out (the
  built-in default is 5);
- `markdown path=PATH` — the committed markdown changelog, regenerated
  by the hooks and checked by `relmap map --check`; absent, none is
  kept.
