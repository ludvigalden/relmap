# Release lines

A release line is the set of components that share one version
sequence. A component in no line is never released: it has no version
to present (`relmap version` exits 2), no line verdict, and no place in
any release set, and coverage exempts a commit that reaches only such
components. Channels are
declared by the changelog configuration (`changelog/config.kdl`); a
line names the ones it releases on, and `relmap vet map` fails with
`RELMAP-LINK002` when a line names a channel the configuration does
not declare.

```kdl
repo demo {
    line demo {
        components "tools/cli" "pkg/rs/*"
        version-file "Cargo.toml" toml="workspace.package.version"
        version-file "tools/cli/Cargo.toml" toml="package.version"
        initial-version "0.1.0"
        tag "demo-v{version}"
        channels stable rc
        compat with=runtime required=#true
    }
    line runtime {
        components "pkg/es/runtime"
        version-file "pkg/es/runtime/package.json" json="/version"
        initial-version "1.0.0"
        tag "runtime-v{version}"
        channels stable
    }
}
```

- `components PATTERN...` — the line's members, as unit paths or
  patterns; at least one is required, and every pattern must match a
  component the map holds;
- `version-file PATH toml=KEY | json=POINTER | yaml=POINTER | plist=KEY | assign=KEY [spell=full|core]`
  — a manifest holding a copy of the line's version. Release records
  own the version, and relmap keeps each copy in step with them:
  `relmap versions` reports a file that disagrees with the line's
  latest release (`RELMAP-VER001`), `core.versions` makes that a
  failure of `relmap check` in every map that imports
  `$relmap/profiles/core/tools.kdl`, and `relmap versions --write`
  writes the release's version into the file:
  `relmap release prepare --write` runs it, so the release commit
  carries it. Only the
  value changes: comments, layout and quoting stay as they were. A
  TOML, JSON, XML property list or assignment file is written; a YAML
  one is not, and `--write` reports it (`RELMAP-VER004`) for a hand
  edit. When the file is a Cargo manifest (`Cargo.toml` with
  `toml="package.version"`, or `toml="workspace.package.version"` for
  the workspace's packages that take `version.workspace = true`), each
  `Cargo.lock` of the repository that locks one of those packages by
  path (an entry with no `source`) must hold the same version: the
  workspace's own lockfile, and that of another workspace that depends
  on them by path. A stale entry is `RELMAP-VER003`, and `--write`
  writes it, with the dependencies that name its old version. `PATH`
  may hold `*` globs. Exactly one of `toml`, `json`, `yaml`, `plist`
  or `assign` names the field, or `relmap vet map` fails with
  `KDLITH-BND013`, and `spell` says how the file writes the version:
  - `toml=KEY`: a TOML key path, its keys joined by `.`;
  - `json=POINTER` and `yaml=POINTER`: a pointer, as `/version`. A
    YAML file is read as YAML, its first document: a scalar it leaves
    unquoted (`MARKETING_VERSION: 1.4`) is the text it spells;
  - `plist=KEY`: a key of an XML property list's top-level dictionary,
    or a path of dictionary keys joined by `/`
    (`plist="Release/Version"`), whose value is a `<string>`. A binary
    property list is not read: `relmap versions` reports it
    unreadable, and `plutil -convert xml1 FILE` makes it XML;
  - `assign=KEY`: a line-oriented `KEY = VALUE` file, such as an
    xcconfig, a Java `.properties` file or a `.env` file. The value is
    that of the first line that assigns KEY, spaces around `=`
    optional; lines starting with `//` or `#` are comments, and so are
    skipped, as is a line assigning a longer key (`KEY_SUFFIX`). The
    value is the rest of the line, trimmed, with one pair of
    surrounding `"` or `'` quotes removed;
  - `spell=full`, the default: the file holds the release version as
    recorded; `spell=core`: it holds the version's `MAJOR.MINOR.PATCH`
    without prerelease and build metadata, so a release `1.4.0-rc.1`
    expects `1.4.0`, for a file whose version cannot carry a
    prerelease;
- `initial-version` — the line's first release version; a line that
  declares none starts at `0.1.0`;
- `tag "TEMPLATE"` — the git tag template a release seals under; a
  line that declares none uses `LINE-v{version}`, so `tag "demo-v{version}"`
  above restates the default and `tag "v{version}"` overrides it;
- `channels NAME...` — the channels the line releases on, and the ones
  a deployment target's environments bind to
  (`reference/deployments.md`);
- `fingerprint action=NS.ACTION` — the `kind=run` action on repo that
  prints, on stdout, what the line would ship: a manifest of its
  built artifact's files and their hashes, say, or the bytes of a
  bundle. The line's built digest is `blake3:` and the hash of that
  output, so the action must print the same bytes for the same build,
  and it must need no secret. A fingerprint naming no declared action,
  or one that is not `kind=run` on repo or is interactive, fails
  `relmap vet map` with `RELMAP-MAP030` (see "Releases by fingerprint"
  below);
- `compat with=LINE required=#BOOL` — the other line this line's
  releases state a supported range for. With `required=#true`, every
  release record of the line must carry a `compat LINE "RANGE"` entry,
  or `relmap vet changelog` fails with `RELMAP-LINK011`; with
  `required=#false`, the default, the entry is optional.

## When a line needs a release

A change whose impact is `public` or `breaking` and that reaches a
component of a line makes the line need a release, whether or not any
of its components declares an artifact with a delivery target. An
`internal` change only rebuilds what it reaches, and a `none` change is
recorded only. A line whose every channel is ephemeral is the
exception: public reach alone never makes it need a release, and only
a member that delivers an artifact does. Publishing stays with the
artifacts: `relmap decide` plans a release to publish only for a line
with a delivered artifact, and a line with nothing delivered is told
that its changes need a release record.

## Releases by fingerprint

Reach says which lines a change may alter; only the built artifact
says which it did. A line that declares a `fingerprint` is released by
it: `relmap changes release` runs the action for each such line whose
changes wait, in the working tree, and compares the digest with the
`built digest` its current release on the channel was written with.

- When they are equal, the line's build is unchanged: no release is
  written, and a carry record names the changes the line carries
  without a version (`reference/release_records.md`, Carry records).
  The changes count as released for the line, so `changes seal`,
  `pending` and `decide` no longer ask a release for them.
- When they differ, or the current release has no digest (it was
  written before the line declared its fingerprint), the line is
  released as without one, and its record keeps the digest as `built
digest="blake3:…"`.

`relmap built [LINE]...` runs the fingerprints and shows each digest
beside the current release's. It also checks the other way: a line
whose build changed while no pending change reaches it altered its
artifact through something its reach does not cover, and `built`
reports it as `RELMAP-REL007` and exits 1. Record a change that
touches the line, or widen its components. `--no-reach` leaves that
check out. `relmap publish` runs a line's
fingerprint again at the build commit of each release it mints whose
record keeps a `built` digest, in a clean checkout of that commit, and
refuses one that prints another digest (`RELMAP-PUB007`): the action
must set up what it builds from itself, through its `needs`.

`relmap deploy plan` uses the digest too (`reference/deployments.md`,
"The built digest"): a deployment whose stamp carries the built digest
of the release it should run is `live`, whatever build identity it was
stamped with.

A line without a fingerprint is released by reach alone, as above.

```kdl
line web {
    components "apps/web"
    fingerprint action=web.fingerprint
}
action fingerprint kind=run {
    on repo
    run "sh" "-c" "npm run --silent bundle && cd dist && sha256sum $(find . -type f | sort)"
}
```

## Templates

Template placeholders `{name}` expand when relmap reads them; a filter
spells the value, as in `{component.id|snake}` or `{path|basename}`.
`{version}` in a tag template yields the release version, so
`demo-v{version}` seals `0.2.0` as `demo-v0.2.0`. An artifact's `name`
template takes `{version}`, `{triple}`, `{binary}` and `{component}`
(`artifacts_targets.md`).
