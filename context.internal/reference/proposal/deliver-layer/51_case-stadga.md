# Case study: Stadga

Surveyed read-only at `bc264cc` (the first draft read `c0df324`; the
Rust totals are identical). Delivery tooling totals 19,080 lines.

The same platform family with a heavier policy surface: 18 delivered
components (8 apps, 6 services, 4 background workers), each with a
`release.toml` holding one `[production]` version. Every gate is at
`0.0.0`: nothing is deployed yet. The tree carries 126 `release.toml`
files; 108 are inputs to the release tool's own self-check and are
fixtures, not gates.

## Three corrections to the first draft

1. **Stadga's tool is an executor.** `deliver` without `--dry-run`
   runs `wrangler` deploys, version deploys and migrations. It
   demands `--operator NAME` and takes first-deploy secrets as JSON
   on standard input. The first draft's "the prior art is cautious"
   described Skerry alone.
2. **The "Go module lane" is not a version scheme.** `gomod.rs` is a
   dependency rule: a container may depend only on `pkg/go`, its own
   module and the standard library. `tsimports.rs` scans import
   specifiers for the same kind of rule. Every version is SemVer, and
   the `go.mod` files exist only in test data. The "mixed-language
   requirement" the first draft drew from this row does not exist in
   this repository.
3. **"Identity overlays" are not an identity model.** `overlay.rs` is
   the overlay of the local stack only — fakes, test deployables, a
   test caller, a clock — in a file that is never committed, and
   every command refuses a stack that carries one. Only the issuer
   map is identity policy, and it is application policy: which
   component may mint which kind of token.

And two facts the first draft did not carry: Stadga has no readiness
checks and mints no credentials ("No subcommand reads the Cloudflare
account"), and its bootstrap tool writes a local database only — "the
Cloudflare account is never contacted: no flag and no code path could
enable it".

## Fate

| Piece                                                               | Lines | Fate                                                                                                                       |
| ------------------------------------------------------------------- | ----: | -------------------------------------------------------------------------------------------------------------------------- |
| Topology library: local-stack overlay                               |   762 | port to the Cloudflare adapter with the local-environment generator                                                        |
| Topology library: issuer map                                        |   459 | stays in Stadga as its own check; the data rides as binding attributes and is rendered into configuration as opaque values |
| Topology library: binding declarations                              |   296 | delete: bindings as map data                                                                                               |
| Topology library: parsing, checking and environment model           | 2,858 | delete, once relmap carries bindings, resources and environments as data (`72_prerequisites.md`, items 3 and 4)            |
| Topology library: generators, and the generator tool                | 1,952 | port to the adapter, as in Skerry                                                                                          |
| Release tool: delivery legs (deliver, artifacts, plan, status)      | 1,234 | port to the adapter (`steps`, `run`), semantics preserved; live execution already exists and is kept                       |
| Release tool: account-layout reader                                 |   144 | port as the adapter's observation payload                                                                                  |
| Release tool: gate reading, dependency closure, version writes      | 1,735 | delete: release records, withdrawals and the map's graph                                                                   |
| Release tool: Go module rule (325) and TypeScript import scan (130) |   455 | delete: map `rule` nodes over inferred edges, once relmap evaluates rules (`72_prerequisites.md`, item 7)                  |
| Release tool: snapshot self-check                                   |   186 | delete; its cases become fixture cases                                                                                     |
| Release tool: plumbing and dispatch                                 |   756 | split: rewritten around the engine                                                                                         |
| Platform command wrapper                                            |   296 | port, adapter-internal; merged with Skerry's                                                                               |
| Contract generator and its OpenAPI support crate                    | 6,212 | outside the layer: a tool of its own                                                                                       |
| Bootstrap tool                                                      | 1,735 | outside the layer: stays in Stadga; it never contacts an account                                                           |

| Fate              | Lines |
| ----------------- | ----: |
| Port outright     | 4,388 |
| Delete outright   | 5,530 |
| Split rows        |   756 |
| Stays in Stadga   |   459 |
| Outside the layer | 7,947 |

Against the first draft's "roughly 13,900 ported", the port is under
a third. The two command wrappers and the two generator sets are near
copies and merge into one adapter, so the code that lands is smaller
again than the sum of the two "port" rows.

## What Stadga tests in the design

Stadga was called the generalization stress test. Against the
surveyed code, what it actually stresses is narrower and sharper:

- **One channel.** `stable` alone. Nothing in the manifest or the
  engine assumes two.
- **Execution.** Its production environment is `apply executed`, with
  a named operator: the same demand its tool makes today
  (`30_authority.md`).
- **Build once per version.** Its rule that one artifact is built per
  version and that artifact is delivered is the engine's keyed-by-build
  cache.
- **More binding kinds.** `var`, `rate_limit`, `jurisdiction`, and
  attributes such as a queue's `job`. Binding kinds and attributes
  must be library data from the start (`72_prerequisites.md`, item 3),
  or the model re-cuts on its second consumer.
- **No readiness.** The adapter's checks arrive from Skerry. Stadga
  gains them at migration; whether each holds for its account is
  found by planning against it, not assumed.

What it does not stress, and the first draft said it did: channel
models beyond one or two, non-SemVer versions, a first-class identity
model.
