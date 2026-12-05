# What was built, and where it differs from the design

A1 to A8 are built on the branch of draft PR #56; A9 (`file`) stays
deferred, with its trigger as written. The usage and authoring profiles
under `context/` are the reference for the behaviour
(`tools_and_store.md`, "`tools path --library`", "A map that reaches a
carried library" and "The store"; `run_declarations.md`, "Carried
libraries"). The owner's rulings (`90_open-questions.md`) are built:
1, 2, 6 and 7 as they were, 3, 4, 5 and 8 as the section below says.

## Where it lives

| Change | Code                                                                                                                                                                                                               |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| A1     | `tools/relmap/src/run/serve.rs` (`--library`, the restrictions, `RELMAP-RUN046`); `vet::carried_library` reads the document over a map held in memory that imports it from a source `$carried`                     |
| A2     | `pkg/kdl/schemas/map/run.kdl` (`accept`, `versions recipes`, `bytes`), `run-model`'s vet (`RELMAP-RUN021` for the new shapes), `tool-store`'s `versions.rs` (`recipe_listing`) and `recipe.rs` (the size check)    |
| A3     | `tool-store/src/serve.rs`: the effective range (`Range::overlap`, `conjoin`), locked, installed, listed, `--refresh`, `--frozen`; the lock's `accept`, `library` and `chosen` (`pkg/kdl/schemas/tools/root.kdl`)   |
| A4     | `tool-store/src/recipe.rs`: no `tofu` served (`RELMAP-TOOL021`), every file in the mark (`tree`), `Meta::check` at each serve, `--verify full`                                                                     |
| A5     | `Store::served_key`, entries under `entries/served/`                                                                                                                                                               |
| A6     | the records (`serve.rs` in relmap), all or nothing, the hold file, `store gc` (`maint.rs`)                                                                                                                         |
| A7     | `run-exec/src/exec.rs`: a task whose arguments or `env` hold relmap's executable gets `RELMAP_STORE`                                                                                                               |
| A8     | `carries-library` in `pkg/kdl/schemas/map/run.kdl`; `Declarations::carried_profiles`, `carried_pin` and the vet in `run-model`; `tools::open_carrying` in relmap; `ToolDecl::carried` and `narrow` in `tool-store` |
| R3     | `tool-store/src/recipe.rs`: `content_key`, the plan's `legacy` and `pending`, entries under `entries/shared/`; the frozen lock's old key in `store.rs`                                                             |
| R4     | `Store::installed_in_range` (`recipe.rs`), taken in `Store::target` (`store.rs`) before the listing                                                                                                                |
| R5     | `TreeFile` and `Meta::check` (`recipe.rs`), `sys::stat`; `Store::verify` (`maint.rs`) and `store verify`                                                                                                           |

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

## The owner's rulings, as built

Each was proved by fixture cases that fail on the relmap before it and
pass after: `shared-*` for 3 and 4, `serve-metadata-*` and
`*-store-verify-whole*` for 5, `serve-carried-map-*` for 8.

### 3. Map entries keyed by what they hold

- **Which recipes.** One that only fetches and unpacks: no `run` step,
  no `requires`, no `inputs` or `inputs-check`, no `bin … via=`, at a
  version (not a moving pin), and every download with a digest known
  before it is fetched (written, published, or a signature). Anything
  else keeps the declaration's key. A download trusted on first use has
  no digest before it is fetched, so its recipe is keyed as before even
  once its lock records one: keying by the lock would give one recipe
  two keys, before and after the lock is written.
- **The key covers the bins and the probe,** not only the downloads.
  A map's entry is probed at install, and its mark keeps the facts the
  probe found and the executables it hashed; installing also makes the
  bins executable and writes the links a renamed or matched bin needs.
  So two declarations share an entry when their downloads, unpacking,
  bins and version probe (with the tool's `env` and `needs`, which the
  probe runs under) agree, whatever their names and addresses. The
  served key stays as A5 built it.
- **Map and served entries are not shared.** Map entries lie under
  `entries/shared/`, served ones under `entries/served/`, and the keys
  differ: a served entry is never probed, so a map adopting one would
  have no facts, and a served request adopting a map's would rest on a
  check it was not installed for. The trigger to join them is the first
  repository that holds both a carried tool and a map tool of the same
  bytes; `carries-library` (A8) makes a carried tool the map's without
  a second declaration, which covers the case met so far.
- **A published digest** for the key is the one the local lock
  recorded for the address under this recipe, else the list kept under
  `downloads/lists/`; with neither, the key is left until the entry is
  installed, when the list is read and kept. So a run that adopted an
  entry without the network still does.
- **Entries and locks written before are read both ways.** The content
  entry is looked for first; when it is absent, the entry under the old
  key is used while it is intact (noted `the entry installed before
entries were keyed by their downloads' digests`), and nothing moves.
  Otherwise the entry is installed under the content key. An old entry
  is not moved to its new place: an entry built in place
  (`relocatable=#false`) holds its own path. Old entries go by `store
gc`'s rules once no run uses them. A local lock that records the old
  key is rewritten to the new one by the next run that resolves to it;
  under `--frozen` it is not rewritten and still holds, since a lock
  that differs from the resolution only by the old key of the same
  entry records that entry. `RELMAP_STORE_FAULT=declared-keys` lays
  down an entry and a lock as an earlier relmap wrote them, for the
  cases; it is never set in ordinary use. Proved also against the
  relmap of `main` itself (PR #56).

### 4. A map's range prefers what is installed

- **Only a range pin** (`^1.2`, `>=1 <2`, a prefix with `range=#true`)
  takes it. A moving pin (`latest`, `stable`, an alias) still resolves
  against the listing, and a pin that is one version is that version.
- **The order:** the lock's record of the pin; else the newest version
  in range of which the store holds a complete entry this declaration
  would make, under its content key or its old key; else the newest
  listed. The tool is neither listed nor downloaded to find it, so it
  works `--offline` too (a tool its recipe requires is resolved, as it
  is for any install). `--refresh` lists anew; `--frozen` holds the
  lock.
- **Confirmed by key.** A version is taken only when recomputing the
  declaration's key for it finds a complete entry. A recipe that looks
  values up (`resolve`) is passed over, as is one whose key needs a
  digest list not at hand. The mark now records the upstream's spelling
  of the version (`raw`) where it differs; an entry an earlier relmap
  installed of a tool whose download names `{version.raw}` otherwise
  has none, is not found, and the range falls to the listing as before.
- **The lock records it as any range:** `listed` and `raw`, no
  `chosen`. The note says `resolved to V, the newest the store holds in
it`.

### 5. The per-serve check

- **The mark** of an entry keyed by what it holds records, per regular
  file, the path, size, SHA-256, inode, and modification and change
  times in nanoseconds (`inode`, `mtime_ns`, `ctime_ns`).
- **At each serve** every executable handed out is rehashed in full;
  every other file is compared by size, inode and both times, and
  rehashed in full when any differs. A mark without the times (one this
  branch wrote before) is rehashed whole once per serve. A file whose
  metadata moved and whose bytes did not is served, and rehashed again
  at each later serve: the mark is not rewritten, since a serve holds
  no entry lock. The record's `verified` gains `rehashed`.
- **A mismatch** rebuilds the entry once from the download cache, then
  is `RELMAP-TOOL007`, as before.
- **`store verify`** rehashes the whole copy of every entry whose mark
  lists its files (served entries and map entries keyed by what they
  hold; `checked whole files=N`), and the executables of the rest
  (`checked executables`). A map entry's mark lists its files, but a
  run still checks only its executables: the ruling is the per-serve
  check, and a run is no serve. A map entry whose tree cannot be marked
  (a link leaving it) is installed as before, with no file list.

### 8. `carries-library` (A8)

- **The spelling** is `carries-library "ARG"... profile=NAME`, on the
  program's tool or a `configure` of it. The profile is named so that
  `vet map` knows, without running the program, which `configure
NAME.TOOL` are a carried tool's. `vet map` refuses (`RELMAP-RUN046`)
  a `carries-library` with no argument, a profile that is a namespace
  of the map's own tools or of a library it imports, or one two tools
  carry; and (`RELMAP-RUN008`) a `configure` of a carried tool that
  writes anything but `pin`, or a pin that is not one version or range.
- **Reading the library.** `tools install`, `tools doctor`, `tools list`
  (and `tools versions` and `tools outdated`, which open the store the
  same way) resolve the program as any tool, run its executable with
  the arguments in the root, with the run's environment (credentials
  withheld) and the tool's directories first on `PATH`, and read
  standard output. The library is vetted as a request's is, must be of
  the profile named, and is kept at `libraries/KEY.kdl` in the store,
  KEY the first 16 bytes of the SHA-256 of the executable's bytes and
  the arguments: read once per build of the program. A failure is
  `RELMAP-RUN046` naming the program, and the verb exits 3.
- **Its tools** are the map's for those verbs, in use outside the
  map's runs, and are had as a request is served (`Store::serve`), so
  `tools install` prefetches the very entry a later request is served.
  The lock records the map's pin as the tool's `pin`. The runs
  (`check`, `test`, …) never run the program: no action names a
  carried tool.
- **Narrowing.** The map's pin is intersected with `accept` and the
  request's range, for the map's verbs and for `tools path --library`
  inside a root whose map carries that profile; an empty intersection
  is `RELMAP-TOOL017`, naming the pin and its `configure` with its file
  and line.
- **Proved for real** with a library generated from webprobe's
  `browsers.manifest.json` (PR #56).

## Built later: relmap's own libraries, and the host on request

Two additions, directed so that a consumer that reads relmap through
its JSON, without linking it, can ask for a common tool by name.

- **A10, `tools path --builtin`.** A request whose namespace no
  `--library` declares is served from relmap's built-in library of that
  namespace (`$relmap/profiles/NS/tools.kdl`), read as a carried
  library over a map held in memory (`vet::builtin_library`). The
  carried library's rules are kept by filtering, not by refusing the
  library: a built-in library is written for maps and holds host
  provides, recipes that run commands and downloads trusted on first
  use. Of each requested tool only the recipes a carried library may
  hold are kept (fetch and unpack, a digest on every download, no
  `requires`, `inputs` or `bin … via=`), its hints and caches are
  dropped, and a tool left with none is refused at the request:
  `RELMAP-TOOL001` (only the host has it), `RELMAP-TOOL021` (a
  download no digest vouches for) or `RELMAP-TOOL014` (a licence to
  accept). A tool with `needs` is refused too (`RELMAP-TOOL003`): a
  served path brings one executable, not the tools on its `PATH`. Only the requested tools are vetted, and the map does not
  narrow them. Inside a root whose map declares the same tool, the
  choice is not recorded: the lock's entry for that name is the map's.
  The record's `library` gains `builtin`.
- **A11, `--prefer-host`.** With `--library` or `--builtin`, the
  executable on `PATH` is taken when the tool's version probe reports
  a version in the effective range (`Store::serve_host`). The non-goal
  above, "taking a program's dependency from the host", stands as the
  default: nothing of a host executable can be checked, so the record
  says `chosen: "host"`, `provenance: "host:PATH"`, `verified: null`
  (the field is an object or null in `relmap-tools/1`, so it cannot be
  `false`), and nothing is recorded. A host that does not qualify is a
  `not host: …` note, and the store serves the request as before.
- **The installed step** (A3 step 2) walked every version the store
  holds served entries of, whoever's, and computed this declaration's
  key at each: a version only another tool had needed a digest list
  the upstream never published, and the failed fetch refused the whole
  request. A key that cannot be computed is now no match; a version no
  mark of this tool names is confirmed from the digest lists already
  kept and never fetches one; and the version as its upstream spells it
  (`{version.raw}`, `jq-1.8.2`) is carried from the mark, the lock and
  the listing into the recipe, where served downloads had used the
  bare version.

- **Refusals by code.** Each refusal of a served request carries a
  `RELMAP-*` code, so a consumer reading `--json` never matches
  wording: the requests refused before anything is served, which said
  only prose at exit 2, are `RELMAP-REQ040` to `REQ043` and, under
  `--json`, a header and `refusal` records (`Refusal` in `serve.rs`);
  a `tool` record gains `code`, the code its stderr diagnostic carries
  (`store::failure_code`). Exit codes are unchanged.

## Not built, by the design's own marks or conditions

- **#54's deprecation.** `70_migration.md` deprecates
  `$relmap/profiles/webprobe/tools.kdl` once serving _and a webprobe
  that asks for it_ are released. No such webprobe exists yet, so no
  warning is given: the import keeps working, unwarned, until a relmap
  release after that webprobe's adds the `vet map` warning.
- A9, deferred.

## Verified

- The fixture cases `serve-*`, `run-env-relmap-store` and
  `changelog-staged-ref-*` in the case files `run-serve.kdl`,
  `run-misc-2.kdl` and `tern-list.kdl` under `tests/fixtures/cases/`,
  over `tests/fixtures/run/serve/`: each rule of A1 to A7, failing on
  the relmap before the change and passing after.
- A real run on this host, in a scratch store: a carried library built
  from webprobe 0.2.0's `browsers.manifest.json` served lightpanda 1.0.4
  and Chrome for Testing 156.0.8078.73 for linux-x64, and a wrong
  digest was refused with exit 3 (PR #56 holds the commands and their
  exit codes).
