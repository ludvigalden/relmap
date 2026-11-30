# Ground truth: what exists today

The first draft was written at arm's length from the code it builds
on. This file records what was read in relmap, so the rest of the
proposal can cite it. Paths are relative to relmap's root, at
`69816fe`. What was read in the consumer repositories is in
`../delivery/12_repositories.md`.

The survey was done by reading, in eight parallel passes. The facts
the design leans on hardest were then checked a second time against
the source: that rules are never evaluated, where JSON key order
comes from, what `decide` emits, what the Terraform inference scans
for and what the two repositories write, that Stadga's tool executes
and Skerry's does not, and what `cloudflare.cf-profile` does. The
line counts of the case studies are the first draft's, confirmed to
sum and not re-measured.

**Since this survey (noted 2026-11-30):** 0.4.0 added `relmap deploy`
with `kind=deploy` actions, and a release record's `yanked` node. What
is said below about executing a deploy, and about there being no
rollback record, describes the surveyed commit.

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

This is what "aggregator" means in practice, and it is why a
platform's command line is run by relmap as a declared tool and never
wrapped in relmap's code.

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
  implemented three times with different rules (`50_changes.md`,
  item 1).

## Rules exist on paper only

`reference/rules_checks` documents `rule NAME { from … forbid … via …
}`, `check cycles` and `check undeclared-import`, and says "a violation
is an error". The only non-generated code that touches a rule is
`map-model/src/build.rs`, which collects its selectors for referential
vetting. No evaluator exists, no diagnostic code for a violation
exists, and no fixture case asserts one.
