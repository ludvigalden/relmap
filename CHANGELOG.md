# Changelog

## 0.1.1 (2026-11-17)

First pinnable relmap release

relmap builds from a committed lockfile that takes kdlith from its pinned git
revision, under a pinned toolchain, so this release builds with --locked
anywhere. A pipeline runs the checks and the fixture suite on every change.

### Internal

- Keep the version of the relmap line in the workspace manifest
- Build from a committed lockfile and a pinned toolchain
- Run relmap check and the fixture suite on every change

## 0.1.0 (2026-11-16)

Baseline of the first relmap development line

relmap maps a repository, turns declared changes into release and rebuild
decisions, and runs the checks, fixers and tests its map declares. This pre-1.0
baseline is the first release on its own line.
