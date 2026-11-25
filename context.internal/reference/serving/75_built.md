# What was built, and where it differs from the design

A1 to A7 are built on the branch of draft PR #56. A8 (`carries-library`)
and A9 (`file`) stay deferred, with their triggers as written. The
usage and authoring profiles under `context/` are the reference for the
behaviour (`tools_and_store.md`, "`tools path --library`";
`run_declarations.md`, "Carried libraries"). Each open question of
`90_open-questions.md` is built as recommended, and none is ruled yet.

## Where it lives

| Change | Code                                                                                                                                                                                                             |
| ------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A1     | `tools/relmap/src/run/serve.rs` (`--library`, the restrictions, `RELMAP-RUN046`); `vet::carried_library` reads the document over a map held in memory that imports it from a source `$carried`                   |
| A2     | `pkg/kdl/schemas/map/run.kdl` (`accept`, `versions recipes`, `bytes`), `run-model`'s vet (`RELMAP-RUN021` for the new shapes), `tool-store`'s `versions.rs` (`recipe_listing`) and `recipe.rs` (the size check)  |
| A3     | `tool-store/src/serve.rs`: the effective range (`Range::overlap`, `conjoin`), locked, installed, listed, `--refresh`, `--frozen`; the lock's `accept`, `library` and `chosen` (`pkg/kdl/schemas/tools/root.kdl`) |
| A4     | `tool-store/src/recipe.rs`: no `tofu` served (`RELMAP-TOOL021`), every file in the mark (`tree`), `Meta::check` at each serve, `--verify full`                                                                   |
| A5     | `Store::served_key`, entries under `entries/served/`                                                                                                                                                             |
| A6     | the records (`serve.rs` in relmap), all or nothing, the hold file, `store gc` (`maint.rs`)                                                                                                                       |
| A7     | `run-exec/src/exec.rs`: a task whose arguments or `env` hold relmap's executable gets `RELMAP_STORE`                                                                                                             |

## Decisions taken while building

- **`bytes` is not in the key.** The digest fixes the size, and a
  declaration that writes `bytes` must share the entry of one that does
  not (`serve-shared-digest` failed until it came out).
- **Served entries lie under `entries/served/`**, not under the first
  declaration's name: an entry that serves several names is no one
  name's. The store's walks are three levels deep either way.
- **A published digest is read when the key is computed**, from the
  list kept under `downloads/lists/` by its address, so the key is known
  before the download and again offline. A `sha256-from` digest so read
  holds the download as the upstream's (`origin=upstream`).
- **Signature-only downloads** are keyed by the signature's address
  and key, since their digest is not known before they are fetched.
- **No probe for a served tool**, neither at the install nor at a
  serve: a browser that cannot start on a host without its libraries
  is still the checked build. Its mark records no facts.
- **The lock's `chosen` keeps the first step** that chose the version,
  so a serve from the lock does not rewrite it each time.
- **Under `--frozen` a locked version whose entry is gone is installed
  again** (the lock matches; nothing differs). Outside `--frozen` such
  a version falls to step 2, as the design's step 1 says.
- **`--json` and all or nothing**: every record is written; while any
  request is not served, a served record has `bins` empty and `prefix`
  and `hold` null, with a note. So no path reaches stdout unless every
  request was served, in either output.
- **The restrictions are checked per request**, at exit 2. A
  `relmap vet` of a carried library on its own (the design's "`relmap
vet` refuses") is not built: no verb vets a document that no map
  imports. The trigger is the first consumer whose build wants to vet
  its generated library without asking for a path.
- **A pgp keyring inline** is not built: `signature minisign … key=`
  already writes minisign's key inline (`40_integrity.md`).
- **The intersection is judged over versions as a continuum.**
- **The flags of serving refuse without `--library`** (`--no-root`,
  `--refresh`, `--offline`, `--frozen`, `--verify`): `tools path` of a
  map's tools is what it was.
- **The pre-commit hook** refused any merge that brings change
  records of the other side (`RELMAP-HOOK001`, judged against HEAD
  alone). Fixed on the same branch, as a commit of its own, so that
  main could be merged in at all.
- **The secret scan of the pre-commit hook** read the diagnostics
  registry's `RELMAP-RUN031` as a key whenever that file was staged
  without `.betterleaksignore`, which holds its fingerprint: the scan
  copies only the files it is given. `security.betterleaks-check` now
  takes the repository's ignore file into its copy; a commit of its
  own, since adding the two new codes staged the registry.

## Not built, by the design's own marks or conditions

- **#54's deprecation.** `70_migration.md` deprecates
  `$relmap/profiles/webprobe/tools.kdl` once serving _and a webprobe
  that asks for it_ are released. No such webprobe exists yet, so no
  warning is given: the import keeps working, unwarned, until a relmap
  release after that webprobe's adds the `vet map` warning.
- A8 and A9, deferred.

## Verified

- The fixture cases `serve-*`, `run-env-relmap-store` and
  `changelog-staged-ref-*` in `tests/fixtures/cases.txt`, over
  `tests/fixtures/run/serve/`: each rule of A1 to A7, failing on the
  relmap before the change and passing after.
- A real run on this host, in a scratch store: a carried library built
  from webprobe 0.2.0's `browsers.manifest.json` served lightpanda 1.0.4
  and Chrome for Testing 156.0.8078.73 for linux-x64, and a wrong
  digest was refused with exit 3 (PR #56 holds the commands and their
  exit codes).
