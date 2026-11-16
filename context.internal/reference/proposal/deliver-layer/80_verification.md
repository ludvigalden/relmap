# Verification

The workspace's policy applies unchanged: no unit tests, and no
committed test code. The standing gate is the fixture suite.

The first draft named four things that turn out not to exist as it
described them: stub sets of `relmap export` output, a planted
mutant, a guard gate "in the fixture/work-test tier", and work tests
as a tier. Revision 2 replaced them with four suites over two
binaries. With delivery inside relmap there is one binary and one
suite, and delivery is verified the way every other run library is.

## How relmap already verifies a library

A run library's forms are exercised against recorded output of the
real tool, replayed by the stub under the tool's name; the suite
holds such recordings for the built-in libraries under
`tests/fixtures/run/libs`. A delivery kind is the same thing: a form
and a reader. Its cases are recordings of the platform's command
line and the observation or step relmap must make of them.

One change to the stub is needed first. It chooses a reply by a
tool's first one or two arguments; platform commands differ in their
later ones, and "this command was never run" must be assertable
(`72_prerequisites.md`, item 6).

## The fixture platform

`nimbus`: a library in the fixture corpus with invented kinds, and a
stub for its command line. Every case that tests the engine —
ordering, phases, the gate, permission, staleness — uses `nimbus` and
nothing else. Those cases cannot pass if the engine has learned a
real platform's vocabulary. Cases for a real library test only that
library's forms and readers.

## Recorded observations

An expectation is a pure function of a delivery, its bindings and an
observation, so a recorded observation stands in for an account.
Skerry's 29 readiness cases — a state file and the finding it must or
must not produce — are the acceptance test for the Cloudflare
library, twice over:

1. first with Skerry's existing check code running as an `expect`
   program, where they must pass unchanged;
2. then check by check, as each becomes data: a check has moved when
   its data form gives the same verdicts on the same cases.

Stadga's cases follow the code they test: rule cases go to its map's
`vet`, gate-file cases go with the gate files.

This is also the answer to the first draft's question about the
self-check runners: the per-repository runner is deleted, and what it
offered — the real checks over a committed snapshot — is
`relmap deliver status --observations`, kept as a feature.

## The documents and the client library

The suite blesses `graph.json` and `delivery.json` for the tern
fixture, which already declares targets with environments. The client
library's cases read those same blessed files. A change to relmap
that alters a document changes a file the client's cases depend on,
in the same commit.

## Controls

relmap's suite already has a convention for proving a check can fail:
a control is a case that layers one violation over a clean fixture
and must fail for that reason alone, with the exact codes asserted.
Delivery's controls, each paired with the clean case it breaks:

| Control                                                                          | Must show                                                |
| -------------------------------------------------------------------------------- | -------------------------------------------------------- |
| a deciding crate depends on an executing crate                                   | the boundary rule fails `vet map` with the rule's code   |
| a readiness finding in the plan                                                  | no `shift` step is invoked: asserted from the stub's log |
| an observing command that exits non-zero, times out, or prints unreadable output | a finding per delivery, never a skip, and no `shift`     |
| a reader that meets a renamed field                                              | `unknown`, a finding and no step — never "nothing live"  |
| an `expect` program that fails                                                   | a finding                                                |
| a plan with bindings and no expectation evaluated                                | the gate fails                                           |
| `deliver apply` on an environment declared `listed`                              | refused before the first step                            |
| an observation that changed between plan and apply                               | the apply stops as stale before any `mutate` step        |
| a plan made from other desired state                                             | refused                                                  |
| a step with no declared effect class                                             | `vet map` fails                                          |
| a `mutate` step reached by `deliver plan`                                        | not started: asserted from the stub's log                |
| a dirty or unreadable tree                                                       | `deliver apply` refused                                  |
| an observed version above the desired one that is not withdrawn                  | `drift`, a finding, no step                              |
| a `configure` over a kind's step                                                 | the repository's form runs, not the library's            |

## Work tests

A work test is a temporary test for one change, kept outside the
repository. It is how a change is shown to work while it is being
made, and its evidence belongs to that change. It is not a tier of
the standing gate, and nothing here relies on one persisting.

## Live accounts

**No automated gate touches a live account**, and none provisions a
real resource.

- The first observation of a library's kinds against a real account,
  and the first run of each kind of `mutate` step, is a deliberate
  act by an operator, recorded with its journal.
- A repository's first plan after migration is compared with its old
  tool's plan for the same state before the old tool is deleted
  (`70_migration.md`, step 5).
- What a green plan does and does not prove is stated in
  `30_authority.md`.
