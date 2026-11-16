# The architecture

## Five kinds of state, one owner each

Every ambiguity in the first draft traces back to state without a
clear owner. The design starts there.

| State    | The question it answers                                             | Owner     | Where it lives                                  | What changes it          |
| -------- | ------------------------------------------------------------------- | --------- | ----------------------------------------------- | ------------------------ |
| Declared | what exists, how it is wired, where it goes                         | the map   | `map/*.kdl`                                     | a commit                 |
| Decided  | which version each line is on, per channel; which are withdrawn     | changelog | `changelog/releases/**`                         | a commit                 |
| Desired  | for each delivery: which version and build should be live, and when | relmap    | derived in memory; exported on request          | nothing: a pure function |
| Observed | what is live per delivery; what the bound resources look like       | platform  | the platform account, read by declared commands | a `mutate` step          |
| Executed | what an apply did, when, by whom                                    | relmap    | the run's journal, outside the repository       | an apply                 |

Three rules follow, and they are **ruled**:

1. **Desired is derived, never stored.** `Desired = f(Declared,
Decided)`. The gate files die and nothing replaces them: no file in
   git says what is deployed.
2. **Observed is read, never remembered.** relmap keeps no delivery
   state between runs. What is live is whatever the platform says is
   live.
3. **Delivery is convergence.** A plan is the difference between
   Desired and Observed; an apply reduces it. Resuming after a failure
   is planning again.

Rollback, resume, drift and ordering conflicts — four of the first
draft's open questions — are answered by these rules rather than by
mechanisms of their own (`24_engine.md`).

## Delivery is part of relmap

**Directed.** Revision 2 put delivery in a second binary, in a
workspace of its own, with a compiled adapter per platform behind a
protocol. The owner rejected that, and on inspection the rejection is
right: the split rested on one premise, the first draft's claim that
"relmap never publishes or deploys" is load-bearing, and revision 2
had itself shown that claim was already untrue. Without the premise
the split bought a boundary nobody needed at the price of a second
copy of everything relmap's run half already does.

Delivery is therefore a verb of relmap, `relmap deliver`, built the
way the rest of relmap is built: a generic engine in the binary,
behaviour as library data, and a declared program wherever data does
not reach.

## Three tiers

relmap already integrates about 170 tools through some 280 actions
without knowing any of them: a tool, its output format and its
actions are declared in a run library; a repository overrides any of
it with `configure`; and where a format is beyond the declared
parsers, the vocabulary lets a library name a program
(`parser … format=adapter`). Delivery uses the same three tiers and
adds no fourth.

| Tier                   | Holds                                                                                                  | Changed by                                            |
| ---------------------- | ------------------------------------------------------------------------------------------------------ | ----------------------------------------------------- |
| **Engine**             | what is true of every delivery: desired state, order, phases, the gate, permission, the journal        | a release of relmap                                   |
| **Library data**       | what is true of a platform: its kinds, how each is observed, the steps of each, what each must satisfy | a profile; overridden per repository with `configure` |
| **Repository program** | what is true of one repository: a check, a step or a generator no vocabulary expresses                 | the repository, in whatever language it likes         |

```text
 map + changelog ──▶ relmap: desired state ──▶ relmap deliver
                              │                    │  runs declared commands
                              │                    ▼
                              │              platform command lines
                              │                    ▲
                              ▼                    │ declared as steps
                     graph.json, delivery.json     │
                              │                    │
                              ▼                    │
                     repository programs ──────────┘
                     (through the client library)
```

The rule for which tier a thing belongs to:

- If it is true of every platform, it is the engine's, and it carries
  no platform's vocabulary.
- If it is a command to run and a shape to read, it is data. Data is
  the default, because data is what a repository can override the
  day a platform changes its output.
- If it needs a loop, arithmetic, a join across listings or a
  decision, it is a program. The expectation vocabulary is closed on
  purpose (`26_kinds.md`); a check that outgrows it moves to a
  program, never the vocabulary to the check.

## What "repositories that deliver nothing pay nothing" means

It does not mean a separate install. relmap already embeds
thirty-five profile libraries, and a repository gets only those it
imports; a tool is provisioned only when a verb needs it. A
repository whose map declares no delivery imports no platform
library, provisions nothing, and `relmap deliver` tells it there is
nothing to deliver. That is the same bargain every other library
makes.

## Where the code lives

**Ruled.** "relmap already mixes concerns" is a cost the repository
is paying, not a licence: about 25,000 lines of domain logic sit in
the binary crate where nothing else can call them (`74_debt.md`,
item 2). Delivery joins the binary without joining that pile:

- a model crate, `pkg/rs/deliver-model`, pure: desired state against
  observations gives a plan; expectations against observations give
  findings. It spawns nothing;
- execution through `run-exec`, which already owns processes,
  secrets, redaction and signals;
- the verb in `tools/relmap` is argument parsing and printing.

## The scope test

**Ruled.** A piece of a repository's tooling is delivery if and only
if it is a function of desired state, the declared topology and the
observed account. Applied to the two repositories:

| Piece                                            | Verdict | Where it goes                                                                                     |
| ------------------------------------------------ | ------- | ------------------------------------------------------------------------------------------------- |
| Readiness checks                                 | in      | expectations in the platform library; a repository program for what they cannot say               |
| Planning and step listing                        | in      | order and phases are the engine's; steps are library data                                         |
| Artifacts                                        | in      | a `package` step, keyed by build                                                                  |
| Status                                           | in      | the engine                                                                                        |
| Platform command wrappers                        | gone    | a command is a declared form; relmap runs it                                                      |
| Deploy configuration rendering                   | in      | `26_kinds.md`, and `90_open-questions.md` question 2                                              |
| Typed-environment and local-stack generation     | in      | the same                                                                                          |
| Credential minting                               | gone    | relmap's `secret-source` already mints and revokes                                                |
| Gate reading, version writes, dependency closure | gone    | Decided state and the graph: relmap's                                                             |
| Dependency-rule checks                           | gone    | map `rule` nodes, once relmap evaluates them                                                      |
| Contract generators                              | out     | a repository program over the graph document                                                      |
| Bootstrap tools                                  | out     | a repository program, declared as a named-only action                                             |
| Issuer-map rules                                 | out     | application policy; the map carries the data as binding attributes, the repository keeps the rule |

Nothing is "ported into a shared tool" any more. What is common to
the repositories becomes data in a profile; what is one repository's
own stays there as a program.

## The boundary that remains

relmap gains a verb that changes accounts. That is a real change to
what relmap is, and its documentation, which says relmap "never tags,
publishes or deploys anything", changes with it. What is kept is
narrower and checkable. **Ruled.**

1. **Deciding stays pure.** The crates that read declarations and
   history (`map-model`, `changelog-model`, `release-model`) never
   depend on the crates that start processes (`run-exec`,
   `tool-store`). A `rule` in relmap's own map says so, with a control
   case that plants the dependency (`80_verification.md`). Every
   deciding verb, `export` included, stays runnable with no network
   and no credential.
2. **One way in.** Only `relmap deliver apply` starts a step whose
   effect is `mutate`. Named-only actions that mutate are marked as
   such (`72_prerequisites.md`, item 8).
3. **Mutation is permitted by declaration, not by flag**
   (`30_authority.md`).

Statement 1 needs rule evaluation, which relmap documents but does
not implement (`72_prerequisites.md`, item 7).
