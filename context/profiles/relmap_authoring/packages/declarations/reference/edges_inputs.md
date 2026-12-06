# Dependency edges and non-code inputs

Edges inference reads from manifests, from the local paths a manifest
or an infrastructure file names (a kustomization's resources, a chart's
`file://` dependency, a Terraform module's source;
`reference/profile_documents.md`) and from imports carry a kind, and
every edge kind fixes how a change crosses the edge by default. The
map declares the edges inference cannot see, and suppresses the ones it
sees wrongly. Direction is consumer first, dependency second.

## Declared edges

```kdl
repo demo {
    edge "services/api" "apps/console" kind=ships
    edge "apps/console" "pkg/es/runtime" kind=build rebuild=if-public
    suppress "apps/console" "pkg/es/client" reason="devDependency of the console's e2e harness; never bundled"
}
```

The edge kinds: `build`, `runtime`, `contract`, `generates`, `ships`,
`data`, `tooling`, `none`.

`rebuild` and `release` narrow or widen what the edge implies for its
consumer: `always`, `if-public` (only when the change reaches the
consumer publicly), or `never`.

`suppress CONSUMER DEPENDENCY reason=TEXT` removes an inferred edge,
with the reason recorded. Every consumer and dependency a declared edge
or suppression names must be a unit the map holds, or `relmap vet map`
fails with `RELMAP-LINK001`.

## Non-code inputs

An input names files a component consumes without depending on another
unit. The input kind fixes the edge kind its consumers get; a required
input matching no file is an error, never an empty set.
A marker file an input covers marks no unit, so the manifests of a
fixture corpus never become components (see
`reference/profile_documents.md`). One the input's own consumers lie
at or below still marks its directory: a workspace's lockfile and root
manifest, named as an input its members consume, keep the workspace.
An input that names a marker file for consumers elsewhere unmakes the
workspace or component it marks; outside fixture data `vet map` warns
of it (`RELMAP-MAP029`). Name the files the input reads beside the
manifest instead.

```kdl
repo demo {
    input rates kind=data {
        glob "data/rates/*.csv"
        consumers "pkg/rs/ledger"
    }
    input api-migrations kind=migrations {
        glob "*.sql" {
            in-dir "services/api/migrations"
        }
        consumers "services/api"
        ordering before=code
    }
    input api-contract kind=contract {
        path "contracts/openapi/api.yaml"
        consumers "pkg/es/client" "services/api"
    }
    input patches kind=patch {
        glob "*.patch" {
            in-dir "patches"
        }
        consumers "apps/console"
    }
    input stack kind=topology {
        glob "*.tf" {
            in-dir "infra/stack"
        }
        infer terraform-bindings
    }
    input site-output kind=generated committed=#false {
        path "gen/site"
        produced-by "apps/console"
        drift check
    }
}
```

The input kinds: `data`, `migrations`, `contract`, `patch`, `topology`,
`generated`.

- `glob PATTERN...` (optionally `in-dir`) or `path PATH...` — the
  files the input covers;
- `consumers UNIT...` — the units that consume it;
- `required=#BOOL` — an optional input may match no file (default
  `#true`);
- `ordering before=code` — the input applies before the code that
  owns it ships, as migrations do;
- `infer NAME` — a named inference the input invokes, such as the
  terraform binding inference that turns a stack's literal service
  bindings into runtime edges, whether written as nested binding
  blocks or as entries of a `bindings` attribute
  (`reference/profile_documents.md`);
- `produced-by UNIT` — for a generated input, the unit whose build
  produces it;
- `committed=#BOOL` — an input that is never committed is checked by
  fingerprint against its producer, not by existence;
- `drift check|ignore` — whether a drift between the declared output
  and its fingerprint is reported.
