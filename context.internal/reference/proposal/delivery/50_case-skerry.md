# Case study: Skerry

Surveyed read-only at `b4ce9d7`. Line counts are of Rust source under
`tools/` and `pkg/rs`, as the first draft measured them; they were
confirmed to sum to 14,623 and not otherwise re-measured.

A multi-service platform on one platform with two accounts, staging
and production. Twelve delivered components (3 apps, 6 services, 3
background workers) and two Terraform environments, each with a
`release.toml` holding a `[staging]` and a `[production]` version: 14
files, 28 channel tables. No release tags, no changelog, no map.

## What the tool does

- `deliver` lists platform commands and never runs one that changes
  the account. With `--dry-run` it runs each leg's offline form.
- Order: migrations, uploads, the readiness gate, traffic shifts.
  With a failed gate no traffic shift is listed.
- `ready` runs six kinds of fail-closed check over an account state
  that comes either from a snapshot file or from read-only probes.
  Most of what it checks — queues, DNS records, email routing and
  sending, databases — its own Terraform modules also declare.
- For one probe it mints a ten-minute read-only token and revokes it.
- `status` and `plan` compare gate files with a layout file the
  operator supplies. Nothing reads the deployed version live.
- `promote` copies a staging version to production once the staging
  layout shows it ran, with a standing `--waive-staging`.
- The two Terraform gates sit at `0.0.0` and are listed under `not
covered`: Terraform is gated but not delivered.

## What each piece becomes

relmap takes over what it decides. Everything the tool does to an
account stays in the tool (`30_tools.md`).

| Piece                                                                           | Lines | On relmap                                                                                                         |
| ------------------------------------------------------------------------------- | ----: | ----------------------------------------------------------------------------------------------------------------- |
| Release tool: gate reading, dependency closure, version writes, workspace graph | 1,610 | deleted: release records, withdrawals, relmap's graph and reach                                                   |
| Release tool: credentials                                                       |   315 | deleted when the tool is hosted by `relmap run`: `cloudflare.cf-profile` mints and revokes                        |
| Release tool: plan and status                                                   |   586 | split: version and ordering facts come from the delivery document; the account-facing listing stays               |
| Release tool: plumbing and dispatch                                             | 1,191 | split: import scanning for dependency rules goes to map rules; target loading goes with the gates; the rest stays |
| Release tool: readiness checks                                                  | 1,480 | stays                                                                                                             |
| Release tool: delivery planning                                                 |   449 | stays, taking its order from the document                                                                         |
| Release tool: artifacts                                                         |   361 | stays                                                                                                             |
| Release tool: snapshot self-check                                               |   460 | stays: it is the tool's own test                                                                                  |
| Platform command wrapper                                                        |   522 | stays                                                                                                             |
| Topology library: model                                                         | 1,782 | stays; shrinks to almost nothing if the topology moves to a JSON file Terraform reads (`30_tools.md`)             |
| Topology library: generators, and the generator tool                            | 1,155 | stays                                                                                                             |
| Contract generator and its OpenAPI support crate                                | 3,985 | stays: not delivery                                                                                               |
| Bootstrap tool                                                                  |   727 | stays: not delivery                                                                                               |

| Outcome                        | Lines |
| ------------------------------ | ----: |
| Deleted outright               | 1,925 |
| Split                          | 1,777 |
| Stays: the delivery tool       | 3,272 |
| Stays: topology and generators | 2,937 |
| Stays: not delivery            | 4,712 |

The first draft sized "about 10,250 ported" into a shared layer.
Under this proposal nothing is ported and about two to three thousand
lines are deleted. That is a smaller number than any earlier revision
claimed, and it is the honest one: relmap removes the duplicated
deciding, and leaves the doing where it is.

The 6,200 lines that stay as delivery tool, topology and generators
are what a shared tool would be judged against
(`30_tools.md`), once Stadga's copy is beside them.

## What adoption needs that Skerry does not have

- **A map and a changelog.** Twelve lines, one per delivered
  component, on `rc` and `stable`.
- **Edges for its service bindings.** Today they are literals in
  `infra/terraform/stack/*.tf`, in a form relmap's inference does not
  read. Declared as `edge` nodes, or inferred from a JSON topology
  file.
- **Adoption without redelivery.** Every Worker runs the version its
  gate names. A first release record per line at that version makes
  the delivery document say what is already live.
- **A live answer to "which build is running".** Its tool has never
  had one; `status` reads a file an operator supplies. This is the
  tool's to add, not relmap's.

## What Skerry keeps deciding for itself

- That its tool lists commands and does not run them.
- Whether production waits for staging; its standing waiver is its
  own.
- Its Terraform environments: applied by hand through Terraform,
  declared to relmap as a `topology` input.
- Its readiness checks.
