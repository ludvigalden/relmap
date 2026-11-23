# deploy-lib

What the deploy actions ship beside themselves: a template deploy
workflow, the deployment contract their tests replay, and an
end-to-end run against the real relmap. It is no action. The shell
the actions share is [`../release-lib/deploy.sh`](../release-lib/README.md).

| Path                       | What it is                                                                                |
| -------------------------- | ----------------------------------------------------------------------------------------- |
| `examples/deploy.yml`      | the template workflow a repository copies to `.github/workflows/deploy.yml`               |
| `contract/`, `test.sh`     | a copy of relmap's `tests/fixtures/contract/deploy/*.json`, and the test holding it there |
| `e2e.sh`, `e2e/repo/`      | the actions end to end, with the real relmap and a fake cloud that is a directory         |
| `e2e-tofu.sh`, `e2e/tofu/` | the first three steps of it with real OpenTofu, on request                                |

## The workflow

`relmap deploy` decides, per deployment (one artifact to one
environment of one deployment target), whether to deploy the newest
published release of its line, and the actions run it in jobs that
each hold only the identity they need:

| Job      | Action                        | Identity                                | What it does                                                             |
| -------- | ----------------------------- | --------------------------------------- | ------------------------------------------------------------------------ |
| `plan`   | deploy-plan, `stage: desired` | none                                    | the environments to probe                                                |
| `probe`  | deploy-probe, per environment | `<env>-observe`: read-only              | what is live; the saved plan of what is not, its text in the summary     |
| `decide` | deploy-plan, `stage: decide`  | none                                    | the plan judged by the probes that ran: what to apply, waits, is blocked |
| `apply`  | deploy-apply, per environment | `<env>`: protected, the deploy identity | the approval and sources held, then `relmap deploy apply`                |
| `report` |                               |                                         | fails the run on a blocked or error deployment, or a failed job          |

A blocked production fails the run only after staging has deployed,
and so does a production whose probe failed: the decide job runs after
every probe job, plans the environments whose probe documents are there
(deploy-plan's `environments` input), leaves out the others and every
environment that follows one of them, and the report job fails the run.

| Event                                     | What runs                                                                                                                                                                                                                                             |
| ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| the gate's `workflow_call`, after publish | every environment whose target changed: the first at once, protected ones after their reviewer                                                                                                                                                        |
| `schedule` (hourly at :17)                | promotions whose soak elapsed, and `--drift` probes: drift is `blocked` (the run fails) unless the env says `drift reconcile`; see Concurrency for a reviewer slower than the interval                                                                |
| `workflow_dispatch`                       | `environment` alone re-plans it, its promotion sources probed (observe only, `mode: verify`) so a promotion can clear; with `to`, break-glass to a published version, the probe of that environment saving the plan of `to`; `drift` checks drift now |

## Approval

An environment with `promote from=...` has `approval=environment` by
default: a required reviewer of the GitHub environment approves the
deploy. The
approval is bound to the credential: the environment's secrets and its
OIDC subject (`repo:OWNER/REPO:environment:production`, or its
immutable form below) exist only
inside an approved job, so no workflow edit on a branch deploys
without the reviewer, when the environment's deployment branches are
limited to `main`. relmap cannot see GitHub's approvals, so
deploy-apply fails closed when the map asks for this and the GitHub
environment requires no reviewer, or does not exist. A wait timer
alone delays the deploy and approves nothing, so it does not count.
`promote ... approval=none` with a `soak` promotes by itself. The first
environment (no `promote`) deploys on merge: merging the release record
approved the release. An environment without `promote` has
`approval=none` and cannot ask for an approval: a map whose only
environment is production has no approval gate but the merge, and
protecting its GitHub environment holds the job, which deploy-apply
does not check.

## The GitHub environments and cloud identities

Per relmap environment `E`, two GitHub environments:

- `E`: protected, with required reviewers and deployment branches
  `main`; its variables name the deploy identity;
- `E-observe`: unprotected; its variables name a read-only identity,
  which the probe job's plan form also uses: state read and provider
  reads, and write access to the state lock (`tofu plan` and
  `terraform plan` take it: the backend's lock object, or the DynamoDB
  lock table), or the probe job's plans fail.

Cloud login is the caller's, through each cloud's own OIDC action; the
deploy actions never take a cloud credential. The template shows
three, each run when its variable is set:

| Cloud | Login action (template)                                                          | Deploy identity trusts                                                      | Observe identity trusts                 |
| ----- | -------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | --------------------------------------- |
| AWS   | `aws-actions/configure-aws-credentials@v4`: `role-to-assume`, `aws-region`       | `token.actions.githubusercontent.com:sub` = `repo:OWNER/REPO:environment:E` | `...:environment:E-observe`             |
| GCP   | `google-github-actions/auth@v2`: `workload_identity_provider`, `service_account` | attribute condition `assertion.environment == 'E'`                          | `assertion.environment == 'E-observe'`  |
| Azure | `azure/login@v2` (federated): `client-id`, `tenant-id`, `subscription-id`        | subject `repo:OWNER/REPO:environment:E`                                     | `repo:OWNER/REPO:environment:E-observe` |

The subjects above are GitHub's default form. A repository can instead
get immutable subjects, which add the owner's and repository's IDs:
`repo:OWNER@OWNER_ID/REPO@REPO_ID:environment:E`. The token's `sub`
claim (or the repository's OIDC customization) says which one it
gets. Trust both forms wherever a subject is matched (AWS: both values
in the condition; Azure: a federated credential for each), so a switch
between them does not lock the deploy out; GCP's condition reads the
`environment` claim, which both forms share.

A called workflow's token also carries `job_workflow_ref`; pinning it
in the trust condition keeps another workflow of the repository from
assuming the deploy role. relmap withholds the credentials these
actions leave in the environment (`AWS_*`, `GOOGLE_*`, `CLOUDSDK_*`,
`ARM_*`, `AZURE_*`, `ACTIONS_ID_TOKEN_REQUEST_*`) from every task whose
action does not declare them. The terraform library's deploy actions
declare all of them; the cloud library's each declare their own
cloud's; `kubernetes.helm-deploy` declares all of them and
`KUBECONFIG`, for the clusters' exec plugins; a map adds others with
`configure`.

The job needs `id-token: write` for the OIDC token, and the apply job
`actions: read` beside `contents: read` for the environment lookup.

## Saved plans and public repositories

By default the probe job saves each deployment's plan (`split`) and the
apply job applies exactly that file, so the reviewer approves what the
summary showed. Terraform plan files can hold sensitive values in
clear and Actions artifacts are readable by anyone who can read the
repository: the template keeps them one day (`retention-days: 1`). The
plan's text (the plan form's stdout, which relmap masks as it masks
stderr) is shown in the probe job's summary, fenced so that no line of
it is read as markdown and cut at 64 KiB a plan, whole in the job's
log, and removed before the upload: the artifact holds the plan files
and the probe document only. A public repository sets `split: "false"`
on deploy-probe and deploy-apply: the plan is made and applied in the
protected job, and the reviewer sees what is live and the target
version in the observe job's summary, not the plan.

## Concurrency

The `apply` jobs of an environment share the group `deploy-<env>` with
`cancel-in-progress: false`: one deploy of an environment at a time,
and a newer pending job replaces an older pending one. The `probe` jobs
take no group: they are read-only, and a production waiting for its
reviewer must not hold up staging's next probe. relmap's freshness
check (`RELMAP-DEP006`, live changed since the plan) and the tool's
stale-plan refusal make an overlap fail rather than deploy wrongly.

An approval can wait for hours, and the branch can move meanwhile: a
yank of the release the job would deploy merges, and the run of the
newer commit judges production `live` (it still runs the release
before the yanked one, now the target) and has no apply job to replace the
pending one. So `relmap deploy apply` applies a plan only while its
`head` is still the tip of its branch on the remote (`RELMAP-DEP020`
otherwise): a pending job approved after anything landed applies
nothing, says so, and the run of the newer commit is the one that
deploys. A deliberate re-run of an older run sets deploy-apply's
`allow-behind: true`, which passes `--allow-behind`.

The hourly schedule and a slow reviewer: each run's apply job of a
protected environment either replaces the pending one (item 1 below)
or, if GitHub queues rather than replaces, waits behind it, and a
request no one answers fails its run when GitHub's wait for an
approval runs out. Neither deploys wrongly, but a reviewer who answers
the request of an hour ago may find it replaced; for protected
environments with slow reviewers, choose a longer cron (every few
hours, or daily) and dispatch the workflow when a promotion is due.

## What is read, not observed

The template and the actions rely on five GitHub behaviours. Item 2 was
observed in a sandbox repository; the others are known only from
GitHub's documentation, to confirm in one before relying on them:

1. a job waiting for an environment's approval counts as pending in its
   concurrency group, so a newer run's job replaces it;
2. `actions/download-artifact@v4` with a `pattern` that matches nothing
   succeeds and downloads nothing, so every action that reads a download
   refuses an empty directory: deploy-plan's decide stage, deploy-apply's
   `evidence` and `files`, and the release actions' `files`;
3. the token permission `GET /repos/{repo}/environments/{name}` needs in
   a private repository (the template grants `actions: read`;
   deploy-apply fails when the call is refused);
4. an environment referenced only from a job's `environment:` is
   created with no protection (deploy-apply fails closed on an absent
   or unprotected one);
5. a job whose `needs` failed is skipped unless its `if` holds
   `always()` (the decide and apply jobs do, so a failed probe of one
   environment does not stop the others).

The shape of that endpoint's answer (`protection_rules` items of type
`required_reviewers` with `reviewers`, `wait_timer` with `wait_timer`,
and `branch_policy`) is taken from GitHub's REST documentation, and
the fake `gh` serves it so. The OIDC login inputs above are the ones
actionlint's bundled metadata of those actions accepts; the trust
conditions are the clouds' documented forms, not tried here. None of
these can make a wrong deploy: each failure is a failed job.

## The contract

`contract/` holds a copy of every JSON document of relmap's
`tests/fixtures/contract/deploy`, the documents relmap's own fixture
cases produce: the plan (`relmap.deploy-plan`), the two environments'
probe documents (`relmap.deploy-probe`), a staging result
(`relmap.deploy-result`), the three probe answers (`relmap.deploy-live`),
and a deploy task's input and vars files. The text files beside them
there (the tag message and grammar, the prepared layout) describe the
contract and are not copied. `plan.json` is laid out as prettier lays
out JSON; `jq -S .` of each file is relmap's bytes, which is how the
fake `relmap` prints them. `test.sh` holds the copy to relmap's: every
document copied, each equal under `jq -S .`, nothing else in the copy;
the gate's `actions` job runs it with the actions' tests. When relmap's
contract changes, copy the files again; a reader of another schema
revision refuses it.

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
3. past the soak, a dispatch of production alone: staging, the source
   it promotes from, is probed observe only (`mode: verify`, no plan
   saved) and read with `apply: false`, and production deploys, its
   reviewer's environment checked;
4. a re-run: nothing applies, no apply form runs, both environments
   verify complete;
5. 0.2.0 yanked: staging rolls back to 0.1.0; a commit lands on
   `main` before production's apply, which refuses the plan of the
   older head and applies nothing;
6. the run of the newer head: production rolls back to 0.1.0.

Step 1 also checks that no saved plan's text is left in the probe
job's directory, and step 2 runs the drift form.

```sh
RELMAP_BIN="$(command -v relmap)" .github/actions/deploy-lib/e2e.sh
RELMAP_E2E_TOFU=1 RELMAP_BIN="$(command -v relmap)" .github/actions/deploy-lib/e2e-tofu.sh
```

`e2e-tofu.sh` repeats steps 1 to 3 with real OpenTofu from relmap's
tool store, the `local` backend, and the `terraform_data` stack of
`e2e/tofu/infra/stack`, which downloads no provider; it fetches
OpenTofu itself, so it runs only with `RELMAP_E2E_TOFU=1`. There, step
1 checks that the stack's `since` is the time of the apply, not of the
plan the probe job saved (the stack stamps `timestamp()`, not
`plantimestamp()`), and step 2 that the drift form, a plan of what is
live, finds nothing. The gate's
`deploy-e2e` job runs `e2e.sh` with the relmap of the tree.

The api's `package.json` and code are written by e2e.sh rather than kept
in `e2e/repo/`, so that the relmap repository's own map sees no node
package there, and the stack is `main.tf.json` for the same reason.
