# Changelog

## 0.21.4 (2026-12-06)

Held pool slots and checked --with labels

A run holds the pool slots it was lent until it ends, so no other process
collects what a later task of it still runs; a build whose captured path is gone
runs again; and --with takes a comma list and refuses a label nothing carries.

### Fixed

- Hold a lent pool slot until the run that used it ends
- Build again where a taken-over capture names a path that is gone
- Take a comma list in --with and refuse a label nothing carries

## 0.21.3 (2026-12-06)

Publish with heavy past scoped mutation tests

A scoped mutation-testing action that --with heavy opts in is skipped on a
whole-repository run instead of refusing it, so relmap publish --with heavy
gates a release in repositories with the node or go profile.

## 0.21.2 (2026-12-06)

Publish with heavy past scoped mutation tests

A scoped mutation-testing action that --with heavy opts in is skipped on a
whole-repository run instead of refusing it, so relmap publish --with heavy
gates a release in repositories with the node or go profile.

### Fixed

- Skip a scoped action that --with opts in on a whole-repository run

## 0.21.1 (2026-12-06)

Deploy forms run after their needs

- Run a deploy form after the tasks its action needs, never in their place

## 0.21.0 (2026-12-06)

Write and seal release records

- Write and seal release records: changes release and changes seal
- Refuse a tar archive's escaping link from its listing, before extracting

## 0.20.1 (2026-12-06)

Lock store entries by key

- Lock a store entry by its key, never as a host path into the store

## 0.20.0 (2026-12-06)

Publish source tags from a session

- Mint a release's source tags in a session with relmap publish
- Let an action take the secrets of another action with secrets-of
- Warn of an input that names another unit's marker file
- Class audio files as media and OFL licences as licence text
- List a private GitHub repository's tool tags through the API
- Keep a workspace whose own files an input names for its members
- Run a whole-allow suite whole on a changed map or a gone path

## 0.19.0 (2026-12-05)

Pass test runs of trees with no test code

- Pass a test run where the map commits no test code

## 0.18.0 (2026-12-05)

Codes for served-request refusals

- Give every refusal of a served tools path request a code

## 0.17.0 (2026-12-05)

Repository offers, built-in tools, helpers

- Describe what a repository offers in one read-only relmap env call
- Serve built-in library tools to programs, and the host's on request
- Name the repository beside the root in tool records
- Take a secret from a credential helper with from helper
- Fetch a served tool by the version its upstream publishes
- Stop a served request failing on another tool's stored version

## Older releases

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
