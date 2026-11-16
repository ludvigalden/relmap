# Case study: Skerry

Surveyed read-only at `b4ce9d7`. Line counts are of Rust source under
`tools/` and `pkg/rs`, as the first draft measured them; they were
confirmed to sum to 14,623 and not otherwise re-measured.

A multi-service platform on one platform with two accounts, staging
and production. Twelve delivered components (3 apps, 6 services, 3
background workers) and two Terraform environments, each with a
`release.toml` holding a `[staging]` and a `[production]` version:
14 files, 28 channel tables. No release tags, no changelog, no map.

## What the tool does

- `deliver` lists platform commands and never runs one that changes
  the account. With `--dry-run` it runs each leg's offline form.
- Order: migrations, uploads, the readiness gate, traffic shifts.
  With a failed gate no traffic shift is listed.
- `ready` runs six kinds of fail-closed check over an account state
  that comes either from a snapshot file or from read-only probes;
  both fill one structure. KV, R2, service and secret bindings have
  no check.
- For one probe it mints a ten-minute read-only token and revokes it.
- `status` and `plan` compare gate files with a layout file the
  operator supplies. Nothing reads the deployed version live.
- `promote` copies a staging version to production once the staging
  layout shows it ran, with a standing `--waive-staging`.
- The two Terraform gates sit at `0.0.0` and are listed under `not
covered`: Terraform is gated but not delivered.

## Fate

| Piece                                                                           | Lines | Fate                                                                                                                                                                    |
| ------------------------------------------------------------------------------- | ----: | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Release tool: readiness checks                                                  | 1,480 | port to the Cloudflare adapter (`check`, and the probes to `observe`), semantics preserved                                                                              |
| Release tool: delivery planning                                                 |   449 | split: the steps per delivery port to the adapter; phase order and gating are the engine's, written once and generic                                                    |
| Release tool: artifacts                                                         |   361 | port to the adapter (`package` steps); the keyed-by-build cache is the engine's                                                                                         |
| Release tool: plan and status                                                   |   586 | split: ordering comes from the manifest and the comparison is the engine's; the account-facing listing ports to the adapter                                             |
| Release tool: credentials                                                       |   315 | delete: `cloudflare.cf-profile` already mints and revokes under relmap's run half                                                                                       |
| Release tool: gate reading, dependency closure, version writes, workspace graph | 1,610 | delete: release records, withdrawals and the map's graph                                                                                                                |
| Release tool: plumbing and dispatch                                             | 1,191 | split: the account-layout reader ports as the adapter's observation payload; import scanning is deleted with the dependency rules; dispatch and reporting are rewritten |
| Release tool: snapshot self-check                                               |   460 | delete; its cases become the adapter's fixture cases                                                                                                                    |
| Topology library: model                                                         | 1,782 | delete, once relmap carries bindings and resources as data (`72_prerequisites.md`, item 4); not before                                                                  |
| Topology library: generators, and the generator tool                            | 1,155 | port to the adapter: the typed environment and local stack as `generate` actions, deploy configuration as `render` steps                                                |
| Platform command wrapper                                                        |   522 | port, adapter-internal                                                                                                                                                  |
| Contract generator and its OpenAPI support crate                                | 3,985 | outside the layer: a tool of its own; its one coupling, service bindings, is a lookup in the graph document                                                             |
| Bootstrap tool                                                                  |   727 | outside the layer: stays in Skerry as a named-only action; it writes application rows                                                                                   |

In round numbers, against the first draft's "about 10,250 ported":

| Fate              | Lines |
| ----------------- | ----: |
| Port outright     | 3,518 |
| Delete outright   | 4,167 |
| Split rows        | 2,226 |
| Outside the layer | 4,712 |

The port is about a third of what the first draft sized. The split
rows are mostly rewritten rather than moved: what in them is generic
is the engine's and exists once.

## What the migration needs that Skerry does not have

- **Live observation of deployed versions.** New adapter work; the
  tool's live mode was never built.
- **A map and a changelog.** Twelve lines, one per delivered
  component, on `rc` and `stable`.
- **Bindings as data.** Today they are literals in
  `infra/terraform/stack/*.tf`, in a form relmap's inference does not
  read (`12_ground-truth.md`).
- **Adoption without redelivery.** Every Worker runs the version its
  gate names. A first release record per line at that version makes
  Desired equal Observed, so the first plan is empty. Convergence is
  what makes a baseline need no special case.

## What Skerry keeps deciding for itself

- Its environments start `apply listed` (`30_authority.md`).
- Whether production is `proven-in` staging. Its tool carries a
  standing waiver "while live staging is deferred"; under the layer
  that is the absence of `proven-in` in its map until staging is
  live.
- Its Terraform environments stay as they are: applied by hand
  through Terraform, declared to relmap as a `topology` input.
