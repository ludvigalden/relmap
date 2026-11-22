# The repositories, as they are

What the design passes read in the consumer repositories: Skerry at
`b4ce9d7`, Stadga at `bc264cc`, and relmap's existing consumers. What
was read in relmap itself is in `../relmap/12_ground-truth.md`.

## Skerry and Stadga

| Fact                   | Skerry                                                                                                         | Stadga                                                                               |
| ---------------------- | -------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Gate files             | 14 (12 Workers, 2 Terraform environments), each `[staging]` and `[production]`                                 | 18 (8 apps, 6 services, 4 workers), each `[production]` only                         |
| Versions               | SemVer; Workers at 0.2.0–0.2.2, staging equal to production; Terraform gates at 0.0.0                          | SemVer; every gate at 0.0.0                                                          |
| `deliver`              | lists commands; "nothing here ever runs a command that changes the account"                                    | runs `wrangler` deploys and migrations live, given `--operator` and secrets on stdin |
| Readiness checks       | six kinds over account state (send-email, d1, queue, custom-domain, email-routing, coverage)                   | none: "No subcommand reads the Cloudflare account"                                   |
| Credential minting     | a ten-minute read-only token inside `ready`                                                                    | none                                                                                 |
| Promotion              | copies the staging version to production once a layout file shows staging ran it; a standing `--waive-staging` | unavailable: one channel                                                             |
| Rollback               | writes a marker `{from, to, marked_at}` into the gate                                                          | same                                                                                 |
| Observed state         | a layout file and a state snapshot the operator supplies; live probes for readiness only                       | a layout file the operator supplies                                                  |
| Terraform environments | gated but not delivered: listed under `not covered`                                                            | no gate                                                                              |
| Phase order            | migrations, uploads, the readiness gate, then traffic shifts                                                   | build once per version, migrations, uploads, traffic shifts                          |
| Delivery order         | topological over `service` bindings, callee first                                                              | same                                                                                 |
| Topology source        | literal module calls in `infra/terraform/stack/*.tf`: `bindings = { NAME = { type, ref } }`                    | same, with more binding kinds and an issuer map                                      |
| relmap                 | none: no map, no changelog                                                                                     | none                                                                                 |
| CI                     | lint, generate, typecheck, build; no release or delivery step                                                  | same                                                                                 |

Three consequences:

- relmap's `terraform-bindings` inference scans for
  `<kind>_…binding { service = "…" }` blocks inside a resource. Neither
  repository writes bindings that way, so the inference yields no edge
  for either. Their service order has to reach relmap as declared
  edges, or from a structured file (`30_tools.md`).
- Both generators and Skerry's readiness need each binding's name,
  kind, reference and attributes. An edge carries none of them, and
  relmap does not try to: the topology stays the repository's
  (`20_hand-off.md`).
- Skerry's Terraform modules declare the same queues, queue
  consumers, DNS records, email routing and sending subdomains, and
  databases that its readiness checks inspect. Much of that readiness
  is a second look at what Terraform already manages.

## Existing relmap consumers

kdlith, ctxmod, webprobe and uiforge map themselves and keep
changelogs. None publishes anything; each ends a release at a sealed
record. None pins relmap: "the one a developer builds or installs is
the one that runs". Their only consumption of relmap output is a
`build.rs`, copied four times, that shells out to `relmap version` and
`relmap export` to embed the version and changelog. No repository
consumes `decide` or any export for delivery, so the export contract
has never been exercised by a pipeline.

relmap itself has no release line, no changelog, no tag, no toolchain
file and no CI configuration; it commits no lockfile, by a choice its
map declares; its crates declare two different versions.
