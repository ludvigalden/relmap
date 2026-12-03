# Changelog

## 0.16.1 (2026-12-03)

Moving latest pins, smarter batch order

a `latest` pin follows a newer host or release by itself; batches are expected
by runs whose store was in the same state; and a gate and the builds behind
gated batches rank by the critical path behind them.

### Changed

- Let a latest pin follow newer hosts and releases by itself
- Order a run's batches by runs whose store was in the same state

### Performance

- Rank a gate and a gated batch's builds by the critical path behind them

## 0.16.0 (2026-12-03)

Cargo pools, fixed options, safer upkeep

cargo builds in a pool per repository, so a new worktree starts from what
another built; an action can fix an option for its own tasks; and upkeep counts
a cache's size truly and leaves what a running tool uses.

### Added

- Let an action fix an option for its own tasks

### Changed

- Build cargo targets in the repository's pool

### Fixed

- Count a linked file once in a cache's size
- Hold the entries and relmap caches in use against upkeep
- Resolve a tool again once its executable changed
- Judge pinned texts by the limits their files froze

## 0.15.0 (2026-12-02)

Repository cache pools and store upkeep

A cache can be scoped to a repository: its worktrees borrow a small pool of
slots, a slot handed to another checkout rebuilds that checkout's own cargo
units and keeps what came from registries, and relmap keeps the store to a bound
after each run.

### Added

- Lend a repository's caches from a pool, and keep the store to a bound

## 0.14.1 (2026-12-01)

decide plans past removed sealed paths

- Let decide plan past a sealed change's path removed since

## 0.14.0 (2026-12-01)

Sealed releases pinned by their version files

- Judge sealed releases by the evidence their version files froze
- Fail at once when a tool's only candidate is a relmap shim

## 0.13.2 (2026-12-01)

Every sealed record's names judged by history

- Judge every name a sealed record uses at the commits it stands on

## 0.13.1 (2026-12-01)

Sealed changes judged by their own commits

- Judge what a sealed change names by its own commits once gone

## 0.13.0 (2026-12-01)

Counted run locks, cgroup memory, longest first

- Let a run lock written count=N be held by N tasks of the run at once
- Start the longest ready batches first, as green runs measured them
- Bind an action to the platforms it runs on, and plan for another one
- Add the apple profile and run library
- Let a deploy probe answer pending for a build handed over, not yet live
- Hand the release notes of the deployed version to the deploy forms
- Declare a package artifact: a platform package file to deliver
- Read versions from property lists and assignment files, or their core
- Hold memory claims to the lesser of MemAvailable and the cgroup's room
- Read yaml version files as YAML, not as JSON

## 0.12.0 (2026-11-30)

Infrastructure edges, helm status, kubeconform

- Infer edges from Terraform module sources, kustomizations and chart deps
- Classify OpenTofu's .tofu files and validate stacks with tofu
- Take values files, context, chart version and timeout in helm-deploy
- Validate Kubernetes manifests and rendered output with kubeconform
- Parse Terraform and OpenTofu files as HCL for module edges and bindings
- Read a Helm release as live only when its latest revision is deployed
- Run the pinned Rust toolchain from the store, not the host's proxies
- Write a root component's version files where map --check finds them

## 0.11.0 (2026-11-30)

git lfs pre-push, op's cache kept between reads

- Hand the push to git lfs pre-push where the root names filter=lfs
- Give 1Password's op one TMPDIR per user, so its cache outlives a read

## Older releases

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
