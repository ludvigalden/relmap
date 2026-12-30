# Changelog

## 0.40.2 (2026-12-30)

Publishing jobs alone hold the App's token

The release workflow's jobs that run a repository's own code no longer get the
App's key; those that publish still do. Only a caller that sets
dependency-repositories has something to do. The commands are as in 0.40.1.

### Changed

- the workflow mints the App's token in its publishing jobs alone

### Migration

- A caller that sets `dependency-repositories` gives the secret
  `RELMAP_DEPENDENCY_TOKEN`, a token with Contents read on those repositories;
  without it the run stops and says so. Other callers change nothing.

## 0.40.1 (2026-12-29)

The newest kdlith wherever a map pins none

A map that pins no kdlith gets the newest release, or the host's if as new.
Before, core gave 0.7.0, and the kdl library the host's or the one Cargo.lock
names. Be online for the first run after the upgrade. See Changed first.

### Added

- The workflow main-build.yml, which a repository calls by a full commit to
  publish builds of its main on the prerelease main-build: see
  .github/actions/main-build/README.md

### Changed

- The first run in a repository that pins none needs the network, unless the
  host has a kdlith: the 0.7.0 that relmap 0.40.0 stored is not used
- A new kdlith release reaches every repository that pins none within the hour.
  One that changes the layout or the generated readers shows there as findings.
  To hold a version, pin core.kdlith, and kdl.kdlith to the same one where the
  map uses the kdl library: at two versions the bare name kdlith is refused
- kdl.kdlith no longer takes an older kdlith of the host, nor builds the
  revision a Cargo.lock holds. Where the check of generated readers now fails,
  do not run relmap fix alone: raise the kdlith crates to the same release, or
  pin a release (0.5.0 or later) that generates the committed readers
- KDLITH_BIN may name a kdlith newer than the newest release. An older one stops
  the tasks that use it (exit 3) in a repository that pins none
- The release workflow restores each build slot's files into that slot's own
  directory, and takes plain files only
- Give every repository the newest kdlith, or a newer host's
- Read maps and changelogs with kdlith 0.14.0

### Fixed

- Have a tool pinned to latest where the newest cannot be looked up
- Run a name two tools provide where both are at one version

## 0.40.0 (2026-12-28)

Tools start at once in a large checkout

Starting a tool in a large checkout took minutes when no answer was kept; most
now start in about a second. Only a name several tools declare, or a tool keyed
by a unit, still reads every file. deploy apply keeps what forms print. See
Changed first.

### Added

- deploy apply keeps what each form printed and says where

### Changed

- Where the repository's files fail the map's checks, a shim now runs the tool
  the map pins, not the host's. Only for a name several tools declare, or a tool
  keyed by a unit, does it still run the host's then
- A tool built from the repository's files does not start (exit 3) when a
  directory its inputs name cannot be read
- The deploy-apply action logs what plan and apply forms print on success too.
  Declared secrets are masked, other sensitive output is not; in a public
  repository anyone can read it
- In the logs of deploy-plan, deploy-probe and deploy-apply, ::add-mask:: is the
  only workflow command taken from what relmap runs; ::warning:: and the like
  are shown as text
- deploy apply's result document is relmap.deploy-result/1.2: each task has log,
  the files its output is kept in, or null
- The actions that relmap's own actions and its reusable workflow use are pinned
  to commits; nothing updates the pins automatically

### Fixed

- Plan a check that selects every file without comparing all with all
- tools exec and the shims no longer read the repository's files

## 0.39.5 (2026-12-27)

Ledgers of any length; lightpanda 1.0.7

- A changelog or map may hold any number of documents, not 1,023
- webprobe profile: lightpanda 1.0.7; pin webprobe 0.10.0 or newer

## 0.39.4 (2026-12-27)

Merged-in changes left out; TOML pins are read

- What a merge of the default branch brings in is not the branch's
- rust.cargo reads the channel of a rust-toolchain file in TOML

## 0.39.3 (2026-12-27)

Checks leave main's commits out; Rust pins hold

- a cargo task runs the pinned toolchain outside the repository too
- check judges no commit the default branch already has

## 0.39.2 (2026-12-24)

Shims keep hyphenated names; more imports read

- check undeclared-import reads import options and more Rust and Go forms
- tool shims hand on variables whose names have a hyphen

## 0.39.1 (2026-12-24)

A regular expression no longer hides imports

- check undeclared-import reads the imports below a regular expression
- test --changed ends clean beside a suite its labels hold back
- A map change no longer ends clean past a test file that did not load

## 0.39.0 (2026-12-23)

Hooks install the tools they need, and Vitest 5

- The git hooks install the pinned tools their checks lack
- An interrupt ends a tool install, and installs have no terminal
- node.vitest gives a verdict with Vitest 5
- A run whose tool build fails ends instead of hanging
- vet changelog refuses a change whose touches names nothing

## 0.38.0 (2026-12-16)

Release libraries, file artifacts and kdlith

- Accept and expand a prefixed or underscored capture key in an argument
- A capture's prefix names its keys, and rust.build captures cdylibs
- kdl.kdlith installs kdlith from its release for a pinned version
- Release tarballs pack shared libraries and files; file artifacts ship
- release init gives a binary Linux archives only

## Older releases

- 0.37.4 (2026-12-15): Release files pass through the Actions cache
- 0.37.3 (2026-12-15): Release runs delete their files once published
- 0.37.2 (2026-12-15): Release jobs run on the caller's runner-label
- 0.37.1 (2026-12-14): core.kdlith pins kdlith 0.7.0 for the schemas
- 0.37.0 (2026-12-14): list secrets names each secret's sources
- 0.36.4 (2026-12-13): a run by hand can vouch for a named commit
- 0.36.3 (2026-12-13): stuck releases publish; stale cargo errors clear
- 0.36.2 (2026-12-13): shims under cargo no longer cache map errors
- 0.36.1 (2026-12-13): enable and disable name an ignore set again
- 0.36.0 (2026-12-13): Live by built digest; faster changelog reads
- 0.35.1 (2026-12-12): core.versions runs only for its inputs
- 0.35.0 (2026-12-12): release prepare writes version files
- 0.34.2 (2026-12-12): Tags at seal merges; worktree hooks
- 0.34.1 (2026-12-12): Serve podman, read libtest from stdout
- 0.34.0 (2026-12-12): Build release archives, derive records
- 0.33.0 (2026-12-12): Provisioned sources, private deps, workerd
- 0.32.0 (2026-12-12): Release by fingerprint, seal at merge
- 0.31.0 (2026-12-12): preflight builds, hashless drafts, release init
- 0.30.0 (2026-12-12): deploy follow-ups and pinned release assets
- 0.29.0 (2026-12-11): --install, hashless records and decide --explain
- 0.28.0 (2026-12-09): wasmtime, wasm-opt and sources place
- 0.27.0 (2026-12-09): Superseded releases stop failing the plan
- 0.26.0 (2026-12-07): Recipes compare GNU libc and macOS versions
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
