# The architecture

## Five kinds of state, one owner each

Every ambiguity in the first draft traces back to state without a
clear owner. The design starts there.

| State    | The question it answers                                             | Owner     | Where it lives                              | What changes it          |
| -------- | ------------------------------------------------------------------- | --------- | ------------------------------------------- | ------------------------ |
| Declared | what exists, how it is wired, where it goes                         | the map   | `map/*.kdl`                                 | a commit                 |
| Decided  | which version each line is on, per channel; which are withdrawn     | changelog | `changelog/releases/**`                     | a commit                 |
| Desired  | for each delivery: which version and build should be live, and when | relmap    | the delivery manifest, derived, uncommitted | nothing: a pure function |
| Observed | what is live per delivery; what the bound resources look like       | platform  | the platform account, read by an adapter    | a `mutate` step          |
| Executed | what an apply did, when, by whom                                    | engine    | the journal, outside the repository         | an apply                 |

Three rules follow, and they are **ruled**:

1. **Desired is derived, never stored.** `Desired = f(Declared,
Decided)`. The gate files die and nothing replaces them: no file in
   git says what is deployed.
2. **Observed is read, never remembered.** The engine keeps no state
   between runs. What is live is whatever the platform says is live.
3. **Delivery is convergence.** A plan is the difference between
   Desired and Observed; an apply reduces it. Resuming after a failure
   is planning again.

Rollback, resume, drift and ordering conflicts — four of the first
draft's open questions — are answered by these rules rather than by
mechanisms of their own (`24_engine.md`).

## Four parts

```text
 map + changelog
       │
       ▼
 relmap (decision half) ── graph.json, delivery.json ──┐
                                                       ▼
 relmap (run half) ─ hosts, provisions, supplies ─▶  deliver (engine)
   secrets by action                                   │  adapter protocol
                                                       ▼
                                              deliver-<platform> (adapter)
                                                       │  platform commands
                                                       ▼
                                                platform account
```

1. **relmap's decision half** computes Desired and writes it as the
   delivery manifest, beside a graph document for consumers that need
   the declared structure only (`22_manifest.md`). It reads no account
   and, for these two documents, no git.
2. **The engine**, the binary `deliver`, reads one manifest, collects
   observations through adapters, plans, and under permission applies
   (`24_engine.md`). It contains no platform vocabulary and no
   decision logic: it does not sort a graph, compare versions across
   channels or read a map.
3. **Adapters**, one per platform, translate the engine's five
   operations into the platform's commands (`26_adapters.md`). All
   platform-specific code the migrations port lands here and nowhere
   else.
4. **relmap's run half** hosts the engine as a declared tool: it
   provisions the engine, the adapters and the platform command
   lines, and hands each action only the secrets it declares
   (`30_authority.md`).

Data flows one way. The engine never invokes relmap; its only input
from relmap is a file. That replaces the first draft's four
subprocess calls, each of which re-read the whole map and changelog.

## The scope test

**Ruled.** A piece of code belongs in the layer if and only if it is
a function of the manifest, the declared topology and the observed
account state. Applied to the two repositories:

| Piece                                            | Verdict | Why                                                                                                        |
| ------------------------------------------------ | ------- | ---------------------------------------------------------------------------------------------------------- |
| Readiness checks                                 | in      | declared bindings against observed resources: an adapter's `check`                                         |
| Planning and step listing                        | in      | the order is the manifest's; the steps are the adapter's                                                   |
| Artifacts                                        | in      | packaging a built component for a platform, keyed by build                                                 |
| Status                                           | in      | Desired against Observed, without steps                                                                    |
| Platform command wrappers                        | in      | adapter-internal                                                                                           |
| Deploy configuration rendering                   | in      | a function of topology and account facts                                                                   |
| Typed-environment and local-stack generation     | in      | a function of topology; shipped by the adapter, run as ordinary `generate` actions                         |
| Credential minting                               | out     | relmap's `secret-source` already mints and revokes; the port would be a second copy                        |
| Gate reading, version writes, dependency closure | out     | Decided state and the graph: relmap's                                                                      |
| Dependency-rule checks                           | out     | map `rule` nodes, once relmap evaluates them                                                               |
| Contract generators                              | out     | a function of API schemas; their one coupling is reading service bindings, which the graph document serves |
| Bootstrap tools                                  | out     | they write application rows; one of the two never contacts an account                                      |
| Issuer-map rules                                 | out     | application policy; the map carries the data as binding attributes, the repository keeps the rule          |

The first draft's provisional decisions 2 and 3 moved the contract
generators and the bootstrap tools in. That was the failure the draft
itself warned of — "a core shaped by its first consumer" — and it is
reversed (`40_decisions.md`). A contract generator may well deserve a
shared home; the home is a tool of its own, not a delivery tool.

## What the layer owns

- **Observation**: reading what is live, per delivery, and the state
  of bound resources. New work: neither repository has it.
- **Planning**: Desired minus Observed, as phased steps in the
  manifest's order.
- **Readiness**: fail-closed checks before anything that serves
  traffic changes.
- **Application**: running the steps, where the environment permits.
- **Status**: the same comparison, reported.
- **Packaging and rendering**: the platform-facing forms of an
  artifact and its configuration.
- **The journal**: what an apply did.

## What the layer is not

It is not part of relmap and no relmap verb names it. A repository
that delivers nothing never installs it, and relmap behaves
identically for such a repository whether the layer exists or not.
It is not a build system: it packages what a declared build action
built. It does not publish to registries in its first version; the
model allows it (`90_open-questions.md`, question 6).

## Placement

**Recommended.** The engine and the adapters live in relmap's
repository as a **separate Cargo workspace** (`deliver/`), not as
members of relmap's workspace:

- A shared workspace shares one dependency table and one lockfile and
  makes a forbidden dependency a one-line `path` entry. A separate
  workspace makes the same mistake an explicit path out of the
  directory, which a map rule catches and a reviewer sees.
- The fixture harness and the stub tool are reused by path.
- Moving to a sibling repository later is moving a directory. The
  triggers for that move: an adapter contributed from outside the
  fleet, a release of the engine that had to wait on relmap, or a
  third adapter.

In relmap's map the engine and each adapter are components on lines
of their own. That requires relmap to map and release itself, which
it does not do today (`72_prerequisites.md`, item 9).

## The guard

The first draft called "relmap never publishes or deploys" a fact
about the artifact graph. As written that was not true — relmap's
libraries already ship remote actions — so the invariant is restated
as three statements that are each checkable. **Ruled.**

1. **No verb of relmap has delivery semantics.** relmap runs a
   declared action when it is named or its label is asked for, and
   knows nothing about what the action does.
2. **No crate depends across the boundary.** Nothing under relmap's
   workspace depends on a crate under `deliver/`, and nothing under
   `deliver/` depends on a crate of relmap's workspace. The check is a
   `rule` in relmap's own map, with a control case that plants the
   dependency and expects the violation (`80_verification.md`).
3. **relmap's embedded library never names the engine.** The actions
   that run `deliver` are declared in the layer's own library, which
   a consumer imports as a named source.

Statement 2 needs rule evaluation, which relmap documents but does
not implement (`72_prerequisites.md`, item 7).
