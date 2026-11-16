# Vocabulary

One word, one meaning. Where relmap already has a word for a thing,
delivery uses relmap's word. Where the first draft's word already
means something else in relmap, delivery takes another.

## Terms delivery uses

| Term               | Meaning                                                                                                                                  | Origin                          |
| ------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------- |
| component          | a directory a profile kind placed; the unit of release and delivery                                                                      | relmap                          |
| line               | the components that share one version sequence                                                                                           | relmap                          |
| channel            | a named release stream of a line, declared in `changelog/config.kdl`; a prerelease channel releases `X.Y.Z-tag.N`                        | relmap                          |
| release            | one record: a line, a version, a channel                                                                                                 | relmap                          |
| promotion          | a stable release that takes over a prerelease by `promotes`                                                                              | relmap                          |
| withdrawal         | a declared fact that a release must not be live; the line's current release on that channel falls back to the newest one not withdrawn   | new (`72_prerequisites.md`)     |
| artifact           | what a component builds, of a declared kind                                                                                              | relmap                          |
| build              | the content identity of an artifact, independent of the version label where the artifact does not embed its version                      | relmap (`reuse_from`), named    |
| target             | where an artifact is delivered, of a declared kind                                                                                       | relmap                          |
| environment        | a named place deliveries converge on: it follows one or more channels, belongs to one platform account, and carries the apply permission | relmap's `env`, hoisted         |
| delivery           | one artifact going to one environment of one target; its identifier is `<artifact>@<target>/<environment>`                               | relmap's `to`, made a tuple     |
| binding            | a named runtime dependency of a component, of a declared kind, on another component or on a resource                                     | new, generalising the inference |
| resource           | a thing a component binds that no line releases: a database, a queue, a bucket, a hosted service                                         | new                             |
| platform           | an external system deliveries go to; in relmap it is a profile library that declares kinds and their delivery behaviour                  | new                             |
| kind               | of a target, artifact, binding or resource: library data, with attributes and, for delivery, how it is observed, stepped and checked     | relmap, extended                |
| engine             | the part of `relmap deliver` that is true of every delivery                                                                              | new                             |
| observation        | what a declared command reports as live for a delivery, and the state of the resources it binds                                          | new                             |
| expectation        | a declared condition an observation must satisfy; one of four shapes, or a program                                                       | new                             |
| plan               | the ordered steps that take the observation to desired state                                                                             | new                             |
| step               | one declared command or program, with a phase and an effect class                                                                        | new                             |
| effect class       | `offline`, `observe` or `mutate`: what a step may touch                                                                                  | new                             |
| repository program | a repository's own code at one of the four hooks, reading relmap's documents through the client library                                  | new                             |
| document           | `graph.json` or `delivery.json`: what relmap exports for programs                                                                        | new                             |
| journal            | the record of what an apply did                                                                                                          | relmap's run evidence, extended |
| control            | a fixture case that plants one violation and must fail for that reason alone                                                             | relmap's suite (`invalid/`)     |

## Words earlier revisions used that delivery does not

| Word                  | Why it is dropped                                                                                                                                                      | Use instead                        |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| provider              | already three things in relmap: a test-layer `provider` (a host capability or environment a suite needs), a tool's `provide host\|env\|recipe`, and `run/providers.rs` | platform                           |
| adapter               | revision 2's compiled per-platform binary, which no longer exists; and relmap already has `parser … format=adapter`                                                    | kind; repository program           |
| manifest              | revision 2's name for the delivery document as a seam between binaries; relmap also calls package manifests manifests                                                  | the delivery document              |
| the layer             | there is no separate layer: delivery is a verb of relmap                                                                                                               | delivery; `relmap deliver`         |
| environment instance  | relmap already has `env` on a target                                                                                                                                   | environment                        |
| deployable            | not a relmap word; relmap says a component with a delivered artifact                                                                                                   | delivered component                |
| gate (a file)         | relmap's run half has `gate` nodes; the `release.toml` files are simply gone                                                                                           | —                                  |
| preview channel       | `preview` in relmap's fixtures and in the fleet is an ephemeral per-branch channel; staging is not ephemeral                                                           | a prerelease channel, such as `rc` |
| authority             | relmap has `policy version-authority` and `authority.rs` (the `versions` verb)                                                                                         | effect class; apply permission     |
| identity              | relmap has component identity, document identity and the version identity hash                                                                                         | the specific thing: the issuer map |
| mutant                | relmap's suite already calls this a control                                                                                                                            | control                            |
| substitute            | folded into the local environment a generator renders                                                                                                                  | local environment                  |
| work test (as a gate) | a work test is a temporary test kept outside the repository for one change; it is evidence for that change, never a standing gate                                      | fixture case                       |

The bundle's directory keeps its name, `deliver-layer`, so that links
to it hold.

## Words with more than one meaning inside relmap

These are relmap's own debt (`74_debt.md`, item 12) and are listed
here because delivery's prose must step around them.

| Word      | Meanings today                                                                                                         |
| --------- | ---------------------------------------------------------------------------------------------------------------------- |
| target    | a delivery destination; the output kind of `export`; what a path selects (`list targets`); a manifest inference target |
| provider  | as above                                                                                                               |
| identity  | as above                                                                                                               |
| index     | the changelog document index; the map's file index; a run-model trait; the export `index` target                       |
| discovery | the engine-listing cache; the `discover` verb; the test model's world                                                  |
| map       | the model; the verb that regenerates version files; `map suggest`                                                      |
| env       | a target's deploy environment; a process environment variable; `--env inherit\|clean`                                  |
| plan      | `relmap plan VERB`, the tasks a run would start; a delivery plan, which observes                                       |
