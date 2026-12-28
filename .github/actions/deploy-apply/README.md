# deploy-apply

A composite action that applies one environment of a deploy plan with
`relmap deploy apply`, in the protected job that holds the
environment's deploy identity. relmap must be on `PATH` and the
checkout must be the plan's `head` with its history.

```yaml
- uses: ludvigalden/relmap/.github/actions/deploy-apply@main
  id: apply
  with:
    plan: ${{ runner.temp }}/plan/plan.json
    environment: ${{ matrix.environment.name }}
    prepared: ${{ runner.temp }}/evidence/prepared
    evidence: ${{ runner.temp }}/evidence
```

## Before relmap runs

relmap judges a deployment from git and the cloud; three things are
held first, and any that fails stops the step with one error, nothing
applied and relmap not called:

1. **The commit.** The plan's `head` must be the checkout's `HEAD`: the
   forms run in the tree that was planned. (relmap refuses it too,
   `RELMAP-DEP009`; the step says which commit to check out.)
2. **The approval.** Where the plan gives the environment
   `approval: environment` (a `promote` with the default approval), the
   GitHub environment of that name must require a reviewer
   (`GET repos/{repo}/environments/{name}`, the name URL-encoded: a
   `required_reviewers` rule with at least one reviewer). A wait timer
   delays a deploy and approves nothing, and a branch policy alone
   approves nothing either. An environment GitHub does not have fails
   too: a job that names one creates it, with no protection. A lookup
   that fails fails the step: approval is never assumed.
   `approval: none` (the first environment, or `promote ...
approval=none`) is not looked up.
3. **The sources.** Each deployment of the environment that the plan
   has `deploy` or `waiting` must find its artifact where its release
   put it, at the digest its tag lists: an `oci-registry` source's
   version tag must be the image's manifest digest (`crane digest`), a
   `github-release` source a published release's asset of the file's
   sha256, an `object-store` source an object whose `sha256` metadata
   is one of the artifact's files'. Every mismatch is named in the one
   error; a registry, GitHub or store that cannot be asked fails the
   step.

## relmap deploy apply

Then `relmap deploy apply --plan FILE --env E --prepared DIR --evidence
DIR... --json` holds the plan to its branch, re-probes the environment,
re-judges with the evidence (the other environments' probe and result
documents of this run, for promotion), and applies only what it judges
`deploy`, from the saved plans. It writes `result-<environment>.json`.

**The branch's tip** is relmap's check, the one place it is made: the
plan's `head` must still be the tip of the plan's `branch` on its
`remote` (`git ls-remote`, nothing fetched). A protected job can wait
hours for its reviewer; a yank, a release or any merge that lands
meanwhile is planned by the run of the newer commit, so relmap refuses
the older plan (`RELMAP-DEP020`, exit 1) and nothing is applied:
approving it applies nothing. A remote without the branch, or one that
cannot be read, exits 3. `allow-behind: true` passes `--allow-behind`
and applies an older plan deliberately (a re-run of an older run).

relmap deploys a deployment only at the plan's `version` and `build`:
a release minted between the plan and the approval makes another
target, which it refuses (`RELMAP-DEP013`, `target-changed`), so what
deploys is what the reviewer and the source check saw.

relmap keeps what each form printed, secrets masked, in its store, and
the result names the files (`log` of each task). A hosted runner's
store ends with the job, so the step also prints what the plan and
apply forms printed, a group of the log each (relmap itself shows it of
one that fails). Masked are the secrets the map declares and those
GitHub knows; anything else a form prints, a sensitive output of the
stack included, is in the log for whoever can read it.

| relmap exits | The step                                                                                                                                                                                    |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0            | succeeds: every item `deployed`, `live` or `waiting`                                                                                                                                        |
| 1            | fails, after its outputs: an item refused (changed since the plan, a file or prepared plan that is not its build) or not live after apply; or, with no result, a plan its branch moved past |
| 3            | fails, after its outputs when relmap wrote a result: a form failed, a probe failed, credentials are missing                                                                                 |
| 2            | fails: arguments relmap refuses                                                                                                                                                             |

A re-run of the workflow is the answer to a failure: it probes again,
applies only what is not live, and a saved plan a failure made stale is
refused by the tool. A result whose `schema` is not
`relmap.deploy-result/1.0` fails the step.

## Split

With `split: true` (the default) `prepared` is required, and relmap
applies the plans the probe job saved: if the directory is not there
(the probe saved none) it is passed empty, and relmap refuses any
deployment whose plan it expected. With `split: false`, as on
deploy-probe, no saved plan is used and each deployment is planned and
applied here.

An `evidence` or `files` directory that holds no file fails the step
before relmap runs: `actions/download-artifact` succeeds with nothing
when its pattern matches no artifact, and an empty download is that,
not evidence.

## Inputs and outputs

| Input               | Default                            | What it does                                                              |
| ------------------- | ---------------------------------- | ------------------------------------------------------------------------- |
| `plan`              |                                    | the decide job's `plan.json`                                              |
| `environment`       |                                    | the environment to apply; the job's GitHub environment                    |
| `prepared`          |                                    | where the probe job's `prepared/` was downloaded; required with split     |
| `evidence`          |                                    | directories, one a line, of this run's other probe and result documents   |
| `files`             |                                    | a directory of the artifacts' files, for a deploy that reads them locally |
| `split`             | `true`                             | apply the saved plans; `false` plans here                                 |
| `repository`        | `github.repository`                | the repository whose environment holds the approval                       |
| `token`             | `github.token`                     | reads the environment and the releases                                    |
| `remote`            | `origin`                           | the remote whose tags are fetched before relmap runs                      |
| `allow-behind`      | `false`                            | `true` passes `--allow-behind`: a plan whose head is no longer its tip    |
| `out`               | `$RUNNER_TEMP/relmap-deploy-apply` | where `result-<environment>.json` is written                              |
| `now`               |                                    | the time relmap judges soaks at (RFC 3339), for tests                     |
| `working-directory` | `.`                                | the repository root holding `map/`                                        |

| Output     | What it holds                                                           |
| ---------- | ----------------------------------------------------------------------- |
| `result`   | the path of `result-<environment>.json`; empty when relmap wrote none   |
| `deployed` | a JSON array of the ids this run deployed                               |
| `complete` | `true` when every deployment of the environment is `deployed` or `live` |

The token reads the environment's protection rules and the releases.
The template's apply job grants `contents: read` and `actions: read`;
which permission GitHub requires for the environments endpoint in a
private repository is one of the behaviours to confirm in a sandbox
(see [`../deploy-lib`](../deploy-lib/README.md)), and a token that may
not read it fails the step. The registry and store reads use the job's
own logins (crane's docker config, the clouds' CLIs), as release-verify
does; the action takes no cloud credential.

## Testing

`test.sh` runs the script against the fakes of
[`../release-lib/fakes`](../release-lib/README.md), with no network:
staging applied (relmap's arguments, the result byte for byte, the
outputs, no environment lookup for `approval: none`, the image checked
and nothing after relmap) and applied again; production with a required
reviewer, and with reviewers and a wait timer; production's GitHub
environment absent, without rules, with a branch policy only, with no
reviewers, with a zero wait timer and with a wait timer alone, and
GitHub failing to answer (all refused, relmap not called); an
environment name with a space and a slash, looked up encoded; an image
the registry lacks, holds at another digest, or cannot be asked about;
a release asset of another digest; a draft release beside a wrong image
(both named in one error); an object of the right and of another
digest; a source of a kind it cannot check; relmap refusing an item
(exit 1), a form failing (exit 3) with and without a result, and a
result of another schema; a checkout at another commit; a branch that
moved on after the plan (relmap refuses it, `RELMAP-DEP020`, and the
error names `allow-behind`), the same applied with `allow-behind: true`
(`--allow-behind`, no remote asked), a remote without the branch and
one that cannot be asked (exit 3), and an `allow-behind` that is no
boolean; a target other than the plan's (`RELMAP-DEP013`); a plan of another schema, an environment the plan lacks, no
plan file and a missing evidence directory; and split without
`prepared`, with no saved plan, and `split: false`.

```sh
.github/actions/deploy-apply/test.sh
```
