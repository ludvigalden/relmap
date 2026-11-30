# Vocabulary

One word, one meaning, across all three parts. Where relmap already
has a word for a thing, the proposal uses relmap's word.

**Since 0.4.0 (noted 2026-11-30, `40_decisions.md`, S6):** relmap
plans deployments itself, so "plan" is also its word, in `relmap deploy
plan`; a **deployment** is a delivery as `relmap deploy` judges it; and
withdrawal is built as a release record's `yanked` node. "No delivery
engine" below means the one revision 3 designed, which `relmap deploy`
is not.

## Terms

| Term               | Meaning                                                                                                             | Origin                       |
| ------------------ | ------------------------------------------------------------------------------------------------------------------- | ---------------------------- |
| component          | a directory a profile kind placed; the unit of release and delivery                                                 | relmap                       |
| line               | the components that share one version sequence                                                                      | relmap                       |
| channel            | a named release stream of a line, declared in `changelog/config.kdl`; a prerelease channel releases `X.Y.Z-tag.N`   | relmap                       |
| release            | one record: a line, a version, a channel                                                                            | relmap                       |
| promotion          | a stable release that takes over a prerelease by `promotes`                                                         | relmap                       |
| withdrawal         | a declared fact that a release must not be live; the line's current release falls back to the newest not withdrawn  | new (`50_changes.md`)        |
| artifact           | what a component builds, of a declared kind                                                                         | relmap                       |
| build              | the content identity of an artifact, independent of the version label where the artifact does not embed its version | relmap (`reuse_from`), named |
| target             | where an artifact is delivered, of a declared kind                                                                  | relmap                       |
| environment        | a named place a target is delivered to, bound to a channel                                                          | relmap's `env`               |
| delivery           | one artifact going to one environment of one target; its identifier is `<artifact>@<target>/<environment>`          | relmap's `to`, made a tuple  |
| desired state      | for every delivery, the version and build that should be live, and the order: computed by relmap, never stored      | new                          |
| document           | `graph.json` or `delivery.json`: what relmap exports for programs                                                   | new                          |
| client library     | the library a program uses to run relmap and read its documents                                                     | new (Part 2)                 |
| repository program | a repository's own tool, standing on relmap through the client library                                              | new (Part 3)                 |
| shared tool        | a tool several repositories use, in a repository of its own, standing on relmap the same way                        | new (Part 3)                 |
| hand-off           | relmap's contribution to delivery ending at a document                                                              | new                          |
| control            | a fixture case that plants one violation and must fail for that reason alone                                        | relmap's suite (`invalid/`)  |

## Words earlier revisions used that this proposal does not

| Word                                     | Why it is dropped                                                                                                     | Use instead                        |
| ---------------------------------------- | --------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| the layer, the engine                    | there is no delivery engine in relmap, and no single layer: there are tools on top                                    | repository program; shared tool    |
| adapter                                  | revision 2's compiled per-platform binary; and relmap already has `parser … format=adapter`                           | —                                  |
| kind (with behaviour), expectation       | revision 3's declared observation, steps and assertions: logic in declarations                                        | —                                  |
| plan (of a delivery), step, effect class | a delivery tool's vocabulary, not relmap's; `relmap plan VERB` keeps its meaning                                      | —                                  |
| binding, resource (as map nodes)         | infrastructure topology belongs to the tool that manages it                                                           | edge                               |
| manifest                                 | revision 2's name for the delivery document; relmap also calls package manifests manifests                            | the delivery document              |
| provider                                 | already three things in relmap: a test-layer `provider`, a tool's `provide host\|env\|recipe`, and `run/providers.rs` | platform                           |
| deployable                               | not a relmap word                                                                                                     | delivered component                |
| gate (a file)                            | relmap's run half has `gate` nodes; the `release.toml` files are what the migration deletes                           | gate file                          |
| preview channel                          | `preview` in the fleet is an ephemeral per-branch channel; staging is not ephemeral                                   | a prerelease channel, such as `rc` |
| authority, identity                      | both already mean other things in relmap                                                                              | the specific thing                 |
| mutant                                   | relmap's suite already calls this a control                                                                           | control                            |
| work test (as a gate)                    | a work test is a temporary test kept outside the repository for one change                                            | fixture case                       |

## Words with more than one meaning inside relmap

relmap's own debt (`60_debt.md`, item 12), listed because the prose
must step around them.

| Word      | Meanings today                                                                                                         |
| --------- | ---------------------------------------------------------------------------------------------------------------------- |
| target    | a delivery destination; the output kind of `export`; what a path selects (`list targets`); a manifest inference target |
| provider  | as above                                                                                                               |
| identity  | component identity; document identity; the version identity hash                                                       |
| index     | the changelog document index; the map's file index; a run-model trait; the export `index` target                       |
| discovery | the engine-listing cache; the `discover` verb; the test model's world                                                  |
| map       | the model; the verb that regenerates version files; `map suggest`                                                      |
| env       | a target's deploy environment; a process environment variable; `--env inherit\|clean`                                  |
