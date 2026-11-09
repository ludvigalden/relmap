# Verbs

The verb set, with each verb's own flags (`--root`, `--jobs` and
`--trace` are accepted everywhere and not repeated). Verbs marked
_reads git_ fail closed without a usable repository;
`reference/presented_version.md` covers the one degradation.

## Census

| Verb                                                              | Does                                                                                                                                                                 |
| ----------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vet map` / `vet changelog`                                       | validate every document of a family against the embedded schema; optional positional files narrow the report, the whole family is still read                         |
| `list parts` … `list refs`                                        | report what the map and changelog hold (below)                                                                                                                       |
| `refs check`                                                      | resolve every commit ref through the rewrites and the history; reads git                                                                                             |
| `classify [PATH]...`                                              | where each named path sits in the map: class, part, components, workspaces, inputs; every file when none is named                                                    |
| `identity [PATH]... --json`                                       | the public identifiers of each component and part, by dimension, with the source of the one in effect                                                                |
| `reach <PATH>... --impact <IMPACT> --json`                        | every unit a change to the paths reaches, with its effective impact, line, the path that brought it, and the edges it stopped at                                     |
| `affected [CHANGE] / --path <PATH>...`                            | what one change means for every unit (outcome, impact, bump, next version, why), the lines' verdicts, the release set, the stale artifacts; always one JSON document |
| `fingerprint <COMPONENT> --json`                                  | the component's buildprint: a blake3 hash over the declared changes that reach it, the edges its build reads, and its identifiers                                    |
| `config --json`                                                   | the changelog configuration in effect, merged over the built-in core layer, with the layer each value was taken from                                                 |
| `latest [LINE] --channel <CHANNEL> --json`                        | each line's newest release per channel and the coverage boundary, from the release records alone                                                                     |
| `pending --line <LINE> --channel <CHANNEL> --json`                | the changes no release record includes                                                                                                                               |
| `versions`                                                        | every version file a line declares against the changelog's latest release of that line                                                                               |
| `version <COMPONENT> --channel --json --force`                    | the version a build presents; degrades without git                                                                                                                   |
| `coverage --json`                                                 | every commit since each line's last sealed release no change accounts for; fails under the error policy; reads git                                                   |
| `map [--check]`                                                   | regenerate the per-version files under `.config/generated/releases/` and the configured markdown changelog; `--check` writes nothing; reads git                      |
| `decide --branch <BRANCH> [--remote] [--assume-covered] --json`   | for each line and channel the branch may publish on: release, none, or error; reads git and the remote's tags                                                        |
| `explain <LINE \| COMPONENT> [VERSION] --branch --channel --json` | what is behind each decision, or behind one version file                                                                                                             |
| `hook run <HOOK> / hook install [--print]`                        | the git hooks; `reference/hooks_and_locks.md`                                                                                                                        |
| `export --out <DIR> [--target] ...`                               | changelog data for pipelines; `reference/exports.md`; reads no git                                                                                                   |
| `lock --check / lock regenerate / lock suggest`                   | the changelog period locks; `reference/hooks_and_locks.md`                                                                                                           |
| `library check <DIR>`                                             | compare the built-in schema and profile library with a source directory; any difference fails                                                                        |

`list` subcommands: `parts`, `components`, `profiles`, `selectors`,
`edges`, `changelog`, `releases`, `refs` (the last reads git).

## Shapes

Each shape below is the observed output on a repository with a Rust
workspace, a pnpm workspace and a Go module.

    $ relmap vet map
    ok: vet map documents=7 files=122 components=15 parts=17 edges=21
    $ relmap vet changelog
    ok: vet changelog documents=35

A finding replaces `ok:` with `failed:` and exits 1.

    $ relmap list parts
    part pkg/go/internal/wire components [. tools/syncd]
    $ relmap list components
    component apps/console kinds [node-package]
    $ relmap list profiles
    profile rust on [import marker Cargo.toml]
    $ relmap list selectors
    selector glob pkg/rs/* components [pkg/rs/ledger pkg/rs/report]
    $ relmap list edges
    edge apps/console pkg/es/client kind build from [manifest:node-package]
    $ relmap list changelog
    document changes 2026/09/28 report-pdf-export changelog/changes/2026/09/28/report-pdf-export.kdl
    $ relmap list releases
    line tern releases [0.4.0-rc.2 0.4.0-pre.ledger-v2.1 0.4.0-rc.1 0.3.0]
    $ relmap list refs
    ref changelog/changes/2026/10/13/ledger-internal-cache.kdl commit dc9081… -> c2c1cf7… via replace:rc1-amend

`list refs` and `refs check` follow every commit ref through the
rewrite records (`via direct`, `via replace:<slug>`, `via
fallback:<slug>`), then resolve it in the repository's history;
`refs check` ends with `refs check total=27 resolved=27 unresolved=0`.

    $ relmap classify pkg/rs/ledger/src/cache.rs apps/console
    file pkg/rs/ledger/src/cache.rs class rust-source part pkg/rs/ledger/src/cache.rs components [pkg/rs/ledger] workspaces [] inputs []
    file apps/console absent
    $ relmap identity pkg/rs/ledger
    unit pkg/rs/ledger id tern-ledger inferred claims [rust:rust-crate=tern-ledger] binaries [tern-ledger] inferred
    $ relmap reach pkg/rs/ledger/src/cache.rs
    reach tools/tern impact public line tern path [pkg/rs/ledger build tools/tern]
    stopped pkg/es/runtime runtime to tools/tern
    $ relmap fingerprint pkg/rs/ledger
    fingerprint pkg/rs/ledger blake3:2b258fb399881a71cdb99349246aed489aa11cd1938c20a89202f9959f9fdc0e
    $ relmap config
    layers [repo core]
    set /categories/breaking/label "Breaking" from core
    $ relmap latest
    latest tern rc 0.4.0-rc.2 at -
    latest tern boundary 0.4.0-rc.1 at c0ffee…0020
    $ relmap pending
    change api-contract-pagination
    pending 5 changes
    $ relmap versions
    line tern 0.4.0-rc.2
    manifest Cargo.toml 0.4.0-rc.2 agrees

A manifest that disagrees is a `version-drift` error (exit 1). With
`--json`, `fingerprint` also lists the changes the hash covers, and
each `latest` row of a sealed release gives the seal's commit as
`sealed_at`.

`affected` writes one JSON document whose top-level keys are `schema`,
`query`, the change (`change`, or `hypothetical` naming the command
line), `impact`, `category`, `seed`, `units` (each with `unit`,
`outcome` — `release-required`, `rebuild-only` or `stale` —
`effective_impact`, `line`, `bump`, `version_file` and an `explain`
path), `stopped`, `unaffected`, `lines` (each line's verdict and its
`next` version per channel), `release` (the components to release and
the artifacts' `publish_order`), `rebuild_only` and `artifacts_stale`.

    $ relmap coverage
    boundary tern 0.4.0-rc.1 sealed-at 2194c8…
    commit e12b43a… lines [api] uncovered
    uncovered e12b43a… 2026-10-21 lines [api] units [@repo apps/console]
    coverage verdict=fail policy=error in-scope=10 uncovered=1 touches-warnings=0

`coverage` exits 1 while any in-scope commit is uncovered under the
error policy; the `verdict=` line names the policy in effect. Commits
accounted for print `referenced by [<slugs>]` or `exempt <name>`.

    $ relmap map
    map: records=19 written=0 deleted=0 unchanged=19
    $ relmap map --check
    failed: map --check records=19 differ=1        # exit 1, with a GEN00x diagnostic per file

    $ relmap decide --branch beta
    decision es-runtime beta none version 1.2.0-beta.1 tag runtime-v1.2.0-beta.1 reason tag exists and identity matches
    decide branch=beta head=96db6c… channels=[beta] decisions=1 release=0 none=1 error=0

A decision is `release` (publish the line's latest version), `none`
(already published or nothing to publish) or `error` (blocked, with
its reason). A line with changes that need its release and that no
release record includes yet is `none` with the reason `unreleased
changes need a release record` and their count, as `pending N` (in
JSON, `pending`), on each of its channels; this holds for a line that
delivers no artifact too, which `decide` never publishes.
`--assume-covered <COMMIT>` starts the coverage walk after a commit an
earlier run already checked.

    $ relmap explain --branch beta es-runtime
    explain es-runtime beta decision none 1.2.0-beta.1 tag runtime-v1.2.0-beta.1
    delivery es-runtime position 6 of 6 order [go-sdk notify api site-docs tern es-runtime]
    tag runtime-v1.2.0-beta.1 published on remote origin: tag exists and identity matches
    …

`explain <COMPONENT> <VERSION>` explains one derived version file
instead (by component key or path). Naming a line the branch publishes
nothing on is a usage error: `relmap: line tern publishes nothing
from branch beta`, exit 2.
