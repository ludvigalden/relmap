# Layers for the change-record verbs

Each directory is a `layer` over the `tern` fixture.

| Layer      | What it adds                                                                                               |
| ---------- | ---------------------------------------------------------------------------------------------------------- |
| `branch`   | `fixtures/history.tsv` with branch `work` (see the file's header) and no record for the branch's commits   |
| `recorded` | the same history, with a change record for each of the branch's commits that needs one, filed by its date  |

`fixtures/fill-drafts.sh` in `branch` writes a summary into every draft
`relmap changes draft --write` left under `changelog/changes/`, as an
author would before committing them.
