# The engine

The engine is the part of `relmap deliver` that is true of every
delivery. It knows desired state, order, phases, the gate and
permission. It knows no platform: everything it runs is a declared
form from a library (`26_kinds.md`).

| Verb             | Does                                                            | Highest effect it may cause |
| ---------------- | --------------------------------------------------------------- | --------------------------- |
| `deliver status` | Desired against Observed, per delivery, with readiness findings | `observe`                   |
| `deliver plan`   | the steps that take Observed to Desired, written as a plan file | `observe`                   |
| `deliver apply`  | runs a plan file's steps                                        | `mutate`                    |

Each may be narrowed by `--environment`. `status` and `plan` take
`--observations DIR` to read recorded observations instead of running
the observing commands: the offline mode, and the form most fixture
cases use. `plan --rehearse` also runs each step's rehearsal form
where one is declared.

`relmap plan` already exists and means something else: the tasks a
run verb would start, with nothing run and nothing resolved. A
delivery plan has to observe, so it is its own verb.

## Planning

For each delivery, in desired state's order, the engine compares the
desired build with the observation:

| Observed                                      | Outcome                                                |
| --------------------------------------------- | ------------------------------------------------------ |
| the desired build                             | `unchanged`: no step                                   |
| nothing live                                  | `first`: steps to bring it up                          |
| another build, of a version withdrawn         | `withdraw`: steps to the desired build, which is older |
| another build, of a lower version             | `advance`: steps to the desired build                  |
| another build, of a higher or unknown version | `drift`: a finding and no step                         |
| the observing command cannot tell             | `unknown`: a finding and no step                       |

For each delivery with steps, the engine expands the steps its
target kind and binding kinds declare. It does not know what a step
does. It knows each step's **phase** and **effect class**:

| Phase     | What a step in it may do                                                   | Examples                               |
| --------- | -------------------------------------------------------------------------- | -------------------------------------- |
| `package` | turn a built component into the platform's deployable form, keyed by build | bundling                               |
| `render`  | produce the platform configuration for one delivery                        | deploy configuration with resource ids |
| `prepare` | change the account without changing what serves traffic                    | migrations before code, an upload      |
| `shift`   | change what serves traffic                                                 | a version deploy                       |

Between `prepare` and `shift` stands the **gate**, which is the
engine's own: every expectation of the plan's deliveries, evaluated
over a fresh observation. The plan runs phases across deliveries, not
deliveries across phases: every `package`, every `render`, every
`prepare`, the gate, then each `shift` in order. That is the order
both repositories already use.

## The gate

Fail-closed, and generic. **Ruled.**

- An observing command or a check program that fails, times out, or
  prints what its reader cannot read produces a finding, never a
  skip.
- An `unknown` observation is a finding.
- A delivery whose bindings include a kind that declares no
  expectation is reported as unchecked for that kind, by name, in the
  plan.
- A gate that evaluated no expectation at all for a plan with
  bindings fails: it cannot pass vacuously.
- An environment declared `proven-in OTHER` passes only if the
  delivery's build is observed live in `OTHER`.
- If the gate holds any finding, no `shift` step runs and none is
  listed as runnable.

The `proven-in` rule is how promotion is checked. Skerry's `promote`
wrote a gate file once a layout showed staging ran the version. Here
a stable release that promotes a prerelease unchanged has the
prerelease's build, so "staging ran it" is simply "this build is live
in the environment production is proven in". There is no waiver flag:
a repository without a live staging omits `proven-in`, in a reviewed
change to its map.

## Applying

`relmap deliver apply --plan FILE --operator NAME` runs the plan's
steps.

- **Only where permitted.** A delivery whose environment is declared
  `apply listed` is never applied; `apply` on a plan that contains one
  fails before the first step (`30_authority.md`).
- **Only from a known tree.** Desired state computed from a dirty
  tree, or from one relmap cannot read the state of, is refused.
- **Only against the account it was planned for.** Before the first
  `mutate` step of each delivery, the engine observes that delivery
  again. If the observation differs from the one the plan recorded,
  the apply stops: the plan is stale.
- **Only the plan that was read.** The plan file records the digests
  of desired state and of each observation. `apply` recomputes desired
  state and refuses a plan made from another.
- **In order, stopping at the first failure.** No step after a failed
  one runs. Nothing is undone, nothing is retried.
- **No interactive prompt.** Consent is the verb, the plan file and
  the environment's declared permission, together.

## Failure, resume, rollback

Three of the first draft's open questions close here. **Ruled.**

- **Partial failure.** An apply that stops leaves the account
  somewhere between two states. The next `plan` observes it and plans
  the remainder. For that to work an observation distinguishes what
  is staged from what is live, so an upload that succeeded is not
  repeated, and `prepare` steps are idempotent or observable. There
  is no resume command and no journal replay.
- **Rollback.** Declared state moves only forward: a version is never
  reused and a lower one is never released. Taking a release out of
  service is a **withdrawal**, a reviewed edit to its release record.
  Desired state then names the newest release not withdrawn, the
  plan's outcome is `withdraw`, and the kind's steps for that outcome
  run. Migrations are never unapplied: a `withdraw` plan has no
  `before_code` steps, and an expectation over applied migrations
  accepts those of withdrawn versions. The fix that follows is a new,
  higher release.
- **Ordering conflicts.** Desired state's order is the only order.
  The account never reorders a plan. A binding observed in the
  account that the map does not declare is a readiness finding.

## Concurrency

Two operators applying at once are caught by the re-observation
before each delivery's first `mutate` step: the second sees an
account the plan did not record and stops. The engine takes no lock
of its own beyond what a step declares with relmap's existing claims.

## The journal

An apply is a run, and a run already keeps its evidence outside the
repository: `run.json`, the selection, a journal and per-task
records. An apply's journal adds, per step: the operator, the digests
of desired state and the plan, the delivery, the redacted command,
the exit, and the digests of the observations before and after.

The journal is evidence, not state: nothing reads it to decide
anything. It is not committed. Whether a step also stamps the plan's
digest onto what it deploys, so the platform itself points back at
the evidence, is `90_open-questions.md`, question 5.

## Performance

- Desired state is computed once per invocation from one loaded
  session (`74_debt.md`, item 1), not by four subprocesses that each
  re-read the map and the changelog.
- A kind may declare its observation per delivery or once per
  environment. A listing that covers every delivery of a kind is one
  command, not one per delivery; one listing per resource kind, never
  one per binding.
- Observing commands run side by side under the run half's existing
  slots and claims.
- Application is sequential by design; the time it takes is the
  platform's.

## Exit codes

relmap's own: 0 nothing to do or all done; 1 findings (drift, a
failed gate, a failed step); 2 usage or declarations that do not
read; 3 an incomplete run (a tool unavailable, a credential missing,
an interrupt).
