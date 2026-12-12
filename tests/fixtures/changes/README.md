# Layers for the change-record verbs

Each directory is a `layer` over the `tern` fixture.

| Layer      | What it adds                                                                                               |
| ---------- | ---------------------------------------------------------------------------------------------------------- |
| `branch`   | `fixtures/history.tsv` with branch `work` (see the file's header) and no record for the branch's commits   |
| `recorded` | the same history, with a change record for each of the branch's commits that needs one, filed by its date  |

`fixtures/fill-drafts.sh` in `branch` writes a summary into every draft
`relmap changes draft --write` left under `changelog/changes/`, as an
author would before committing them.

`derive` adds `fixtures/record.sh SLUG REV...` for the real-git cases of
`relmap changes derive`: it writes the change record `SLUG` naming the
commit of each `REV`, filed under the UTC day of `HEAD`'s commit.

`version-write` is a layer over `valid/no-releases-dir` (with
`hashless`): the repository as a Cargo workspace whose version the
workspace manifest, an npm wrapper and a properties file carry, with the
workspace's lockfile and that of a second workspace, `examples/perch`,
which takes `wren-core` by path, for `relmap versions --write` and
`relmap release prepare`.
