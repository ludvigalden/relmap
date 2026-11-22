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
- `version-file PATH toml=KEY | json=POINTER | yaml=POINTER` — a
  manifest holding a copy of the line's version, checked against the
  changelog's release records by `relmap versions`. Release records own
  the version; these files are read, never authoritative. Exactly one
  of `toml`, `json` or `yaml` names the field: a TOML key path, a JSON
  pointer, or a YAML pointer;
- `initial-version` — the line's first release version; a line that
  declares none starts at `0.1.0`;
- `tag "TEMPLATE"` — the git tag template a release seals under; a
  line that declares none uses `LINE-v{version}`, so `tag "demo-v{version}"`
  above restates the default and `tag "v{version}"` overrides it;
- `channels NAME...` — the channels the line releases on, and the ones
  a deployment target's environments bind to
  (`reference/deployments.md`);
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

## Templates

Template placeholders `{name}` expand when relmap reads them; a filter
spells the value, as in `{component.id|snake}` or `{path|basename}`.
`{version}` in a tag template yields the release version, so
`demo-v{version}` seals `0.2.0` as `demo-v0.2.0`. An artifact's `name`
template takes `{version}`, `{triple}`, `{binary}` and `{component}`
(`artifacts_targets.md`).
