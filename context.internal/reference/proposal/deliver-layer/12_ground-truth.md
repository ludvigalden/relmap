# Ground truth: what exists today

The first draft was written at arm's length from the code it builds
on. This file records what the design pass read, so the rest of the
bundle can cite it. Paths are relative to each repository's root;
relmap is at `69816fe`, Skerry at `b4ce9d7`, Stadga at `bc264cc`.

The survey was done by reading, in eight parallel passes. The facts
the design leans on hardest were then checked a second time against
the source: that rules are never evaluated, where JSON key order
comes from, what `decide` emits, what the Terraform inference scans
for and what the two repositories write, that Stadga's tool executes
and Skerry's does not, and what `cloudflare.cf-profile` does. The
line counts of the case studies are the first draft's, confirmed to
sum and not re-measured.

## relmap already models delivery

| Concept the first draft introduced | What relmap already has                                                                                                                                                    | Where                                                               |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------- |
| target, environment instance       | `target NAME kind=K { env NAME name=… channel=… route=… main=… }`: a delivery destination with named deploy environments, each bound to one channel                        | `pkg/kdl/schemas/map/artifacts.kdl`; `reference/artifacts_targets`  |
| deployable                         | a component with an `artifact` that has a `to TARGET` delivery ("a releasable")                                                                                            | same                                                                |
| binding, runtime relationship      | edge kind `runtime`, with `ordering=callee-first` ordering delivery; input kind `topology` with a named inference that turns bindings into edges                           | `reference/edges_inputs`; `pkg/rs/map-model/src/infer.rs`           |
| migrations before code             | input kind `migrations` with `ordering before=code`                                                                                                                        | `reference/edges_inputs`                                            |
| delivery planning, ordering        | `decide` emits per line and channel the artifacts to publish, the environments they go to, the artifact order, and the line order over runtime edges                       | `pkg/rs/release-model/src/decide.rs` (`environments`, `line_order`) |
| artifact reuse on promotion        | `reuse_from`: the previous version whose artifact is the same build, when the artifact does not embed its version                                                          | same (`Publish.reuse_from`)                                         |
| credential minting and revocation  | `secret-source` with `run`, `expires` and `release`; `cloudflare.cf-profile` mints an account token with given policies and revokes it when the run ends, on interrupt too | `reference/credentials`; `pkg/kdl/profiles/cloudflare/tools.kdl`    |
| the run-secrets discipline         | per-action `secret`, withholding from every other task, redaction of shown output, a run-time refusal of a secret in an argument vector                                    | `pkg/rs/run-exec/src/secrets.rs`; `pkg/rs/run-model/src/secret.rs`  |
| executing a deploy                 | `cloudflare.wrangler-deploy`, `terraform.terraform-apply`: `kind=run`, `label remote`, `network #true`                                                                     | `pkg/kdl/profiles/{cloudflare,terraform}/tools.kdl`                 |
| local stand-in environments        | the test layer's `provider NAME { kind environment … }` with probe, precondition, clean and claims                                                                         | `reference/test_suites`                                             |

relmap's own comment on the boundary, in `decide.rs`: "the binding is
the map's, the promotion between environments is CD's".

## relmap already integrates tools as data

- 35 embedded profile libraries declare about 170 tools, 280 actions
  and 100 output parsers. A repository gets a library by importing
  it and a tool by using it.
- A parser reads JSON by declared paths, with `records`, `where`
  conditions and value maps; an action's form may `capture` values
  for later forms.
- `configure` overrides any declaration without restating it, layer
  over layer: `core`, `ecosystem`, `structure`, the map, then
  `map.local/`.
- Where declared parsers do not reach, `parser … format=adapter`
  hands output to a declared program that writes relmap's records.
  No built-in library uses it; the hatch exists.
- Each library's forms are exercised in the suite against recorded
  output of the real tool, replayed by a stub
  (`tests/fixtures/run/libs`).

Revision 2 proposed compiled per-platform adapters beside all of
this. Revision 3 uses it instead (`26_kinds.md`).

## The seam, as it is

- `relmap export` requires `--out DIR`, writes `changelog.ndjson`,
  `changelog.index.json`, `changelog.metadata.json` and
  `CHANGELOG.md`, and prints nothing. There is no standard-output
  form to parse.
- The exported records are a header, releases and changes. No record
  carries an edge, a target, an environment or an order. A line has
  one `current` release: the newest non-ephemeral one on any channel.
  A prerelease channel's latest release is not derivable.
- The full edge list exists only as text (`relmap list edges`).
- `relmap latest --json` is the one verb that answers "newest release
  per line and channel"; the first draft did not name it.
- `relmap decide` reads git history and the remote's tags and never
  fetches. It answers "should this branch publish", not "what should
  be live".
- `relmap version` takes one component per invocation.
- Every JSON document carries `"schema": 1`, from a constant private
  to each verb; the ndjson and its index share one. No
  document names its own kind beyond a `query` member, and no
  stability rule is written down.
- `decide` names components by dashed key (`tools-tern`); every other
  output names them by path (`tools/tern`).
- Key order outside the export depends on serde_json's
  `preserve_order` feature, which relmap's manifest does not enable:
  it arrives through feature unification from the git-pinned kdlith
  crates.

## Release state, as it is

- Channels are declared per repository in `changelog/config.kdl`; the
  built-in layer declares only `stable`. A channel with a `prerelease`
  template releases `X.Y.Z-tag.N`; one without releases plain
  versions. A line names the channels it uses: one is enough, more
  than two is fine.
- A version of a line is declared by exactly one release record
  (`KDLITH-REF002`). Promotion is a stable record with
  `promotes=<prerelease>`, carrying the promoted record's changes by
  reference.
- Versions only move forward: `vet changelog` reports a record below
  an earlier one on its channel. There is no rollback record.
- Versions are SemVer, in the schema pattern, in
  `changelog-model/src/version.rs` and in `compat` ranges.
- There is no baseline concept. Consumers adopt with a hand-written
  first record ("Nothing was published; this record marks where
  relmap adoption starts") and `initial-version`.
- Nothing records that a release was published or deployed, beyond an
  optional `sealed at=HASH` added by hand or hook.
- "Latest on a channel", "pending" and "newest first" are each
  implemented three times with different rules (`72_prerequisites.md`,
  item 1).

## Rules exist on paper only

`reference/rules_checks` documents `rule NAME { from … forbid … via …
}`, `check cycles` and `check undeclared-import`, and says "a violation
is an error". The only non-generated code that touches a rule is
`map-model/src/build.rs`, which collects its selectors for referential
vetting. No evaluator exists, no diagnostic code for a violation
exists, and no fixture case asserts one.

## The two repositories, as they are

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

Two consequences the first draft missed:

- relmap's `terraform-bindings` inference scans for
  `<kind>_…binding { service = "…" }` blocks inside a resource. Neither
  repository writes bindings that way, so the inference yields no edge
  for either. "Bindings become map runtime edges" does not happen
  today.
- Both generators and Skerry's readiness need each binding's name,
  kind, reference and attributes. An edge carries none of them. The
  topology models cannot be deleted until relmap carries bindings as
  data (`72_prerequisites.md`, item 4).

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
