# deploy-plan

A composite action that asks `relmap deploy plan` what a branch's
releases mean for its deployment environments, and turns the plan into
the outputs a deploy workflow's matrices read. It fetches the remote's
tags and runs relmap; it never probes a cloud itself and never
deploys. relmap must be on `PATH` (the setup-relmap action) and the
checkout must hold the history (`fetch-depth: 0`).

A deploy workflow runs it twice, as two stages of one run (see the
template in [`../deploy-lib`](../deploy-lib/README.md)):

```yaml
# The first job: which environments to probe.
- id: desired
  uses: ludvigalden/relmap/.github/actions/deploy-plan@main
  with:
    stage: desired

# After the probe jobs: what to apply.
- id: decide
  uses: ludvigalden/relmap/.github/actions/deploy-plan@main
  with:
    stage: decide
    live: ${{ runner.temp }}/live
```

| Stage     | relmap runs                                | What it is for                                                               |
| --------- | ------------------------------------------ | ---------------------------------------------------------------------------- |
| `desired` | `deploy plan --branch B --no-probe --json` | the environments the branch deploys to, for the probe matrix; nothing judged |
| `decide`  | `deploy plan --branch B --live DIR --json` | the plan judged by the probe jobs' `live-*.json`, for the apply matrix       |

At the decide stage, `environments` (the desired stage's output) names
the environments whose probe documents are due. One without its
document under `live` (its probe job failed) is left out, with every
environment that follows it (`after`, transitively); the others are
planned with `--env`, each left out named in a warning and in
`unprobed-environments`. A failed production probe so never stops
staging; the workflow's `report` job fails the run on the failed job.
Without `environments`, relmap needs every environment's document.

With `environment` (a dispatch of one environment), relmap plans that
one and still reads the environments it promotes from, transitively,
listing them with `apply: false`: the desired stage's `environments`
holds them marked `source: true`, for the probe matrix to observe
(deploy-probe with `mode: verify`), and the decide stage needs their
documents under `live` too (relmap exits 3 without one; break-glass
with `to` reads none).

## Blocked items do not fail the step

relmap exits 1 when a deployment is `blocked` (live ahead of the
target, a build it does not know, drift under `drift report`) or an
`error` (a probe that cannot say, a tag that moved). That is still a
plan: the step writes its outputs, warns once per such item and
succeeds, so the environments that can deploy do, and the workflow's
`report` job fails the run on `blocked`. A blocked production never
holds staging back.

The step fails, with one error and relmap's stderr shown, when relmap
writes no plan: a refused `to` (`RELMAP-DEP008`, exit 1), arguments it
refuses (exit 2), or a plan it cannot make (exit 3: the map or
changelog does not load, tags unreadable, a probe document missing or
made at another commit). It also fails on a document whose `schema` is
not `relmap.deploy-plan/1.0`, the contract this action reads, a newer
minor revision included: use the action from the same revision as the
relmap that plans.

## Break-glass

`environment` with `to` (the decide stage only) rolls that one
environment to a published version, forward or back, for this run.
Nothing durable is written, and the job summary says so: the next push
or scheduled run plans the newest published release again. To keep an
environment off a release, yank the release in its release record.

## Inputs and outputs

| Input               | Default                           | What it does                                                          |
| ------------------- | --------------------------------- | --------------------------------------------------------------------- |
| `stage`             |                                   | `desired` or `decide`                                                 |
| `live`              |                                   | `decide`: the directory holding the probe jobs' `live-*.json`         |
| `environments`      |                                   | `decide`: the desired stage's `environments`; plan those probed       |
| `branch`            | `github.ref_name`                 | the branch whose channels may deploy                                  |
| `environment`       |                                   | plan only this environment                                            |
| `to`                |                                   | with `environment`, at `decide`: the published version to roll to     |
| `with`              |                                   | at `decide`: optional follow-up actions to run, one a line (`--with`) |
| `now`               |                                   | the time to judge soaks at (RFC 3339), for tests                      |
| `remote`            | `origin`                          | the remote whose tags relmap reads                                    |
| `out`               | `$RUNNER_TEMP/relmap-deploy-plan` | where `plan.json` is written                                          |
| `working-directory` | `.`                               | the repository root holding `map/`                                    |

| Output                  | What it holds                                                                                                        |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `plan`                  | the path of `plan.json` (`relmap.deploy-plan/1.0`), byte for byte relmap's                                           |
| `head`                  | the commit planned at; the probe and apply jobs check it out                                                         |
| `environments`          | a JSON array of the environments in plan order, each `{"name", "observe", "apply", "approval", "after", "source"}`   |
| `count`                 | how many `environments` holds                                                                                        |
| `apply-environments`    | `decide`: the environments with an item to deploy, or one that can clear in this run (relmap's `apply`), in order    |
| `apply-count`           | how many `apply-environments` holds                                                                                  |
| `waiting`               | a JSON array of the waiting deployments, `{"id", "reason", "until"}` (`until` with a soak only)                      |
| `blocked`               | a JSON array of the blocked and error deployments, `{"id", "state", "reason", "code"}`; the run fails when not empty |
| `unprobed-environments` | `decide` with `environments`: a JSON array of the environments left out for want of a probe document                 |

`observe` is `<name>-observe`: the unprotected GitHub environment that
holds the read-only identity the probe job runs under, beside the
protected `<name>` that holds the deploy identity (the owner's
default; see [`../deploy-lib`](../deploy-lib/README.md)). The
environments are in the plan's order, which relmap makes topological
over `promote` edges: staging before production. `source` is true for
an environment the plan reads only for the promotions it sources (none
of its deployments in `order`): probed, never applied.

The job summary tables every deployment: its state and direction, the
target version, what is live, and why it waits or is blocked.

## Testing

`test.sh` runs the script against the fake `relmap` and `git` of
[`../release-lib/fakes`](../release-lib/README.md), with no network;
the fake relmap replays the contract in
[`../deploy-lib/contract`](../deploy-lib/contract): the desired stage
(`--no-probe`, the environments with their observe names); the decide
stage (the plan byte for byte, staging to apply, the waiting items with
the soak's `until`, the summary); break-glass with `--env` and `--to`;
`environment` at the desired stage (its promotion source output with
`source: true`) and at decide (both documents read; without the
source's, exit 3); blocked and error items, each with its code (exit 1:
outputs, warnings, the step passes); a
refused `--to`; relmap unable to decide (exit 3); documents of the
schemas `relmap.deploy-plan/2.0`, `relmap.deploy-plan/1.x` and
`relmap.deploy-probe/1.0` (refused) and `relmap.deploy-plan/1.1` (read);
`environments` with one probe document missing (it and the one after
it left out, warned), with only the last missing, with every one there
(no `--env`), with none there, that is no JSON array, and at the
desired stage; and, refused before relmap runs, an unknown stage, `to`
without `environment` or at `desired`, `decide` without probe
documents, and tags that cannot be fetched.

```sh
.github/actions/deploy-plan/test.sh
```
