# Decisions

Each row carries its mark (`../00_overview.md`). Decisions about the
client library and about delivery tools are in their own parts; this
file holds what concerns relmap.

## Scope

| #   | Decision                                                                                                        | Mark     | Argued in     |
| --- | --------------------------------------------------------------------------------------------------------------- | -------- | ------------- |
| S1  | relmap is an aggregator with four concerns: describe, decide, run, export. It replaces no established tool      | directed | `10_scope.md` |
| S2  | relmap computes and does not converge: no observing, planning, applying, drift detection or readiness checking  | directed | `10_scope.md` |
| S3  | relmap does not own infrastructure topology; it reads the edges it needs from declarations and structured files | directed | `10_scope.md` |
| S4  | Logic several repositories share becomes a tool on top of relmap, in a repository of its own, never relmap code | directed | `10_scope.md` |
| S5  | relmap has no verb that delivers; it runs whatever a map declares when that is named, as today                  | ruled    | `10_scope.md` |
| S6  | Deployment stays: `relmap deploy` judges, probes and applies deployments through declared `kind=deploy` actions | directed | below         |

**S6 (2026-11-30)** supersedes S5, and S2 except for readiness
checking. S2 and S5 stay above as they were recorded. `relmap deploy
plan|probe|apply` shipped in 0.4.0: it compares each deployment's live
build with the published release it should run, applies the difference
and, where the action has a `drift` form, detects drift. The
platform's commands live in the actions, several of them declared by
relmap's own libraries. Still cut: the `relmap deliver` verb and its
engine, phases and readiness gate, readiness expectations, effect
classes with an apply permission, and bindings and resources as map
nodes. S3 stands. C6 below is built, as a release record's `yanked`
node.

## The declaration language

| #   | Decision                                                                                                           | Mark  | Argued in            |
| --- | ------------------------------------------------------------------------------------------------------------------ | ----- | -------------------- |
| L1  | A node states a fact, holds no second language beyond a command and a pattern, and conditions only on static facts | ruled | `20_declarations.md` |
| L2  | The built-in libraries' embedded shell becomes named scripts or tools; `vet map` warns on embedded shell           | ruled | `20_declarations.md` |
| L3  | KDL is what people write; JSON is what programs read                                                               | ruled | `22_documents.md`    |

## What relmap exports

| #   | Decision                                                                                                                  | Mark        | Argued in         |
| --- | ------------------------------------------------------------------------------------------------------------------------- | ----------- | ----------------- |
| X1  | Two documents, `graph.json` and `delivery.json`, from declarations relmap already reads; no schema change to produce them | ruled       | `22_documents.md` |
| X2  | A document names its schema and major; additive within a major; a new major is a breaking release                         | ruled       | `22_documents.md` |
| X3  | Deterministic, self-consistent or absent, one spelling per thing                                                          | ruled       | `22_documents.md` |
| X4  | relmap grows no writer per platform tool; tool-native files are a program's job or an owned file's                        | recommended | `22_documents.md` |

## Desired state

| #   | Decision                                                                                                          | Mark        | Argued in             |
| --- | ----------------------------------------------------------------------------------------------------------------- | ----------- | --------------------- |
| C1  | Five kinds of state; relmap owns Declared, Decided and Desired; Desired is derived and never stored               | ruled       | `24_desired-state.md` |
| C2  | Staging is a long-lived prerelease channel, production is `stable`, promotion is a stable release with `promotes` | ruled       | `24_desired-state.md` |
| C3  | "Already live" is equality of builds, not of version labels                                                       | ruled       | `24_desired-state.md` |
| C4  | One total delivery order, from declared and inferred edges                                                        | ruled       | `24_desired-state.md` |
| C5  | One line per independently versioned delivered component                                                          | ruled       | `24_desired-state.md` |
| C6  | A rollback is a withdrawal recorded on the release, not a release of a lower version                              | recommended | `24_desired-state.md` |
| C7  | Environments as repository declarations that follow several channels                                              | deferred    | `24_desired-state.md` |
| C8  | SemVer only                                                                                                       | deferred    | `24_desired-state.md` |

## Structure

| #   | Decision                                                                                | Mark        | Argued in       |
| --- | --------------------------------------------------------------------------------------- | ----------- | --------------- |
| V1  | Verbs are grouped by concern; the everyday verbs stay at the top; one validator         | recommended | `30_verbs.md`   |
| V2  | The crates follow the same four-way split; the binary crate parses arguments and prints | ruled       | `60_debt.md`    |
| V3  | Deciding crates never depend on executing crates, checked by a rule in relmap's own map | ruled       | `50_changes.md` |

## What changed between revisions

| Was                                                                           | Now          | Why                                                                       |
| ----------------------------------------------------------------------------- | ------------ | ------------------------------------------------------------------------- |
| Rev 2: a second binary with a compiled adapter per platform                   | S4           | one owner cannot keep compiled integrations current                       |
| Rev 3: `relmap deliver`, an engine with phases, a gate and plan files         | S2           | convergence is what Terraform and Kubernetes already do                   |
| Rev 3: kinds that declare observation, steps and expectations                 | L1           | behaviour and assertions inside declarations                              |
| Rev 3: bindings and resources in the map, written out to Terraform            | S3           | relmap taking over another tool's source of truth                         |
| Rev 3: environments hoisted and following several channels, as a prerequisite | C7, deferred | desired state can be exported from the declarations that exist            |
| Rev 2 and 3: target kinds as library data, as a prerequisite                  | `60_debt.md` | still right, no longer blocking: the first consumers' kind is in the list |

Two lessons from the churn, recorded so they are used. A premise
that has been shown false is no longer a constraint: revision 2 kept
a second binary to protect a claim it had itself refuted. And a
design that answers "where should this logic live" with "in relmap"
three times running should be asked whether the logic is relmap's at
all.
