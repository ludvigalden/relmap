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
  that comes either from a snapshot file or from read-only probes;
  both fill one structure. KV, R2, service and secret bindings have no
  check.
- For one probe it mints a ten-minute read-only token and revokes it.
- `status` and `plan` compare gate files with a layout file the
  operator supplies. Nothing reads the deployed version live.
- `promote` copies a staging version to production once the staging
  layout shows it ran, with a standing `--waive-staging`.
- The two Terraform gates sit at `0.0.0` and are listed under `not
covered`: Terraform is gated but not delivered.

## Fate

No Rust moves into a shared tool. Each piece ends in one of four
places: deleted because relmap does it, written once as data in the
Cloudflare library, kept in Skerry as a repository program, or
undecided between the last two.

| Piece                                                                           | Lines | Fate                                                                                                                                                            |
| ------------------------------------------------------------------------------- | ----: | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Release tool: readiness checks                                                  | 1,480 | first runs as it is, as an `expect` program in Skerry (D8); then, check by check, becomes expectations in the Cloudflare library; deleted when the six are data |
| Release tool: delivery planning                                                 |   449 | delete: steps are library data; phase order and gating are the engine's                                                                                         |
| Release tool: artifacts                                                         |   361 | becomes a `package` step in the library; keyed-by-build is the engine's                                                                                         |
| Release tool: plan and status                                                   |   586 | delete: the engine                                                                                                                                              |
| Release tool: credentials                                                       |   315 | delete: `cloudflare.cf-profile` already mints and revokes                                                                                                       |
| Release tool: gate reading, dependency closure, version writes, workspace graph | 1,610 | delete: release records, withdrawals and the map's graph                                                                                                        |
| Release tool: plumbing and dispatch                                             | 1,191 | follows what it serves: the state-snapshot reader stays as long as the `expect` program does; the rest goes with dispatch and the gate files                    |
| Release tool: snapshot self-check                                               |   460 | delete; its 29 cases become the acceptance test for the Cloudflare library (`80_verification.md`)                                                               |
| Topology library: model                                                         | 1,782 | delete, once relmap carries bindings and resources as data (`72_prerequisites.md`, item 4); not before                                                          |
| Topology library: generators, and the generator tool                            | 1,155 | undecided (D11): fragments per binding kind composed by owned files if the trial holds; otherwise a repository program over the graph document                  |
| Platform command wrapper                                                        |   522 | delete: a command is a declared form, run by relmap                                                                                                             |
| Contract generator and its OpenAPI support crate                                | 3,985 | stays: a repository program; its one coupling, service bindings, is a lookup in the graph document                                                              |
| Bootstrap tool                                                                  |   727 | stays: a repository program declared as a named-only action; it writes application rows                                                                         |

| Fate                                             | Lines |
| ------------------------------------------------ | ----: |
| Deleted outright                                 | 5,724 |
| Becomes library data, through an interim program | 1,841 |
| Follows what it serves                           | 1,191 |
| Data or program, by trial (D11)                  | 1,155 |
| Stays as repository programs                     | 4,712 |

The first draft sized "about 10,250 ported". Nothing is ported.
About 1,800 lines of Rust are replaced by library data, and that data
is the one part of this table whose size nobody yet knows.

## What the migration needs that Skerry does not have

- **Live observation of deployed versions.** New: an `observe` form
  in the Cloudflare library. The tool's live mode was never built.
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
  standing waiver "while live staging is deferred"; under relmap that
  is the absence of `proven-in` in its map until staging is live.
- Its Terraform environments stay as they are: applied by hand
  through Terraform, declared to relmap as a `topology` input.
- Any step or check the Cloudflare library gets wrong for it, by
  `configure` in its own map.
