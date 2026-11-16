# Vocabulary

One word, one meaning. Where relmap already has a word for a thing,
the layer uses relmap's word. Where the first draft's word already
means something else in relmap, the layer takes another.

## Terms the layer uses

| Term         | Meaning                                                                                                                                  | Origin                          |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------- |
| component    | a directory a profile kind placed; the unit of release and delivery                                                                      | relmap                          |
| line         | the components that share one version sequence                                                                                           | relmap                          |
| channel      | a named release stream of a line, declared in `changelog/config.kdl`; a prerelease channel releases `X.Y.Z-tag.N`                        | relmap                          |
| release      | one record: a line, a version, a channel                                                                                                 | relmap                          |
| promotion    | a stable release that takes over a prerelease by `promotes`                                                                              | relmap                          |
| withdrawal   | a declared fact that a release must not be live; the line's current release on that channel falls back to the newest one not withdrawn   | new (`72_prerequisites.md`)     |
| artifact     | what a component builds, of a declared kind                                                                                              | relmap                          |
| build        | the content identity of an artifact, independent of the version label where the artifact does not embed its version                      | relmap (`reuse_from`), named    |
| target       | where an artifact is delivered, of a declared kind                                                                                       | relmap                          |
| environment  | a named place deliveries converge on: it follows one or more channels, belongs to one platform account, and carries the apply permission | relmap's `env`, hoisted         |
| delivery     | one artifact going to one environment of one target; its identifier is `<artifact>@<target>/<environment>`                               | relmap's `to`, made a tuple     |
| binding      | a named runtime dependency of a component, of a declared kind, on another component or on a resource                                     | new, generalising the inference |
| resource     | a thing a component binds that no line releases: a database, a queue, a bucket, a hosted service                                         | new                             |
| platform     | an external system deliveries go to; it supplies kinds (of target, artifact, binding, resource) as library data and one adapter          | new                             |
| adapter      | the tool that speaks a platform's commands on the engine's behalf                                                                        | new                             |
| engine       | the generic tool that plans and applies; the binary `deliver`                                                                            | new                             |
| manifest     | the delivery document relmap exports: desired state                                                                                      | new                             |
| observation  | what an adapter reports as live for a delivery, and the state of the resources it binds                                                  | new                             |
| plan         | the ordered steps that take the observation to the manifest                                                                              | new                             |
| step         | one unit of adapter work, with a phase and an effect class                                                                               | new                             |
| effect class | `offline`, `observe` or `mutate`: what a step may touch                                                                                  | new                             |
| journal      | the record of what an apply did                                                                                                          | new                             |
| control      | a fixture case that plants one violation and must fail for that reason alone                                                             | relmap's suite (`invalid/`)     |

## Words the first draft used that the layer does not

| First draft's word    | Why it is dropped                                                                                                                                                      | Use instead                        |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| provider              | already three things in relmap: a test-layer `provider` (a host capability or environment a suite needs), a tool's `provide host\|env\|recipe`, and `run/providers.rs` | platform; adapter                  |
| environment instance  | relmap already has `env` on a target                                                                                                                                   | environment                        |
| deployable            | not a relmap word; relmap says a component with a delivered artifact                                                                                                   | delivered component                |
| gate (a file)         | relmap's run half has `gate` nodes; the `release.toml` files are simply gone                                                                                           | —                                  |
| preview channel       | `preview` in relmap's fixtures and in the fleet is an ephemeral per-branch channel; staging is not ephemeral                                                           | a prerelease channel, such as `rc` |
| authority             | relmap has `policy version-authority` and `authority.rs` (the `versions` verb)                                                                                         | effect class; apply permission     |
| identity              | relmap has component identity, document identity and the version identity hash                                                                                         | the specific thing: the issuer map |
| mutant                | relmap's suite already calls this a control                                                                                                                            | control                            |
| substitute            | folded into the local environment an adapter renders                                                                                                                   | local environment                  |
| work test (as a gate) | a work test is a temporary test kept outside the repository for one change; it is evidence for that change, never a standing gate                                      | fixture case                       |

## Words with more than one meaning inside relmap

These are relmap's own debt (`74_debt.md`, item 12) and are listed
here because the layer's prose must step around them.

| Word      | Meanings today                                                                                                         |
| --------- | ---------------------------------------------------------------------------------------------------------------------- |
| target    | a delivery destination; the output kind of `export`; what a path selects (`list targets`); a manifest inference target |
| provider  | as above                                                                                                               |
| identity  | as above                                                                                                               |
| index     | the changelog document index; the map's file index; a run-model trait; the export `index` target                       |
| discovery | the engine-listing cache; the `discover` verb; the test model's world                                                  |
| map       | the model; the verb that regenerates version files; `map suggest`                                                      |
| env       | a target's deploy environment; a process environment variable; `--env inherit\|clean`                                  |
