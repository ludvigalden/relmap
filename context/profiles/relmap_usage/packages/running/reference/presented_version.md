# The presented version

`relmap version <COMPONENT>` prints the version a build of one
component presents. The base is the current release of the
component's line on the target channel (`--channel`; the default is
the line's only channel, else stable when the line releases on it):
its release of highest precedence there, sealed or not. A channel
with no release takes the line's current release over its channels
that are not ephemeral, and a line with none its declared initial
version (`base_from` is `channel`, `line` or `initial`):

    $ relmap version pkg/rs/ledger
    0.3.0+unknown.db8bae5ad9d7
    $ relmap version pkg/rs/ledger --channel rc
    0.4.0-rc.2+unknown.7f4989e9ca49

A change counts as released only on the target channel: a release
record of the line on that channel includes it without deferring it,
or carries it through the record it is built on or promotes. A build
targeting stable is unknown while a change its release needs is
released only on `rc` or only in a preview.

The presented version is the base, or the base plus one marker:

| Presented        | State   | When                                                                                                                                                                          |
| ---------------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `<base>`         | clean   | every commit on the component's line since the base release is accounted for, and no unreleased change the component's release needs is pending                               |
| `<base>+unknown` | unknown | the build cannot be judged: a change the component's release needs is unreleased, or a commit on its line is undeclared, or git is absent or the tree is outside a repository |
| `<base>+dirty`   | dirty   | forced on this device (below) and not yet cleared                                                                                                                             |

`--json` prints one document with the envelope (`schema`, `query`),
the `component`, the `line`, the `channel`, the `base` and where it
came from (`base_from`), the `presented` version, the `state` object
(`unknown`, `dirty`, `undeclared_evaluated`, `undeclared` with each
undeclared commit's `commit` and `subject`, and `short_hash` when the build
is unknown because changes its release needs are unreleased: the
short hash of those changes), and `map_local`, as every JSON document
carries it:

    $ relmap version pkg/rs/ledger --json
    {
      "schema": 1,
      "query": "version",
      "component": "pkg/rs/ledger",
      "line": "tern",
      "channel": "stable",
      "base": "0.3.0",
      "base_from": "channel",
      "presented": "0.3.0+unknown.db8bae5ad9d7",
      "state": {
        "unknown": true,
        "dirty": false,
        "undeclared_evaluated": false,
        "undeclared": [],
        "short_hash": "db8bae5ad9d7"
      },
      "map_local": null
    }

## Degradation, not failure

`relmap version` is the one verb that degrades instead of failing
when git cannot serve it. Without git on PATH it prints
`<base>+unknown`, exits 0, and notes on stderr:
`relmap: note: git is not on PATH, so undeclared commits were not
looked for and the build is unknown`. The same degradation applies
outside a git repository. Other git failures still exit 1.

## The force state

`relmap version <COMPONENT> --force` presents this device's builds of
the component as `<base>+dirty` until a newly declared change the
component's release needs clears it. The state lives in a file under
`relmap/force/` in the user cache directory, so it persists across
runs on the same device and never touches the repository:

    $ relmap version pkg/rs/ledger --force
    0.3.0+dirty
    $ relmap version pkg/rs/ledger
    0.3.0+dirty

`relmap export --state <FILE>` embeds this state (the saved output of
`relmap version --json`) in the exported records.
