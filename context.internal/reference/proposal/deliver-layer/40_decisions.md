# Decisions

This file replaces the first draft's six provisional decisions. Each
row carries its mark (`00_overview.md`) and the file that argues it.

## Architecture

| #   | Decision                                                                                                                          | Mark        | Argued in        |
| --- | --------------------------------------------------------------------------------------------------------------------------------- | ----------- | ---------------- |
| A1  | Five kinds of state, one owner each; Desired is derived and never stored; Observed is read and never remembered                   | ruled       | `20_layer.md`    |
| A2  | Delivery is convergence: a plan is Desired minus Observed; resuming is planning again                                             | ruled       | `24_engine.md`   |
| A3  | The seam is two exported documents, `graph.json` and `delivery.json`; the engine never invokes relmap                             | ruled       | `22_manifest.md` |
| A4  | A document names its schema and major; additive within a major; relmap emits one major, the engine reads two                      | ruled       | `22_manifest.md` |
| A5  | The engine holds no platform vocabulary and no decision logic; platform code lives in one adapter per platform, behind a protocol | ruled       | `26_adapters.md` |
| A6  | The scope test: in the layer only if a function of the manifest, the declared topology and the observed account                   | ruled       | `20_layer.md`    |
| A7  | The engine and adapters live in relmap's repository as a separate Cargo workspace, on lines of their own                          | recommended | `20_layer.md`    |
| A8  | The guard is three checkable statements, the second a map rule with a control case                                                | ruled       | `20_layer.md`    |

## Authority

| #   | Decision                                                                                                                         | Mark        | Argued in         |
| --- | -------------------------------------------------------------------------------------------------------------------------------- | ----------- | ----------------- |
| B1  | Effect classes `offline`, `observe`, `mutate` on every operation and step; only `apply` starts a `mutate` step                   | ruled       | `30_authority.md` |
| B2  | Each environment declares `apply listed` (the default) or `apply executed`                                                       | ruled       | `30_authority.md` |
| B3  | Stadga's production is `executed` from its migration; Skerry's environments start `listed`                                       | recommended | `30_authority.md` |
| B4  | The layer mints and stores no credential; `relmap run` hosts it and supplies secrets per action                                  | ruled       | `30_authority.md` |
| B5  | No prompt and no override flag: consent is the permission, the verb with a plan file, a named operator and the write credentials | ruled       | `30_authority.md` |

## Release model

| #   | Decision                                                                                                                                                                       | Mark        | Argued in        |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------- | ---------------- |
| C1  | One line per independently versioned delivered component                                                                                                                       | ruled       | below            |
| C2  | Staging is a long-lived prerelease channel (`rc`), production is `stable`, promotion is a stable release with `promotes`; a production-only repository declares `stable` alone | ruled       | below            |
| C3  | An environment follows one or more channels and takes the highest release among them that is not withdrawn                                                                     | ruled       | `22_manifest.md` |
| C4  | "Already live" is equality of builds, not of version labels; a promotion that adds no change reuses the build                                                                  | ruled       | `22_manifest.md` |
| C5  | Declared versions only move forward; a rollback is a withdrawal of a release, not a release of a lower version                                                                 | recommended | `24_engine.md`   |
| C6  | Promotion is checked at the gate: an environment declared `proven-in` another receives only a build observed live there; there is no waiver flag                               | ruled       | `24_engine.md`   |
| C7  | SemVer only                                                                                                                                                                    | deferred    | below            |

**C1 and C2.** The old decision 5 mapped staging to "the preview
channel" and production to stable, with the gate files' version
records becoming release records. Two things were wrong. `preview`
in the fleet is an ephemeral per-branch channel. And a line's version
is declared by exactly one record, so the same `1.4.0` cannot be the
state of two channels. Under C2 staging runs `1.4.0-rc.2` and
production runs `1.4.0`, the release that promotes it. The visible
consequence is that the two environments show different version
labels for the same build; C4 is what makes that harmless.

The cost of C1 is real and is not hidden: a change to a shared
package that reaches twelve lines needs twelve release records, where
Skerry's `increment --dependents-of` wrote twelve numbers. Lines must
not be merged to save the ceremony, because the versions genuinely
move apart. The ceremony is reduced by drafting
(`72_prerequisites.md`, item 10).

**C5** is recommended rather than ruled because it adds a concept to
relmap's changelog. The alternative — a rollback override held by the
engine — puts Decided state outside the changelog and makes every
later plan fight it.

**C7.** The first draft read Stadga's Go module lane as a need for
per-ecosystem version schemes. That code is a dependency rule over
`go.mod` files (`51_case-stadga.md`). Every version in both
repositories is SemVer, and no fleet repository tags Go modules. The
question reopens when a repository must release under a scheme
SemVer cannot spell.

## Scope

| #   | Decision                                                                                                                    | Mark        | Argued in         |
| --- | --------------------------------------------------------------------------------------------------------------------------- | ----------- | ----------------- |
| D1  | The contract generators do not move into the layer; they become a tool of their own, reading the graph document             | ruled       | `20_layer.md`     |
| D2  | The bootstrap tools do not move into the layer; they stay repository-local, declared as named-only actions                  | ruled       | `20_layer.md`     |
| D3  | Credential minting is deleted, not ported                                                                                   | ruled       | `30_authority.md` |
| D4  | Dependency-rule code is deleted in favour of map rules                                                                      | ruled       | `72` item 7       |
| D5  | The topology models are deleted once relmap carries bindings and resources as data; until then they cannot be               | ruled       | `72` item 4       |
| D6  | The source of bindings is the map; Terraform reads them from a file relmap owns and writes. relmap does not parse Terraform | recommended | `62_platforms.md` |
| D7  | Terraform environments are not lines and are not delivered by the first version                                             | ruled       | `60_taxonomy.md`  |
| D8  | The observation payloads of the Cloudflare adapter keep the account-layout and state-snapshot formats at first              | ruled       | `26_adapters.md`  |
| D9  | Resources are a node kind; a local environment is rendered by an adapter. A general parity model is not built               | deferred    | `62_platforms.md` |
| D10 | Registry targets (`npm-registry`, `github-release`) are not delivered by the first version                                  | deferred    | `90` question 6   |

**D1 and D2** reverse the old decisions 2 and 3. Together those two
pieces were 4,712 of Skerry's 14,623 lines and 7,947 of Stadga's
19,080 — the largest part of the "port" — and neither passes the
scope test.

**D6** is recommended rather than ruled because it changes how both
repositories write their Terraform stacks.

## Naming

| #   | Decision                                                               | Mark        |
| --- | ---------------------------------------------------------------------- | ----------- |
| E1  | The vocabulary of `14_vocabulary.md`                                   | ruled       |
| E2  | The engine's binary is `deliver`; an adapter's is `deliver-<platform>` | recommended |
| E3  | The engine and each adapter start their own lines at `0.1.0`           | ruled       |

## The first draft's decisions, disposed

| Old | Was                               | Now                                 |
| --- | --------------------------------- | ----------------------------------- |
| 1   | Name: `deliver`                   | E2                                  |
| 2   | Whole contract generator moves in | reversed: D1                        |
| 3   | Bootstrap tools move in           | reversed: D2                        |
| 4   | Own version line, starting 0.1.0  | E3, per component                   |
| 5   | Line and channel mapping          | replaced: C1–C4                     |
| 6   | Migrated file formats kept        | D8, scoped to the adapter's payload |
