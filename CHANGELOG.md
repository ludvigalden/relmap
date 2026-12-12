# Changelog

## 0.34.1 (2026-12-12)

Serve podman, read libtest from stdout

The containers library serves podman, the static podman-static build pinned at
5.8.11, for programs that run tools in containers, and rust.test reads libtest
verdicts from standard output only, so a test's children no longer add verdicts.

### Added

- the containers library serves podman, a container runtime for programs

### Fixed

- rust.test reads libtest verdicts from standard output only

## 0.34.0 (2026-12-12)

Build release archives, derive records

relmap release build and the core.release-build action build, pack and
version-check a line's release archives, so a repository needs no dist script,
and release init wires them. changes derive drops commit lines a pull request
accounts for.

### Added

- changes derive drops commit lines a record's merge accounts for
- relmap release build makes the release archives; release init wires it

## 0.33.0 (2026-12-12)

Provisioned sources, private deps, workerd

Check and test place the kdlith sources a fresh checkout lacks, the release
workflow fetches private git dependencies, and workerd is served. Shims keep a
task's toolchain pin under cargo, and as-if-merged merges the caller's HEAD.

### Added

- A host provider may set env for its tool's tasks, naming {version}
- check and test place kdlith schema sources a fresh checkout lacks
- the workflow's jobs fetch private dependencies with a token
- the cloudflare library serves workerd, the Workers runtime

### Fixed

- decide --as-if-merged HEAD merges the caller's HEAD, not the branch tip
- rust.test reads a libtest-mimic trial whose name holds spaces
- an owned file that only lacks declared lines is written, not FILE004
- a shim cargo runs in a dependency's checkout keeps the task's pin

## 0.32.0 (2026-12-12)

Release by fingerprint, seal at merge

- A release record may be sealed with a bare sealed that names no commit
- a line with a fingerprint gets no release while its build is unchanged
- publish refuses a release whose build does not reproduce its digest
- A rewrite of a release record that keeps its seal moves no release
- release init adds the .github/ track and workflow lint tasks to the map
- a verdict withheld for a tool names it; one being installed is busy
- relmap built reports a changed build that no pending change releases

## 0.31.0 (2026-12-12)

preflight builds, hashless drafts, release init

- changes draft --no-commits drafts records that name no commit
- release preflight --build builds the planned releases locally
- release init writes the caller workflow and runs doctor

## 0.30.0 (2026-12-12)

deploy follow-ups and pinned release assets

- deploy runs an environment's follow-up actions once it is delivered
- a recipe's resolve of a file:// document is read on every install
- release prepare drafts, records and derives a release in one step

## 0.29.0 (2026-12-11)

--install, hashless records and decide --explain

- decide --explain says why a release waits and the way out
- deploy plan's text lines end with the version they move from
- Show the end of a finding's detail under it in the human view
- --install installs what a task needs in place of needs-install
- A change record may name no commit: its pull request's are used
- release preflight runs the plan job's checks before a merge
- A served tool skips a tag published without its assets

## 0.28.0 (2026-12-09)

wasmtime, wasm-opt and sources place

- Place the trees a kdlith.lock pins into kdlith's store
- Serve binaryen's wasm-opt as wasm.wasm-opt
- Serve wasm.wasmtime from sha256 digests pinned per platform

## 0.27.0 (2026-12-09)

Superseded releases stop failing the plan

- Decide what a merge would release before it lands: decide --as-if-merged
- Name the release pipeline's traps with their fix: relmap doctor
- An env entry can append to or prepend to a variable the caller sets
- Read TypeScript imports without a panic on a non-ASCII character
- Evict by size what has been idle first, a cache used minutes ago last
- A never-tagged release a later one supersedes is decided none, not error
- Derive a superseded version's file on demand, not require it

## 0.26.0 (2026-12-07)

Recipes compare GNU libc and macOS versions

- A when condition compares the host's GNU libc and macOS versions
- playwright.webkit installs on macOS 15+, refuses a GNU libc below 2.39

## Older releases

- 0.25.1 (2026-12-07): WebKit from the store starts on CI runners
- 0.25.0 (2026-12-07): Playwright's WebKit from the store; unpack deb
- 0.24.0 (2026-12-07): Fetch webprobe from its release; keep task output
- 0.23.0 (2026-12-06): Read 1Password an item at a time
- 0.22.0 (2026-12-06): Publish mints tags through GitHub's API
- 0.21.4 (2026-12-06): Held pool slots and checked --with labels
- 0.21.3 (2026-12-06): Publish with heavy past scoped mutation tests
- 0.21.2 (2026-12-06): Publish with heavy past scoped mutation tests
- 0.21.1 (2026-12-06): Deploy forms run after their needs
- 0.21.0 (2026-12-06): Write and seal release records
- 0.20.1 (2026-12-06): Lock store entries by key
- 0.20.0 (2026-12-06): Publish source tags from a session
- 0.19.0 (2026-12-05): Pass test runs of trees with no test code
- 0.18.0 (2026-12-05): Codes for served-request refusals
- 0.17.0 (2026-12-05): Repository offers, built-in tools, helpers
- 0.16.4 (2026-12-05): The commit floor bounds an explicit base
- 0.16.3 (2026-12-03): Fixers see the tree; the commit window's base
- 0.16.2 (2026-12-03): A fix re-checks the tree its fixers left
- 0.16.1 (2026-12-03): Moving latest pins, smarter batch order
- 0.16.0 (2026-12-03): Cargo pools, fixed options, safer upkeep
- 0.15.0 (2026-12-02): Repository cache pools and store upkeep
- 0.14.1 (2026-12-01): decide plans past removed sealed paths
- 0.14.0 (2026-12-01): Sealed releases pinned by their version files
- 0.13.2 (2026-12-01): Every sealed record's names judged by history
- 0.13.1 (2026-12-01): Sealed changes judged by their own commits
- 0.13.0 (2026-12-01): Counted run locks, cgroup memory, longest first
- 0.12.0 (2026-11-30): Infrastructure edges, helm status, kubeconform
- 0.11.0 (2026-11-30): git lfs pre-push, op's cache kept between reads
- 0.10.1 (2026-11-29): Private release pins, built-tool shims, task PWD
- 0.10.0 (2026-11-29): Select cases by a uses dependency's digest
- 0.9.0 (2026-11-28): Exclusive batch claims; filter, pin, tool fixes
- 0.8.1 (2026-11-27): Memory claims side by side; faster shims, plans
- 0.8.0 (2026-11-26): Rules by entry point and name, case ids by stem
- 0.7.0 (2026-11-26): Served and built tools, accepts, newest pins
- 0.6.0 (2026-11-24): Identities bounded by history, KDL formatting
- 0.5.0 (2026-11-24): Identities over history, test binds, work crates
- 0.4.0 (2026-11-23): Deployments, commit policy, tools outside runs
- 0.3.0 (2026-11-22): Pattern scans, graph exports, quieter runs
- 0.2.0 (2026-11-20): Dependency rules, more test runners, faster runs
- 0.1.1 (2026-11-17): First pinnable relmap release
- 0.1.0 (2026-11-16): Baseline of the first relmap development line
