# Standing decisions

The owner's rulings that shape everyday work on relmap. A ruling
settles its item; anything a ruling does not settle, and that neither
the code nor `context/` carries yet, is a draft and is labelled as
one. The proposal and environments trees under `../` record their own
rulings beside their designs.

## Dependencies and builds

- kdlith is the only first-party dependency. Its `kdlith-*` crates are
  git dependencies pinned by revision in the root `Cargo.toml`, always
  at kdlith's latest revision: breakage in generated code is fixed
  where it arises, never by holding the pin back.
- A build against a local kdlith checkout is opt-in per command,
  through an uncommitted `--config` file holding the `[patch]` table.
  A patched build rewrites the lock's kdlith entries, so `Cargo.lock`
  is restored before committing.
- `Cargo.lock` and `rust-toolchain.toml` are committed, and the lock
  keeps kdlith's git sources, so `--locked` works on a clean checkout.
  The map's `bins` action and the pipeline's build step are the same
  `cargo build --release --locked`, so `relmap check` and
  `relmap test` refuse a lock a patched build rewrote.
- Every other dependency is a third-party crate, exact-pinned.
  relmap never depends on a repository that consumes it.
- relmap is MIT licensed, and generated crates inherit the workspace
  licence.

## Scope

- relmap decides, provisions and runs checks, fixers and tests; it
  never tags, publishes or deploys.
- Changes are tracked only by declared changelog records, never by
  git status, the index or diffs.
- Run results are never cached; scratch directories are allowed.

## Verification

- No unit tests: no `#[test]` or `#[cfg(test)]` in the workspace's
  crates. Behaviour is verified by the fixture suite and by work
  tests, which are never committed. The map holds the tree to this
  with `committed-tests strict`; the fixture corpus plants test code
  on purpose and is fixture data.
- `relmap check` on relmap's own tree is the gate, with the fixture
  suite as its test action. A check another tool used to run is
  carried by a native check, a declared action in `map/run.kdl`, or an
  explicit owner decision to drop it.
- Tests run deliberately: no hook runs them unless the map says so.

## Committed content

- `context/` is public and user-facing; `context.internal/` (this
  module) is committed and development-only. Device-local material
  lives only in local overlays that are never committed, and committed
  content never refers to them.
- Commit subjects are conventional, lowercase and at most 72
  characters, with no body. Committed content names no work-tracking
  ids and no private tooling.
- A statement in `context/` describes the built CLI and schemas and is
  verified against them; unimplemented behaviour is left out, not
  marked as a draft there.
