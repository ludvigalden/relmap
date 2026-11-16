# Organising the verbs

relmap has about thirty verbs in one flat list. Nothing in the list
says which of the four concerns (`10_scope.md`) a verb belongs to,
and several names collide. Someone who wants to know "what do I run
to release" has to read the whole census.

## Today, by concern

| Concern  | Verbs today                                                                                                                                                                           |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Describe | `vet map`, `list parts…units`, `classify`, `identity`, `reach`, `map suggest`, `files`, `library check`                                                                               |
| Decide   | `vet changelog`, `list changelog…refs`, `affected`, `pending`, `latest`, `version`, `versions`, `coverage`, `fingerprint`, `config`, `decide`, `explain`, `map`, `lock`, `refs check` |
| Run      | `check`, `fix`, `test`, `install`, `run`, `plan`, `discover`, `tools`, `store`, `hook`, `list actions…cases`                                                                          |
| Export   | `export`                                                                                                                                                                              |

The collisions:

- `map` is the model, the verb that regenerates version files and the
  markdown changelog, and the prefix of `map suggest`.
- `version` presents one component's version; `versions` checks
  version files against the changelog; the module behind `versions`
  is named `authority`.
- `list targets` lists what a path selects, not delivery targets.
- `plan` plans a run verb's tasks.
- `vet`, `lock --check`, `versions`, `map --check`, `files --check`
  and `library check` are six validators with six shapes.

## The proposal

**Recommended**, as one breaking change with the old names accepted
for one release.

- **The everyday verbs stay at the top**: `check`, `fix`, `test`,
  `run`, `vet`, `export`. They are what a person and a hook type.
- **Everything else moves under its concern's noun.**

| Group              | Holds                                                                                              |
| ------------------ | -------------------------------------------------------------------------------------------------- |
| `relmap map …`     | `list`, `classify`, `identity`, `reach`, `suggest`, `files`, `library`                             |
| `relmap changes …` | `list`, `affected`, `pending`, `coverage`, `config`, `lock`, `refs`                                |
| `relmap release …` | `latest`, `version`, `check-versions`, `fingerprint`, `decide`, `explain`, `write` (today's `map`) |
| `relmap tools …`   | `list`, `install`, `doctor`, `outdated`, `store`, `plan`, `discover`, `hooks`                      |

- **One validator.** `relmap vet` takes a family or none, and the
  five other checks become things it reports: locks, version files,
  generated changelog, owned files, the embedded library.
- **One machine form.** Every reporting verb takes `--json`
  (`60_debt.md`, item 6).

The names in the table are a first cut; the grouping is the proposal.

## Why this is in the proposal at all

The grouping is the same four-way split the crates should follow
(`60_debt.md`, items 2 and 3): describing crates, deciding crates,
running crates, and a binary that parses arguments and prints. Today
about 25,000 lines of logic live in the binary crate. A verb tree
that mirrors the concerns makes it obvious where a new piece of logic
belongs before it is written, which is cheaper than moving it after.
