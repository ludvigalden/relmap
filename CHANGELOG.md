# Changelog

## 0.13.2 (2026-12-01)

Every sealed record's names judged by history

vet changelog judges every name a sealed change or release uses with one
resolver, at the work tree and then at the commits the record stands on, reading
the map there whole; pending records are judged at the work tree.

### Fixed

- Judge every name a sealed record uses at the commits it stands on

## 0.13.1 (2026-12-01)

Sealed changes judged by their own commits

vet changelog no longer refuses a released change's touch or note unit that has
since left the map, as long as one of the change's commits, or its first parent,
held it; pending changes are still judged against the map alone.

### Fixed

- Judge what a sealed change names by its own commits once gone

## 0.13.0 (2026-12-01)

Counted run locks, cgroup memory, longest first

A run lock can be held by N tasks at once, memory claims are held to what the
cgroups leave, and ready batches start longest first; actions bind to platforms,
with an apple profile, package artifacts and deploy notes.

### Added

- Let a run lock written count=N be held by N tasks of the run at once
- Start the longest ready batches first, as green runs measured them
- Bind an action to the platforms it runs on, and plan for another one
- Add the apple profile and run library
- Let a deploy probe answer pending for a build handed over, not yet live
- Hand the release notes of the deployed version to the deploy forms
- Declare a package artifact: a platform package file to deliver
- Read versions from property lists and assignment files, or their core

### Fixed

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

## 0.10.1 (2026-11-29)

Private release pins, built-tool shims, task PWD

- Fetch a private repository's GitHub release through the API with a token
- Give each task a PWD naming the directory it runs in
- Keep the tools exec answer of a tool built from the repository's files

## 0.10.0 (2026-11-29)

Select cases by a uses dependency's digest

- Select cases below a file by the digest a uses dependency carries

## 0.9.0 (2026-11-28)

Exclusive batch claims; filter, pin, tool fixes

- Let a suite or a provider claim its batches exclusive of their run
- Judge a whole-deny suite by the cases --tag and --covers leave it
- Read a map whose pinned relmap cannot be had, saying how to meet the pin
- End quietly when the reader of stdout closes it early
- Write rewrite records and drafts in the layout core.kdl-format checks
- Check gofumpt 0.12.0 against digests the Go library writes
- Read the hadolint digest from the release's combined checksum file

## 0.8.1 (2026-11-27)

Memory claims side by side; faster shims, plans

- Run tasks that claim memory side by side while the host has room
- Keep a tools exec answer file for each PATH a checkout is run under
- Compile each path pattern once and ask the tree about a path once

## 0.8.0 (2026-11-26)

Rules by entry point and name, case ids by stem

- Let a rule's allow limit the entry points an import names
- Let a rule's allow limit the names an import takes
- Name a files suite's cases by their file stems
- Run the next tool on PATH from a shim when the map does not read

## Older releases

- 0.7.0 (2026-11-26): Served and built tools, accepts, newest pins
- 0.6.0 (2026-11-24): Identities bounded by history, KDL formatting
- 0.5.0 (2026-11-24): Identities over history, test binds, work crates
- 0.4.0 (2026-11-23): Deployments, commit policy, tools outside runs
- 0.3.0 (2026-11-22): Pattern scans, graph exports, quieter runs
- 0.2.0 (2026-11-20): Dependency rules, more test runners, faster runs
- 0.1.1 (2026-11-17): First pinnable relmap release
- 0.1.0 (2026-11-16): Baseline of the first relmap development line
