# Decisions

Each row carries its mark (`00_overview.md`) and the file that argues
it. Revision 3 reversed four of revision 2's decisions on the owner's
direction; they are listed at the end.

## Architecture

| #   | Decision                                                                                                                             | Mark     | Argued in        |
| --- | ------------------------------------------------------------------------------------------------------------------------------------ | -------- | ---------------- |
| A1  | Five kinds of state, one owner each; Desired is derived and never stored; Observed is read and never remembered                      | ruled    | `20_layer.md`    |
| A2  | Delivery is convergence: a plan is Desired minus Observed; resuming is planning again                                                | ruled    | `24_engine.md`   |
| A3  | Delivery is a verb of relmap, `relmap deliver`; there is no second binary and no second workspace                                    | directed | `20_layer.md`    |
| A4  | Three tiers: a generic engine, platform behaviour as overridable library data, repository programs where data stops                  | directed | `20_layer.md`    |
| A5  | The expectation vocabulary is closed at four shapes; a check that needs more is a program                                            | ruled    | `26_kinds.md`    |
| A6  | The scope test: delivery only if a function of desired state, the declared topology and the observed account                         | ruled    | `20_layer.md`    |
| A7  | Delivery's logic lives in a pure model crate and runs through `run-exec`; the binary crate gains only a verb                         | ruled    | `20_layer.md`    |
| A8  | relmap exports `graph.json` and `delivery.json` for programs, with a named schema and a client library; KDL is written, JSON is read | ruled    | `22_manifest.md` |
| A9  | The boundary kept: deciding crates never depend on executing crates; only `deliver apply` starts a `mutate` step                     | ruled    | `20_layer.md`    |

## Authority

| #   | Decision                                                                                                                         | Mark        | Argued in         |
| --- | -------------------------------------------------------------------------------------------------------------------------------- | ----------- | ----------------- |
| B1  | Effect classes `offline`, `observe`, `mutate` on every observation, check program and step; only `apply` starts a `mutate` step  | ruled       | `30_authority.md` |
| B2  | Each environment declares `apply listed` (the default) or `apply executed`                                                       | ruled       | `30_authority.md` |
| B3  | Stadga's production is `executed` from its migration; Skerry's environments start `listed`                                       | recommended | `30_authority.md` |
| B4  | Delivery adds no credential mechanism: steps declare secrets as actions do                                                       | ruled       | `30_authority.md` |
| B5  | No prompt and no override flag: consent is the permission, the verb with a plan file, a named operator and the write credentials | ruled       | `30_authority.md` |
| B6  | relmap's documentation stops saying it never deploys, and says instead exactly when it does                                      | directed    | `30_authority.md` |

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

**C1 and C2.** The first draft mapped staging to "the preview
channel" and production to stable, with the gate files' version
records becoming release records. Two things were wrong. `preview` in
the fleet is an ephemeral per-branch channel. And a line's version is
declared by exactly one record, so the same `1.4.0` cannot be the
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
relmap's changelog. The alternative — a rollback override passed to
`deliver` — puts Decided state outside the changelog and makes every
later plan fight it.

**C7.** The first draft read Stadga's Go module lane as a need for
per-ecosystem version schemes. That code is a dependency rule over
`go.mod` files (`51_case-stadga.md`). Every version in both
repositories is SemVer, and no fleet repository tags Go modules. The
question reopens when a repository must release under a scheme SemVer
cannot spell.

## Scope

| #   | Decision                                                                                                                         | Mark        | Argued in         |
| --- | -------------------------------------------------------------------------------------------------------------------------------- | ----------- | ----------------- |
| D1  | The contract generators are repository programs over the graph document, not part of delivery                                    | ruled       | `20_layer.md`     |
| D2  | The bootstrap tools are repository programs, declared as named-only actions                                                      | ruled       | `20_layer.md`     |
| D3  | Credential minting and the platform command wrappers are deleted, not ported                                                     | ruled       | `30_authority.md` |
| D4  | Dependency-rule code is deleted in favour of map rules                                                                           | ruled       | `72` item 7       |
| D5  | The topology models are deleted once relmap carries bindings and resources as data; until then they cannot be                    | ruled       | `72` item 4       |
| D6  | The source of bindings is the map; Terraform reads them from a file relmap owns and writes. relmap does not parse Terraform      | recommended | `62_platforms.md` |
| D7  | Terraform environments are not lines and are not delivered by the first version                                                  | ruled       | `60_taxonomy.md`  |
| D8  | A repository's existing check code may run unchanged as an `expect` program until its checks are data                            | ruled       | `70_migration.md` |
| D9  | Resources are a node kind; a local environment is generated. A general parity model is not built                                 | deferred    | `62_platforms.md` |
| D10 | Registry targets (`npm-registry`, `github-release`) are not delivered by the first version                                       | deferred    | `90` question 7   |
| D11 | Generators become fragments per kind composed by owned files, if a trial on one real output holds; otherwise repository programs | recommended | `26_kinds.md`     |

**D1 and D2.** The first draft moved both into the layer. Together
they were 4,712 of Skerry's 14,623 lines and 7,947 of Stadga's 19,080
— the largest part of the "port" — and neither passes the scope test.
Under the three tiers they are simply what a repository program is.

**D6** is recommended rather than ruled because it changes how both
repositories write their Terraform stacks.

## Naming

| #   | Decision                                                     | Mark     |
| --- | ------------------------------------------------------------ | -------- |
| E1  | The vocabulary of `14_vocabulary.md`                         | ruled    |
| E2  | The verb is `relmap deliver`, with `status`, `plan`, `apply` | directed |
| E3  | Delivery is released with relmap, on relmap's line           | ruled    |

## What revision 3 reversed

| Revision 2                                                                               | Now                                             | Why                                                                                                           |
| ---------------------------------------------------------------------------------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| A separate engine binary in a separate Cargo workspace                                   | A3: a verb of relmap                            | the split protected a claim, "relmap never deploys", that was already untrue and that the owner does not hold |
| Platform behaviour in a compiled adapter per platform, behind a protocol                 | A4: library data, overridable                   | one owner cannot keep compiled integrations current; data is what a repository can fix in its own map         |
| The seam is two documents the engine reads; relmap emits one major, the engine reads two | A8: the documents are for programs              | with one binary there is no seam to version across; the engine reads the model in memory                      |
| A guard between two workspaces                                                           | A9: a crate rule between deciding and executing | the boundary worth keeping is which code can start a process, not which binary it ships in                    |

Revision 2's error is worth naming so it is not repeated. It showed
that the first draft's identity claim was inaccurate and then kept
designing around it. A premise that has been refuted is no longer a
constraint.

## The first draft's decisions, disposed

| Old | Was                               | Now                                                 |
| --- | --------------------------------- | --------------------------------------------------- |
| 1   | Name: `deliver`                   | E2, as a verb                                       |
| 2   | Whole contract generator moves in | reversed: D1                                        |
| 3   | Bootstrap tools move in           | reversed: D2                                        |
| 4   | Own version line, starting 0.1.0  | reversed: E3                                        |
| 5   | Line and channel mapping          | replaced: C1–C4                                     |
| 6   | Migrated file formats kept        | D8: the code that reads them may stay, as a program |
