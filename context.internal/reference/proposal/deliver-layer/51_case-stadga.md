# Case study: Stadga

The same platform family with a heavier policy surface. Delivery
tooling totals 19,080 lines across the same pieces plus an identity
layer:

| Piece                                                                                                              | Lines | Fate under this proposal                                                                                                                  |
| ------------------------------------------------------------------------------------------------------------------ | ----: | ----------------------------------------------------------------------------------------------------------------------------------------- |
| Topology library: identity overlay model and issuer map                                                            | 1,221 | port: the layer's first-class identity model — overlays (762) and issuer map (459) become declared identity assertions, not special cases |
| Topology library: binding declarations                                                                             |   296 | delete: bindings become map runtime edges, as in Skerry                                                                                   |
| Topology library: parsing, checking and environment model                                                          | 2,858 | delete: absorbed by map declarations and declared non-code inputs                                                                         |
| Topology library: generators plus the standalone generator tool                                                    | 1,952 | port (configuration generation), declared in Stadga's map as `generate` actions                                                           |
| Release tool: delivery legs (deliver, artifacts, plan, status)                                                     | 1,234 | port, semantics preserved; channels are production-only (single-channel promotion)                                                        |
| Release tool: account-layout reader                                                                                |   144 | port: the kept format of decision 6, `40_decisions.md`                                                                                    |
| Release tool: gate reading, dependency closure, version-state writes (with the standalone workspace-graph crate)   | 1,735 | delete: absorbed by changelog release records, map edges and relmap's version and reach verbs                                             |
| Release tool: Go module lane (325) and TypeScript import tracking (130)                                            |   455 | port: per-ecosystem version schemes and check legs — the mixed-language requirement                                                       |
| Release tool: snapshot self-check                                                                                  |   186 | delete: superseded by the fixture pattern (`80_verification.md`)                                                                          |
| Release tool: plumbing and dispatch (command dispatch, report and coverage, shared utilities, Terraform-stack leg) |   756 | split: dispatch and reporting port with their legs; the Terraform-stack leg is deleted with the topology model                            |
| Platform CLI wrapper                                                                                               |   296 | port (platform CLI)                                                                                                                       |
| Contract generator (plus its 232-line OpenAPI support crate)                                                       | 6,212 | port (contract generation), per provisional decision 2, `40_decisions.md`                                                                 |
| Bootstrap tool                                                                                                     | 1,735 | port (bootstrap), per provisional decision 3, `40_decisions.md`                                                                           |

The rows sum to 19,080 lines: roughly **13,900 ported**, roughly
**5,200 deleted**, with the identity layer the largest single
addition beyond Skerry's shape.

Stadga deploys through **18 `release.toml` gates** — 8 apps, 6
services, 4 background workers, all production-only. Earlier surveys
of this repository (and this proposal's own first draft) recorded
"126" or "127 gates": both figures counted every tracked
`release.toml` file in the tree. At the surveyed revision the tree
carries 126 such files, but 108 of them are inputs to the release
tool's own self-check suite in its testdata tree — fixtures, not
gates. Any sizing premised on the fixture-inclusive count overstates
this migration by an order of magnitude and must be re-cut against
the 18 real gates. The 108 fixture files are not waste under this
proposal: they become fixture cases directly, exactly as Skerry's
snapshot cases do (`80_verification.md`).

Stadga is the generalization stress test. If the layer's model is
shaped around Skerry's two-channel, workers-plus-services picture,
Stadga's migration re-cuts painfully: production-only promotion,
identity overlays and issuer bindings must be first-class or cleanly
extensible, not special cases. Shaping the layer's core against both
repositories at once — and against the taxonomy in `60_taxonomy.md` —
is the design pass's central structural task.
