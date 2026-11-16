# Verification

The workspace's policy applies to the layer unchanged: no unit tests,
and no committed test code. The standing gate is the fixture suite.

The first draft named four things that turn out not to exist as it
described them: stub sets of `relmap export` output, a planted
mutant, a guard gate "in the fixture/work-test tier", and work tests
as a tier. This file replaces them with what the suite can actually
carry, given `72_prerequisites.md` items 6 and 7.

## Four suites, one harness

| Suite          | Binary under test        | Input                                     | Scripted                     |
| -------------- | ------------------------ | ----------------------------------------- | ---------------------------- |
| relmap's       | `relmap`                 | fixture repositories                      | the tools relmap runs        |
| the engine's   | `deliver`                | manifests and recorded observations       | the fixture adapter          |
| each adapter's | `deliver-<platform>`     | protocol input and recorded account state | the platform's command lines |
| the pair's     | `relmap`, then `deliver` | a fixture repository                      | the fixture adapter          |

All four run under the one harness, which is why it must name its
binaries (item 6).

## Contract fixtures

The manifests relmap's suite blesses are the manifests the engine's
suite reads: the same files. A change to relmap that alters a
manifest changes a file the engine's cases depend on, in the same
commit, and the engine's suite says whether it still reads it. No
stub of relmap's output is written by hand, so none can drift from
what relmap writes.

For the previous schema major, the blessed files of that major are
kept, and the engine's suite reads both sets.

## The fixture adapter

A platform no repository uses, with invented kinds, implemented
entirely as recordings for the stub tool. Every engine case runs
against it. The engine's suite therefore fails if the engine depends
on any real platform's vocabulary. Engine cases never mention a real
platform; adapter cases never test the engine's rules.

## Recorded observations

`check` is a pure function of a delivery, its bindings and an
observation (`26_adapters.md`), so a recorded observation stands in
for an account. Skerry's 29 readiness cases — a state file and the
finding it must or must not produce — become the Cloudflare
adapter's cases as they are. Stadga's cases follow the code they
test: rule cases go to its map's `vet`, gate-file cases go with the
gate files, the rest to the adapter.

This is also the answer to the first draft's question about the
self-check runners: the per-repository runner is deleted, and what
it offered — running the real checks over a committed snapshot — is
the engine's `--observations` mode, kept as a feature.

## Controls

relmap's suite already has a convention for proving a check can
fail: a control is a case that layers one violation over a clean
fixture and must fail for that reason alone, with the exact codes
asserted. The layer's controls, each paired with the clean case it
breaks:

| Control                                                                | Must show                                                |
| ---------------------------------------------------------------------- | -------------------------------------------------------- |
| a crate under `deliver/` depends on a relmap crate, and the reverse    | the guard rule fails `vet map` with the rule's code      |
| a readiness finding in the plan                                        | no `shift` step is invoked: asserted from the stub's log |
| an adapter that exits non-zero, times out, or prints unreadable output | a finding per delivery, never a skip, and no `shift`     |
| an `unknown` observation                                               | a finding and no step                                    |
| a plan with bindings and no check evaluated                            | the gate fails                                           |
| `apply` on an environment declared `listed`                            | refused before the first step                            |
| an observation that changed between plan and apply                     | the apply stops as stale before any `mutate` step        |
| a manifest of an unsupported major, or of another document             | exit 2 before any adapter starts                         |
| a `mutate` step requested outside `apply`                              | refused by the engine                                    |
| a manifest from a dirty or unknown tree                                | `apply` refused                                          |
| an observed version above the manifest's that is not withdrawn         | `drift`, a finding, no step                              |

"Was not invoked" is asserted from the stub's log of calls, which is
why the stub must key on the whole argument vector (item 6).

## Work tests

A work test is a temporary test for one change, kept outside the
repository. It is how a change to the engine or an adapter is shown
to work while it is being made, and its evidence belongs to that
change. It is not a tier of the standing gate, and nothing here
relies on one persisting.

## Live accounts

**No automated gate touches a live account**, and none provisions a
real resource.

- The first `observe` of an adapter against a real account, and the
  first run of each kind of `mutate` step, is a deliberate act by an
  operator, recorded with its journal.
- A repository's first plan after migration is compared with its old
  tool's plan for the same state before the old tool is deleted
  (`70_migration.md`, step 5).
- What a green plan does and does not prove is stated in
  `30_authority.md`.
