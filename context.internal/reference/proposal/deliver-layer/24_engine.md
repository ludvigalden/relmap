# The engine

`deliver` is small on purpose. It reads a manifest, talks to
adapters, and does four things.

| Verb     | Does                                                            | Highest effect it may cause |
| -------- | --------------------------------------------------------------- | --------------------------- |
| `status` | Desired against Observed, per delivery                          | `observe`                   |
| `ready`  | the readiness checks alone                                      | `observe`                   |
| `plan`   | the steps that take Observed to Desired, written as a plan file | `observe`                   |
| `apply`  | runs a plan file's steps                                        | `mutate`                    |

Every verb takes `--manifest FILE` and may be narrowed by
`--environment`. `status`, `ready` and `plan` take
`--observations DIR` to read recorded observations instead of asking
an adapter: the offline mode, and the form every fixture case uses.
`plan --rehearse` also runs each step's offline form where the
adapter declares one.

## Planning

For each delivery, in the manifest's order, the engine compares the
manifest's build with the observation:

| Observed                                           | Outcome                                                   |
| -------------------------------------------------- | --------------------------------------------------------- |
| the manifest's build                               | `unchanged`: no step                                      |
| nothing live                                       | `first`: steps to bring it up                             |
| another build, of a version the manifest withdraws | `withdraw`: steps to the manifest's build, which is older |
| another build, of a lower version                  | `advance`: steps to the manifest's build                  |
| another build, of a higher or unknown version      | `drift`: a finding and no step                            |
| the adapter cannot tell                            | `unknown`: a finding and no step                          |

The engine asks the adapter for the steps of each delivery that has
an outcome with steps. It does not know what a step does. It knows
each step's **phase** and **effect class**:

| Phase     | What a step in it may do                                                   | Examples                               |
| --------- | -------------------------------------------------------------------------- | -------------------------------------- |
| `package` | turn a built component into the platform's deployable form, keyed by build | bundling                               |
| `render`  | produce the platform configuration for one delivery                        | deploy configuration with resource ids |
| `prepare` | change the account without changing what serves traffic                    | migrations before code, an upload      |
| `shift`   | change what serves traffic                                                 | a version deploy                       |

Between `prepare` and `shift` stands the **gate**, which is the
engine's own: the readiness checks, evaluated over a fresh
observation. The plan runs phases across deliveries, not deliveries
across phases: every `package`, every `render`, every `prepare`, the
gate, then each `shift` in the manifest's order. That is the order
both repositories already use.

## The gate

Fail-closed, and generic. **Ruled.**

- An adapter that fails, times out, or answers what the engine cannot
  read produces a finding, never a skip.
- An `unknown` observation is a finding.
- A delivery whose bindings include a kind the adapter has no check
  for is reported as unchecked for that kind, by name, in the plan.
- A gate that evaluated no check at all for a plan with bindings
  fails: it cannot pass vacuously.
- An environment declared `proven-in OTHER` passes only if the
  delivery's build is observed live in `OTHER`.
- If the gate holds any finding, no `shift` step runs and none is
  listed as runnable.

The `proven-in` rule is how promotion is checked. Skerry's
`promote` wrote a gate file once a layout showed staging ran the
version. Here a stable release that promotes a prerelease unchanged
has the prerelease's build, so "staging ran it" is simply "this build
is live in the environment production is proven in". There is no
waiver flag: a repository without a live staging omits `proven-in`,
in a reviewed change to its map.

## Applying

`apply --plan FILE --operator NAME` runs the plan's steps.

- **Only where permitted.** A delivery whose environment is declared
  `apply listed` is never applied; `apply` on a plan that contains
  one fails before the first step (`30_authority.md`).
- **Only from a known tree.** A manifest whose `tree` block is absent
  or says `dirty` is refused.
- **Only against the account it was planned for.** Before the first
  `mutate` step of each delivery, the engine observes that delivery
  again. If the observation differs from the one the plan recorded,
  the apply stops: the plan is stale.
- **In order, stopping at the first failure.** No step after a failed
  one runs. Nothing is undone.
- **No interactive prompt.** Consent is the verb, the plan file and
  the environment's declared permission, together.

## Failure, resume, rollback

Three of the first draft's open questions close here. **Ruled.**

- **Partial failure.** An apply that stops leaves the account
  somewhere between two states. The next `plan` observes it and plans
  the remainder. For that to work an observation distinguishes what
  is staged from what is live, so an upload that succeeded is not
  repeated, and an adapter's `prepare` steps are idempotent or
  observable. There is no resume command and no journal replay.
- **Rollback.** Declared state moves only forward: a version is never
  reused and a lower one is never released. Taking a release out of
  service is a **withdrawal**, a reviewed edit to its release record.
  Desired state then names the newest release not withdrawn, the
  plan's outcome is `withdraw`, and the adapter supplies the steps.
  Migrations are never unapplied: a `withdraw` plan has no
  `before_code` steps, and the readiness check for applied migrations
  accepts those of withdrawn versions. The fix that follows is a new,
  higher release.
- **Ordering conflicts.** The manifest's order is the only order. The
  account never reorders a plan. A binding observed in the account
  that the manifest does not declare is a readiness finding.

## Concurrency

Two operators applying at once are caught by the re-observation
before each delivery's first `mutate` step: the second sees an
account the plan did not record and stops. The engine takes no lock
of its own; a platform that offers one is an adapter's business.

## The journal

Each apply appends records to a journal file given by `--journal`:
the operator, the digests of the manifest and the plan, and per step
the delivery, the adapter and its version, the redacted command, the
exit, and the digests of the observations before and after. Hosted
under `relmap run`, the journal lands in the run's evidence
directory, which already exists for run records.

The journal is evidence, not state: nothing reads it to decide
anything. It is not committed. Whether an adapter also stamps the
plan's digest onto the deployed version, so the platform itself
points back at the evidence, is `90_open-questions.md`, question 4.

## Performance

- One manifest read replaces four relmap invocations per delivery
  run, each of which classified the map and indexed the changelog two
  or three times.
- Observation is batched: one adapter process per platform account,
  streaming one record per delivery, with adapters for different
  accounts running side by side.
- Within an adapter, one listing per resource kind, never one call
  per binding.
- Application is sequential by design; the time it takes is the
  platform's.

## Exit codes

relmap's, so a host action classifies them without a table of its
own: 0 nothing to do or all done; 1 findings (drift, a failed gate, a
failed step); 2 usage, an unreadable manifest, or an unsupported
schema; 3 an incomplete run (an adapter unavailable, an interrupt).
