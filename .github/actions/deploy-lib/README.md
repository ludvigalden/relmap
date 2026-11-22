# deploy-lib

What the deploy actions ship beside themselves: a template deploy
workflow, the deployment contract their tests replay, and an
end-to-end run against the real relmap. It is no action. The shell
the actions share is [`../release-lib/deploy.sh`](../release-lib/README.md).

| Path                       | What it is                                                                                       |
| -------------------------- | ------------------------------------------------------------------------------------------------ |
| `examples/deploy.yml`      | the template workflow a repository copies to `.github/workflows/deploy.yml`                      |
| `contract/`                | relmap's `tests/fixtures/contract/deploy/*.json`, the documents `relmap deploy` prints and reads |
| `e2e.sh`, `e2e/repo/`      | the actions end to end, with the real relmap and a fake cloud that is a directory                |
| `e2e-tofu.sh`, `e2e/tofu/` | the first three steps of it with real OpenTofu, on request                                       |

## The workflow

`relmap deploy` decides, per deployment (one artifact to one
environment of one deployment target), whether to deploy the newest
published release of its line, and the actions run it in jobs that
each hold only the identity they need:

| Job      | Action                        | Identity                                | What it does                                                              |
| -------- | ----------------------------- | --------------------------------------- | ------------------------------------------------------------------------- |
| `plan`   | deploy-plan, `stage: desired` | none                                    | the environments to probe                                                 |
| `probe`  | deploy-probe, per environment | `<env>-observe`: read-only              | what is live; the saved plan of what is not, shown in the summary         |
| `decide` | deploy-plan, `stage: decide`  | none                                    | the plan judged by the probes: what to apply, what waits, what is blocked |
| `apply`  | deploy-apply, per environment | `<env>`: protected, the deploy identity | the approval and sources held, then `relmap deploy apply`                 |
| `report` |                               |                                         | fails the run on a blocked or error deployment, or a failed job           |

A blocked production fails the run only after staging has deployed.

| Event                                     | What runs                                                                                                                     |
| ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| the gate's `workflow_call`, after publish | every environment whose target changed: the first at once, protected ones after their reviewer                                |
| `schedule` (hourly at :17)                | promotions whose soak elapsed, and `--drift` probes: drift is `blocked` (the run fails) unless the env says `drift reconcile` |
| `workflow_dispatch`                       | `environment` alone re-plans it; with `to`, break-glass to a published version; `drift` checks drift now                      |

## Approval

An environment with `promote from=...` has `approval=environment` by
default: GitHub Environment protection approves the deploy. The
approval is bound to the credential: the environment's secrets and its
OIDC subject (`repo:OWNER/REPO:environment:production`) exist only
inside an approved job, so no workflow edit on a branch deploys
without the reviewer, when the environment's deployment branches are
limited to `main`. relmap cannot see GitHub's approvals, so
deploy-apply fails closed when the map asks for this and the GitHub
environment has neither required reviewers nor a wait timer, or does
not exist. `promote ... approval=none` with a `soak` promotes by
itself. The first environment (no `promote`) deploys on merge: merging
the release record approved the release.

## The GitHub environments and cloud identities

Per relmap environment `E`, two GitHub environments:

- `E`: protected, with required reviewers and deployment branches
  `main`; its variables name the deploy identity;
- `E-observe`: unprotected; its variables name a read-only identity,
  which the probe job's plan form also uses (state read and provider
  reads).

Cloud login is the caller's, through each cloud's own OIDC action; the
deploy actions never take a cloud credential. The template shows
three, each run when its variable is set:

| Cloud | Login action (template)                                                          | Deploy identity trusts                                                      | Observe identity trusts                 |
| ----- | -------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | --------------------------------------- |
| AWS   | `aws-actions/configure-aws-credentials@v4`: `role-to-assume`, `aws-region`       | `token.actions.githubusercontent.com:sub` = `repo:OWNER/REPO:environment:E` | `...:environment:E-observe`             |
| GCP   | `google-github-actions/auth@v2`: `workload_identity_provider`, `service_account` | attribute condition `assertion.environment == 'E'`                          | `assertion.environment == 'E-observe'`  |
| Azure | `azure/login@v2` (federated): `client-id`, `tenant-id`, `subscription-id`        | subject `repo:OWNER/REPO:environment:E`                                     | `repo:OWNER/REPO:environment:E-observe` |

A called workflow's token also carries `job_workflow_ref`; pinning it
in the trust condition keeps another workflow of the repository from
assuming the deploy role. relmap withholds the credentials these
actions leave in the environment (`AWS_*`, `GOOGLE_*`, `CLOUDSDK_*`,
`ARM_*`, `ACTIONS_ID_TOKEN_REQUEST_*`) from every task whose action
does not declare them; the libraries' deploy actions declare them.

The job needs `id-token: write` for the OIDC token, and the apply job
`actions: read` beside `contents: read` for the environment lookup.

## Saved plans and public repositories

By default the probe job saves each deployment's plan (`split`) and the
apply job applies exactly that file, so the reviewer approves what the
summary showed. Terraform plan files can hold sensitive values in
clear and Actions artifacts are readable by anyone who can read the
repository: the template keeps them one day (`retention-days: 1`). A
public repository sets `split: "false"` on deploy-probe and
deploy-apply: the plan is made and applied in the protected job, and
the reviewer reads the observe job's summary.

## Concurrency

The `apply` jobs of an environment share the group `deploy-<env>` with
`cancel-in-progress: false`: one deploy of an environment at a time,
and a newer pending job replaces an older pending one. The `probe` jobs
take no group: they are read-only, and a production waiting for its
reviewer must not hold up staging's next probe. relmap's freshness
check (`RELMAP-DEP006`, live changed since the plan) and the tool's
stale-plan refusal make an overlap fail rather than deploy wrongly.

## What is read, not observed

The template and the actions rely on four GitHub behaviours known only
from GitHub's documentation, to confirm in a sandbox repository before
relying on them:

1. a job waiting for an environment's approval counts as pending in its
   concurrency group, so a newer run's job replaces it;
2. `actions/download-artifact` with a `pattern` that matches nothing
   fails rather than succeeds empty (deploy-plan's decide stage refuses
   an empty directory either way);
3. the token permission `GET /repos/{repo}/environments/{name}` needs in
   a private repository (the template grants `actions: read`;
   deploy-apply fails when the call is refused);
4. an environment referenced only from a job's `environment:` is
   created with no protection (deploy-apply fails closed on an absent
   or unprotected one).

The shape of that endpoint's answer (`protection_rules` items of type
`required_reviewers` with `reviewers`, `wait_timer` with `wait_timer`,
and `branch_policy`) is taken from GitHub's REST documentation, and
the fake `gh` serves it so. The OIDC login inputs above are the ones
actionlint's bundled metadata of those actions accepts; the trust
conditions are the clouds' documented forms, not tried here. None of
these can make a wrong deploy: each failure is a failed job.

## The contract

`contract/` holds relmap's `tests/fixtures/contract/deploy/*.json`, the
documents relmap's own fixture cases produce: the plan
(`relmap.deploy-plan/1.0`), the two environments' probe documents
(`relmap.deploy-probe/1.0`), a staging result
(`relmap.deploy-result/1.0`), the three probe answers
(`relmap.deploy-live/1.0`), and a deploy task's input and vars files.
`plan.json` is laid out as prettier lays out JSON; `jq -S .` of each
file is relmap's bytes, which is how the fake `relmap` prints them. When
relmap's contract changes, copy the files again; a reader of another
schema revision refuses it.

## End to end

`e2e.sh` needs a relmap with the deploy verb, named by `RELMAP_BIN`, and
fails when it has none. It builds a scratch repository from
`e2e/repo/` (one line, `api`, of one component, its bundle released to
GitHub and deployed to `staging` and `production` of a fake cloud whose
state is a directory), commits two releases, tags them in a bare origin
in release-mint's grammar, serves GitHub with the fake `gh` (a reviewer
on `production`), and drives deploy-plan, deploy-probe and deploy-apply
as the template runs them, one run per step:

1. the first deploy: staging gets 0.2.0, the newest release; production
   waits for staging;
2. ten minutes on: production waits for its 30-minute soak;
3. past the soak: production deploys, its reviewer's environment
   checked;
4. a re-run: nothing applies, no apply form runs, both environments
   verify complete;
5. 0.2.0 yanked: both roll back to 0.1.0, staging first.

```sh
RELMAP_BIN="$(command -v relmap)" .github/actions/deploy-lib/e2e.sh
RELMAP_E2E_TOFU=1 RELMAP_BIN="$(command -v relmap)" .github/actions/deploy-lib/e2e-tofu.sh
```

`e2e-tofu.sh` repeats steps 1 to 3 with real OpenTofu from relmap's
tool store, the `local` backend, and the `terraform_data` stack of
`e2e/tofu/infra/stack`, which downloads no provider; it fetches
OpenTofu itself, so it runs only with `RELMAP_E2E_TOFU=1`. The gate's
`deploy-e2e` job runs `e2e.sh` with the relmap of the tree.

The api's `package.json` and code are written by e2e.sh rather than kept
in `e2e/repo/`, so that the relmap repository's own map sees no node
package there, and the stack is `main.tf.json` for the same reason.
