# deploy-probe

A composite action that asks `relmap deploy probe` what is live in one
deployment environment, read-only, in a job that runs under the
environment's read-only identity. It writes relmap's document as
`live-<environment>.json` for the decide job and, with `split` (the
default), the saved plan of each deployment that is not live at its
target build under `prepared/<id>/` beside it, for the protected apply
job to apply as it is. relmap must be on `PATH` and the checkout must
be the plan's `head` with its history.

```yaml
- uses: ludvigalden/relmap/.github/actions/deploy-probe@main
  with:
    environment: ${{ matrix.environment.name }}
    out: ${{ runner.temp }}/deploy
- uses: actions/upload-artifact@v7
  with:
    name: deploy-live-${{ matrix.environment.name }}
    path: ${{ runner.temp }}/deploy
    retention-days: 1
```

relmap runs `deploy probe --env E --branch B --prepare OUT/prepared
--json`, which runs each deployment's `probe` form and, for one whose
live build is not its target's, its `plan` form into `prepared/<id>/`
(`plan` and `prepared.json`, the version and build planned). The step
checks that every saved plan relmap reports is there: a missing one
would otherwise fail only after a reviewer approved the apply job.

## The job summary

The summary tables each deployment (what is live and since when, the
target version, the saved plan) and shows, in collapsed blocks, the
text of each saved plan (the plan form's stdout, the tool's account of
what applying it changes, which relmap keeps as `prepared/<id>/plan.txt`)
and what relmap printed on stderr while probing, so a reviewer reads
what is about to be applied before approving the protected job. relmap
redacts the secrets it hands a task from both. Each block is fenced by
more backticks than any run in the text, so no line of a tool's output
ends it and is read as markdown, and is cut at 64 KiB (a step's
summary holds 1 MiB), saying so. The whole text goes to the job's log,
in a group, and `plan.txt` is then removed: the directory the job
uploads holds the plans and the probe document, not their text.

With `to` (break-glass, as on deploy-plan), the plans saved are those
of that version: the template passes it to the probe of the
environment it rolls, and to no other.

## Split, or plan where it is applied

A saved plan can hold the stack's values in clear, and an Actions
artifact is readable by anyone who can read the repository. In a
private repository the split keeps the plan for one day
(`retention-days: 1` on the upload). A public repository sets
`split: false` here and on deploy-apply: nothing is saved, the
reviewer sees what is live and the target version in this job's
summary, not the plan, and the apply job plans and applies in one.

## Verify

`mode: verify` (a scheduled check) saves no plan and outputs whether
every deployment is live at its target build: `complete`, with
`missing` and, with `drift: true`, `drifted`, as release-verify does
for releases. The step does not fail on them; the decide stage turns
drift into a `blocked` deployment under `drift report`. The template
probes a promotion source of a dispatch limited to one environment
(deploy-plan's `source: true`) this way: its `live-<env>.json` is all
the decide and apply jobs need of it.

## Failures

The step fails with one error, and no outputs, when relmap cannot
probe (exit 3: a probe that printed no readable answer, missing
credentials, an unreachable target): there is no verdict without a
probe. It also fails on arguments relmap refuses (exit 2), on a
document whose `schema` is not `relmap.deploy-probe/1.0` or that
answers for another environment, and when the tags cannot be fetched.

## Inputs and outputs

| Input               | Default                      | What it does                                                    |
| ------------------- | ---------------------------- | --------------------------------------------------------------- |
| `environment`       |                              | the environment to probe                                        |
| `split`             | `true`                       | save the plans for the apply job; `false` saves none            |
| `to`                |                              | break-glass: save the plans of this published version           |
| `drift`             | `false`                      | run each deployment's `drift` form too                          |
| `mode`              | `probe`                      | `verify`: save nothing, output `complete`, `missing`, `drifted` |
| `out`               | `$RUNNER_TEMP/relmap-deploy` | where `live-<environment>.json` and `prepared/` are written     |
| `branch`            | `github.ref_name`            | the branch whose channels may deploy                            |
| `remote`            | `origin`                     | the remote whose tags relmap reads                              |
| `now`               |                              | the time relmap probes at (RFC 3339), for tests                 |
| `working-directory` | `.`                          | the repository root holding `map/`                              |

| Output     | What it holds                                                                                                           |
| ---------- | ----------------------------------------------------------------------------------------------------------------------- |
| `live`     | the path of `live-<environment>.json` (`relmap.deploy-probe/1.0`)                                                       |
| `out`      | the directory to upload as the environment's artifact                                                                   |
| `prepared` | the directory of the saved plans; empty when none were saved                                                            |
| `complete` | `true` when every deployment is live at its target build without drift                                                  |
| `missing`  | a JSON array of the ids not live at their target build                                                                  |
| `drifted`  | a JSON array of the ids whose drift form found drift                                                                    |
| `pending`  | a JSON array of the ids handed their target build and waiting (the probe answered `pending`); each is also in `missing` |

The job's cloud identity is the caller's: the read-only one of the
`<environment>-observe` GitHub environment, through the clouds' own
OIDC login actions (see [`../deploy-lib`](../deploy-lib/README.md)).
The action takes no cloud credential.

## Testing

`test.sh` runs the script against the fake `relmap` and `git` of
[`../release-lib/fakes`](../release-lib/README.md), with no network:
production probed with its plans saved (the document byte for byte,
`prepared/<id>/plan` and `prepared.json`, the summary with the plan
form's output, the text then in the log and out of the directory); a
second probe saving afresh; a plan text holding code fences (fenced by
more backticks) and one longer than the cut (cut, said); `to` passed as
`--to`; staging with `split:
false`, `drift` and `now`; `verify` with everything live and with a
drifted deployment; a promotion source observed in `verify`; relmap unable to probe (exit 3); a document of
schema `relmap.deploy-probe/2.0`; an environment relmap refuses (exit
2); and, before relmap runs, no environment, a `split` that is no
boolean, and tags that cannot be fetched.

```sh
.github/actions/deploy-probe/test.sh
```
