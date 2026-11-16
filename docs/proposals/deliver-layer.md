# Proposal: the deliver layer, an optional delivery companion for relmap

Status: **draft proposal**. This document is not a specification of
shipped behaviour and not a commitment. It records the current best
understanding of a design problem, frames it for a design pass, and
enumerates the choices that pass must settle. Every concrete decision
named here is provisional unless the design pass and its review adopt
it; open questions are numbered in the last section.

References to the repositories Skerry and Stadga are made by name, with
their owners' permission, because they are the motivating migrations.
Other repositories in the fleet are described generically.

## 1. The problem: decision support versus delivery

relmap has two halves. The decision half reads a repository's map and
changelog and answers: what changed, what a change re-releases, what
version every release line is on, in what order things must deliver.
The run half provisions tools and runs the checks, fixers and tests a
repository declares. Both halves stop short of delivery: relmap never
publishes or deploys. Pipelines take relmap's exported decisions and do
the publishing themselves. That boundary is deliberate and stays for
the core binary.

The gap is on the consumer side. Repositories that deliver anything
more complicated than a single package currently hand-roll their
delivery tooling, and that tooling rebuilds — worse and worse each
time — decision logic relmap already owns:

- Version state lives in per-directory gate files. Skerry keeps a
  `release.toml` beside every deployable holding the staging and
  production version numbers as plain records; Stadga has 127 of them.
  Each file is a tiny database with no history, no dependency
  awareness and no cross-file consistency check beyond what the local
  tool improvises.
- Dependency graphs are re-derived from workspace manifests. Both
  Skerry and Stadga carry a workspace-graph crate whose job is to
  discover which packages depend on which, so their release tools can
  order deliveries and compute dependents. This is exactly the graph
  relmap's map declarations already carry, inferred from the same
  manifests plus hand-declared edges.
- Ordering and readiness are conflated with deployment. The release
  tools mix decision-side facts (what must ship, in what order) with
  account-facing work (is the platform in a state where shipping is
  safe), and each repository blends the two differently.
- Deploy configuration is generated from ad-hoc topology models. Each
  repository parses its own binding and environment declarations into
  its own model, then generates platform configuration files from it.
  The models drift apart between repositories that run on the same
  platform with the same concepts.

There are two failure modes to design against. One: every delivering
repository keeps rebuilding this layer badly, and the fleet pays the
cost forever. Two: deploy-facing capability creeps into relmap's core,
and the "never publishes or deploys" identity — which is load-bearing
for trust, because a decision tool that can also mutate your platform
account is a different class of artifact — erodes into a build flag or
a documentation note.

The proposal below is an attempt to avoid both: one shared, optional
home for delivery work that consumes relmap's decisions without
weakening relmap's boundaries.

## 2. The proposal: an optional consumer binary

### 2.1 Shape

The deliver layer is a **second binary in relmap's workspace**,
alongside the relmap CLI: a pure model crate (`pkg/rs/deliver-model`)
plus a command line (`tools/deliver`), mirroring the layout of
`tools/relmap` over the `pkg/rs/` model crates. It inherits the
workspace's conventions: exact-pinned dependencies, the shared lint
configuration, the no-unit-tests verification policy.

It is a relmap consumer, not a relmap extension. It invokes
`relmap export ndjson`, `relmap export index`, `relmap version --json`
and `relmap decide --json` as subprocesses and parses their output —
the same stable data contract any outside pipeline gets. It links no
relmap crate, and no relmap crate links it. The exports are the API.

### 2.2 The structural guard

The boundary between decision and delivery is enforced structurally,
not by convention. A gate in the fixture/work-test tier fails if:

- any crate under `pkg/rs/` outside the deliver crates grows a
  dependency edge to them, or
- the deliver crates grow a dependency edge to any relmap model or
  reader crate, or
- the `relmap` binary references the deliver crates at all.

The gate must be demonstrated red under a planted mutant before it is
believed green. As long as this guard holds, the statement "relmap
never publishes or deploys" is a fact about the artifact graph, not a
promise about behaviour.

### 2.3 What the layer owns

Delivery legs that today live as per-repository tools:

- **Readiness**: fail-closed checks of platform account state before
  any traffic shifts, per binding kind.
- **Planning**: turning "these lines have new versions, deliver them in
  this order" into an account-facing step list.
- **Artifacts**: building and tagging versioned deployables.
- **Delivery**: executing or listing (see section 3) the platform
  commands that move a version onto a channel.
- **Status**: declared-versus-running comparison per deployable.
- **Credentials**: narrow, read-only or short-lived token minting and
  revocation for delivery operations.
- **Platform CLI wrappers**: typed, read-mostly wrappers over the
  platform's command line.
- **Configuration generation**: deploy configuration files (typed
  environment objects, platform worker configuration, local emulation
  stacks) generated from declarations.
- **Contract generation**: API schema to client/server code.
- **Bootstrap**: one-shot platform provisioning (organization setup,
  first operator records).

Repository-specific generators do not move into the layer's core. A
consumer declares them in its own map as `generate` actions, and
relmap's run half provisions and runs the layer exactly like any other
declared tool.

### 2.4 What the layer is not

It is not part of relmap, not installed by relmap, not mentioned by
any relmap core verb. A repository that delivers nothing — a library,
a data corpus, a documentation site rendered elsewhere — never
installs or invokes it. In relmap's own map the layer is a separate
component on its own release line, versioned independently, so its
existence is itself an instance of the declaration model it serves.

## 3. Authority: planner/checker or executor — open

The single most consequential question, and it is **not settled**.

The prior art is cautious. Skerry's `deliver` command plans the
platform commands, offline-checks everything it can, and gates any
traffic shift behind its readiness checks — but never mutates the
account itself. An operator reads the plan and executes it. Under that
posture, "nothing in the relmap ecosystem mutates a deploy target; a
human does" holds end to end, and the layer is best described as a
planner, checker and gate, plus an executor of offline dry-runs (which
are checks).

The current leaning — a working decision, revisitable, and the design
pass should challenge it rather than inherit it — is that the layer is
a **true executor**: it runs delivery commands against real platform
accounts under explicit consent. The argument is operational: a plan
that a human transcribes by hand reintroduces the exact class of error
the tooling exists to remove, and the fleet's delivery steps are
mechanical enough to execute safely behind the readiness gates.

The consequences of executor authority, spelled out honestly:

- The "never deploys" boundary moves from the ecosystem to the core
  binary. The deliver layer becomes the one place in the ecosystem
  that mutates deploy targets, by design, and the structural guard of
  section 2.2 becomes load-bearing for trust rather than a tidy
  architectural note.
- Credential handling stops being read-only. Secrets must flow through
  the run-secrets discipline already established for declared actions,
  with minted credentials scoped to the delivery and revoked after.
- A bug's blast radius changes from "a wrong listing" to "a mutated
  account". Every execution path needs deliberate verification against
  a real or faithfully emulated platform — working-behaviour smoke —
  not a green build and offline checks alone.
- Consent must be modelled: which commands run unprompted, which
  demand an explicit flag, and what a dry-run proves.

The design pass should settle this first; the consent model, secret
handling, dry-run semantics and verification burden all hang off it.

## 4. Provisional decisions

Each item below is the current best understanding, adopted for
planning, and revisitable by the design pass.

1. **Name: `deliver`** (provisional). A verb, matching the vocabulary
   the fleet already uses for this step. Alternatives considered: a
   family-prefixed name for unambiguous installation, or a standalone
   name if the layer later moves to its own repository.
2. **Whole contract generator moves in** (provisional). Not just its
   coupling to the topology model: the full tool, including account
   schema handling, moves to the layer in both motivating migrations.
3. **Bootstrap tools move in** (provisional). The one-shot platform
   provisioning tools are in scope, overriding an earlier lean toward
   leaving them in place as repository-local operations tooling.
4. **Own version line, starting 0.1.0** (provisional). The layer is an
   independent component with its own release line and version, not
   tied to the relmap CLI's version.
5. **Line and channel mapping** (provisional). One release line per
   deployable. In the two-channel shape: staging maps to the preview
   channel, production to the stable channel. The per-directory
   `release.toml` version records become changelog release records,
   and the release tool's gate reading is deleted rather than ported.
6. **Migrated file formats kept** (provisional). The account-layout
   and state-snapshot file formats the migrated tools already read are
   kept as-is initially; no format redesign inside a migration.

## 5. Case studies

Both repositories were surveyed read-only at clean revisions
(Skerry `b4ce9d7`, Stadga `c0df324`); line counts are of Rust source
in the tooling trees.

### 5.1 Skerry

A multi-service platform on one platform account: 14 deployables
(3 apps, 6 services, 3 background workers, 2 Terraform environments),
each with a `release.toml` holding plain staging and production
version records — 28 gates in total. No release tags, no committed
changelog, no map. Delivery tooling totals roughly 14,700 lines:

| Piece                                                                                                          |  Lines | Fate under this proposal                                                                      |
| -------------------------------------------------------------------------------------------------------------- | -----: | --------------------------------------------------------------------------------------------- |
| Release tool: readiness checks                                                                                 |  1,480 | port (readiness)                                                                              |
| Release tool: delivery planning                                                                                |    449 | port (delivery)                                                                               |
| Release tool: artifacts                                                                                        |    361 | port (artifacts)                                                                              |
| Release tool: plan and status                                                                                  |    586 | split: ordering facts come from relmap exports; the account-facing step list ports            |
| Release tool: credentials                                                                                      |    315 | port (credentials)                                                                            |
| Release tool: gate reading, dependency closure, version-state writes, workspace graph                          | ~1,300 | delete: absorbed by map edges, changelog release records and relmap's version and reach verbs |
| Release tool: snapshot self-check                                                                              |    460 | delete: superseded by the fixture pattern (section 8)                                         |
| Topology library: model (bindings, resources, environment parsing)                                             | ~1,300 | delete: bindings become map runtime edges; Terraform stacks become declared non-code inputs   |
| Topology library: generators (environment, worker config, emulation stacks) plus the standalone generator tool | ~1,700 | port (configuration generation), declared in Skerry's map as `generate` actions               |
| Platform CLI wrapper                                                                                           |    522 | port (platform CLI)                                                                           |
| Contract generator                                                                                             |  4,053 | port (contract generation), per provisional decision 2                                        |
| Bootstrap tool                                                                                                 |    727 | port (bootstrap), per provisional decision 3                                                  |

In round numbers: about **4,000 lines deleted** (decision-side logic
relmap already provides), about **10,200 ported** to the layer, and
about **460 deleted outright** with their snapshot cases becoming
fixtures. The ported readiness checks alone are near 1,500 lines of
fail-closed account-state logic; porting them means porting semantics,
not redesigning them, and pinning them with the snapshot cases as
fixtures.

### 5.2 Stadga

The same platform family with a heavier policy surface: an overlay
model (762 lines), an issuer map (459), bindings (296) and environment
handling inside a 5,619-line topology library; a 4,108-line release
tool whose channels are production-only (single-channel promotion
rather than Skerry's staging/production pair); a 5,980-line contract
generator; a 1,735-line bootstrap; and **127 `release.toml` gates**
(the count moves as the tree grows; the earlier survey recorded 126).
The release tool also carries a Go module leg (325 lines) and
TypeScript import tracking (130): a mixed-language repository where
artifact kinds and version schemes differ per component.

Stadga is the generalization stress test. If the layer's model is
shaped around Skerry's two-channel, workers-plus-services picture,
Stadga's migration re-cuts painfully: production-only promotion,
identity overlays and issuer bindings must be first-class or cleanly
extensible, not special cases. Shaping the layer's core against both
repositories at once — and against the taxonomy in section 6 — is the
design pass's central structural task.

## 6. Generalization: repository kinds

The layer must serve a large variety of repositories, not two. A
working taxonomy, with what each kind needs from the contract:

1. **Single deployable service.** One release line; maybe one channel.
   Needs: version state, a readiness check or two, one delivery path.
   The layer must be useful here without requiring overlays, bindings
   or multi-service ordering — complexity opt-in, not upfront.
2. **Multi-service platform on one account** (Skerry's shape). Many
   deployables, shared bindings, dependency-ordered delivery. Needs:
   per-line versions, delivery ordering from the dependency graph,
   cross-service readiness, per-binding-kind checks.
3. **Policy- and identity-heavy platform** (Stadga's shape).
   Production-only promotion, overlays, issuer maps. Needs: channel
   models beyond the preview/stable pair, promotion as a distinct
   step, identity assertions in readiness.
4. **Library fleet.** No deployables at all. Needs: nothing from the
   layer — and must never be asked to install it. The interesting
   requirement is negative: the layer's absence changes nothing about
   how relmap serves these repositories.
5. **App plus edge.** A static application front, edge functions,
   cache invalidation after upload. Needs: bundle artifacts,
   atomic-ish upload-then-invalidate delivery as a built-in pattern.
6. **Data- and schema-heavy.** Migrations, schemas, contract-first
   APIs. "Delivery" is applying a schema or publishing a contract;
   there may be no runtime. Needs: schema artifacts as first-class
   deployables, contract publication steps, migration ordering
   (forward-only, with rollback as a new plan, not a revert).
7. **Mixed-language monorepo.** Go modules beside TypeScript packages
   beside Rust crates. Needs: per-ecosystem artifact kinds and version
   schemes under one delivery plan; the release-line model must not
   assume semver-for-everything.
8. **Infrastructure-defined.** Terraform environments as deployables
   with their own channel versions (Skerry's two environments).
   Needs: plan/apply as a delivery step with its own readiness
   semantics, and drift between declared and applied state surfacing
   in status.

### What relmap's export surface must guarantee

Because the exports are the layer's only API, the contract between
the two binaries is the load-bearing seam, and the design pass should
treat export stability as a product requirement of relmap itself:

- **Explicit schema versioning.** Every export carries a schema
  identity the layer pins; a mismatch is a loud failure before any
  work, never a degraded run against guessed shapes.
- **Stability policy.** A stated rule for what changes are additive
  (new optional fields, tolerated by pinned consumers) versus breaking
  (new major schema version, requiring a layer release).
- **Determinism.** Same tree and declarations produce byte-identical
  exports regardless of worker count, path or time zone — already an
  export property, and one the layer's fixtures depend on.
- **Completeness for delivery.** Per-line channel state (current
  release per channel), delivery ordering derived from declared
  runtime edges, and reachability for "what does this change
  re-deliver" must all be derivable from exports alone. If the layer
  ever needs map internals beyond the exports, the boundary has
  leaked.
- **No git required.** Exports read declarations, not history, so the
  layer works in trees without git and in read-only checkouts.

## 7. Migration sketch, per repository kind

The migrations of Skerry and Stadga instantiate a general sequence:

1. **Adopt history.** For a repository with no release tags, baseline
   releases are sealed at the migration tip per line, recorded as
   baseline releases ("nothing was published before this point").
   Repositories with tags adopt them per line instead.
2. **Declare the map.** Components and parts from the manifests;
   bindings and runtime relationships as edges; Terraform stacks,
   schemas and other non-code delivery inputs as declared inputs.
   Declared `generate` actions name the layer's generators.
3. **Declare lines and channels.** One release line per deployable;
   channels per the repository's promotion shape (two-channel,
   production-only, or otherwise).
4. **Replace the gates.** Per-directory version files become changelog
   release records; the gate-reading code is deleted, not ported.
5. **Port the delivery legs.** Readiness, planning, artifacts,
   delivery, status, credentials — semantics preserved, pinned by
   fixtures converted from the tools' existing snapshot cases.
6. **Delete with a record.** Every deleted piece is mapped to its
   replacement home (relmap, the layer, or kept repository-local) in a
   replacement record committed with the deletion, so the deletion is
   auditable and nothing silently loses a home.

Per kind: a single service stops after step 4 and ports almost
nothing; a library fleet stops after step 2; the app-plus-edge and
data-heavy kinds exercise artifact kinds the two motivating migrations
do not; the mixed-language kind exercises per-ecosystem versioning;
the infrastructure kind exercises plan/apply delivery.

## 8. Verification

The workspace's verification policy is deliberate and applies to the
layer unchanged: **no unit tests** — only the fixture suite and work
tests.

- **Local modes over snapshots.** Every layer verb that can run
  offline does: readiness, status and planning run against committed
  account-state snapshots; delivery runs as a dry-run listing with
  offline checks. The migrated tools' existing snapshot self-check
  cases become fixture cases directly.
- **Stubbed inputs.** Fixture cases run the layer against stub
  `relmap export` output, one stub set per supported export schema
  version, and scripted platform CLI replies. This is what makes the
  export-contract pinning testable at all.
- **The guard gate** (section 2.2) lives in the same tiers and is
  proven with a planted mutant.
- **Work tests** run the real binary pair — relmap plus the layer —
  over synthetic account snapshots, including the case where a
  readiness failure must block a traffic shift, and its mutant.
- **No automated gate ever touches a live platform account.**
  Live-account evidence is deliberately performed verification by the
  operator, especially — doubly so — if executor authority (section 3)
  is confirmed: the first execution of each delivery path against a
  real account is a working-behaviour smoke, never a green build.

## 9. Open questions

Numbered for the design pass; none is settled.

1. **Authority.** Planner/checker or true executor (section 3)? If
   executor: the consent model, secret scoping, and what a dry-run is
   allowed to prove.
2. **Export schema versioning.** Does relmap's export gain an explicit
   schema version consumers pin, with a stated additive-versus-breaking
   policy? What is the compatibility window?
3. **Repository placement.** Same workspace (this proposal) versus a
   sibling repository. What growth signal would trigger the move, and
   does anything in the guard or the exports make the move harder
   later?
4. **Core versus declared.** Which generators and readiness checks are
   layer built-ins, and which stay as actions declared in consumer
   maps? The failure mode to avoid is a core shaped by its first
   consumer.
5. **Channel generality.** Production-only promotion, single-channel
   repositories, more than two channels: does relmap's channel model
   need widening, or do the mappings of provisional decision 5 cover
   it?
6. **Mixed-language versioning.** How do non-semver version schemes
   (Go modules, date schemes) ride the release-line and channel
   model?
7. **Infrastructure as deployable.** Are Terraform-style environments
   first-class lines with plan/apply delivery steps, or declared
   inputs of a service line? Skerry currently treats them as lines.
8. **Rollback.** Is a delivery rollback a new plan to a lower version
   (a release record on the lower version), or a distinct operation?
   What does readiness mean during a rollback?
9. **Credential lifecycle.** Mint-revoke scope per delivery, retention
   of tokens across a multi-step plan, and interaction with the
   run-secrets discipline.
10. **Ordering conflicts.** When the declared graph and the live
    account state disagree about delivery order, which wins, and how
    is the disagreement reported?
11. **Naming and publication.** Final name; whether the layer's user
    documentation ships in relmap's repository or its own; when the
    surface is stable enough to document as product.
12. **The self-check pattern.** The migrated tools' snapshot runners
    are deleted in favour of fixtures. Is anything lost that the
    fixture suite cannot express, and if so, is a local-mode runner a
    kept feature or scope creep?
