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
   runs `wrangler` deploys, version deploys and migrations. It demands
   `--operator NAME` and takes first-deploy secrets as JSON on
   standard input. The first draft's "the prior art is cautious"
   described Skerry alone.
2. **The "Go module lane" is not a version scheme.** `gomod.rs` is a
   dependency rule: a container may depend only on `pkg/go`, its own
   module and the standard library. `tsimports.rs` scans import
   specifiers for the same kind of rule. Every version is SemVer, and
   the `go.mod` files exist only in test data.
3. **"Identity overlays" are not an identity model.** `overlay.rs` is
   the overlay of the local stack only — fakes, test deployables, a
   test caller, a clock — in a file that is never committed. Only the
   issuer map is identity policy, and it is application policy: which
   component may mint which kind of token.

And two facts the first draft did not carry: Stadga has no readiness
checks and mints no credentials ("No subcommand reads the Cloudflare
account"), and its bootstrap tool writes a local database only.

## What each piece becomes

| Piece                                                               | Lines | On relmap                                                                      |
| ------------------------------------------------------------------- | ----: | ------------------------------------------------------------------------------ |
| Release tool: gate reading, dependency closure, version writes      | 1,735 | deleted: release records, withdrawals, relmap's graph and reach                |
| Release tool: Go module rule (325) and TypeScript import scan (130) |   455 | deleted: map `rule` nodes over inferred edges, once relmap evaluates rules     |
| Release tool: plumbing and dispatch                                 |   756 | split, as in Skerry                                                            |
| Release tool: delivery legs (deliver, artifacts, plan, status)      | 1,234 | stays, taking versions and order from the delivery document; it still executes |
| Release tool: account-layout reader                                 |   144 | stays                                                                          |
| Release tool: snapshot self-check                                   |   186 | stays: the tool's own test                                                     |
| Platform command wrapper                                            |   296 | stays                                                                          |
| Topology library: binding declarations                              |   296 | stays; shrinks with a JSON topology source                                     |
| Topology library: parsing, checking and environment model           | 2,858 | stays; shrinks with a JSON topology source                                     |
| Topology library: generators, and the generator tool                | 1,952 | stays                                                                          |
| Topology library: local-stack overlay                               |   762 | stays                                                                          |
| Topology library: issuer map                                        |   459 | stays: application policy                                                      |
| Contract generator and its OpenAPI support crate                    | 6,212 | stays: not delivery                                                            |
| Bootstrap tool                                                      | 1,735 | stays: not delivery; it never contacts an account                              |

| Outcome                                  | Lines |
| ---------------------------------------- | ----: |
| Deleted outright                         | 2,190 |
| Split                                    |   756 |
| Stays: the delivery tool                 | 1,860 |
| Stays: topology, generators, local stack | 6,327 |
| Stays: not delivery                      | 7,947 |

The first draft sized "roughly 13,900 ported". Nothing is ported.

## What Stadga tests

Stadga was called the generalization stress test. What it actually
tests, against the surveyed code, is narrower:

- **One channel.** `stable` alone. Nothing in the delivery document
  assumes two.
- **A tool that runs.** Its tool executes, with a named operator, and
  goes on doing so. Nothing in this proposal has a view on that
  (`20_hand-off.md`).
- **The shared-tool question.** Its command wrapper, generators and
  delivery legs are near copies of Skerry's. Once both repositories
  have adopted, the two tools side by side are the evidence
  `30_tools.md` asks for.
- **Dependency rules as data.** Its Go module rule and its rule about
  importing another service's event types are the first real `rule`
  nodes relmap's evaluator has to express.

What it does not test, and the first draft said it did: channel
models beyond one or two, non-SemVer versions, a first-class identity
model.
