# Deployments

A deployment is one artifact delivered to one environment of one
deployment target: the id `<artifact>@<target>/<env>` that
`export --target delivery` already gives it. relmap judges which
published release each deployment should run, asks the deployment what
is live, and deploys through a `kind=deploy` action the map declares.
It never names a cloud product in its code: the deploy actions are
library data.

## Deployment targets and environments

```kdl
repo tern {
    target ghcr kind=oci-registry registry="ghcr.io" repository="tern-dev/api"
    target github-release kind=github-release repo="tern-dev/tern"

    target api-run kind=deployment {
        deploy terraform.tofu-deploy
        setting stack "infra/api"
        env staging name="tern-api-staging" channel=stable
        env production name="tern-api" channel=stable {
            promote from=staging soak="30m"
            setting min-instances "2"
            drift report
        }
    }
    target api-worker kind=cloudflare-worker {
        env staging name="tern-api-staging" channel=stable
        env production name="tern-api" channel=stable route="api.tern.dev/*" {
            promote from=staging approval=none soak="10m"
        }
    }

    artifact api-image component="services/api" kind=oci-image {
        name "api-{version}.oci.tar"
        to ghcr
        to api-run
    }
    artifact api-bundle component="services/api" kind=worker-bundle {
        name "api-bundle-{version}.js"
        to github-release
        to api-worker
    }
}
```

| Node                                               | On          | Meaning                                                                                                                                                                                           |
| -------------------------------------------------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kind=deployment`                                  | target      | a generic deployment target; `deploy` is required                                                                                                                                                 |
| `kind=cloudflare-worker`                           | target      | a preset of the same shape whose `deploy` defaults to `cloudflare.worker-deploy`                                                                                                                  |
| `deploy NS.ACTION`                                 | target      | the `kind=deploy` action that probes and applies each environment                                                                                                                                 |
| `setting NAME "VALUE"`                             | target, env | a free string setting, the env's over the target's; `{deploy.setting.NAME}` in the action, and in both files a task receives. `route=` and `main=` of a `cloudflare-worker` env are settings too  |
| `env NAME name= channel=`                          | target      | an environment, bound to one channel; `name` is the deployment's name in the cloud. Environments of one name across targets are one GitHub environment                                            |
| `promote from=ENV soak="DUR" approval=environment` | env         | the env deploys a build only once the same target's `ENV` holds it live for `soak` (default none); `approval` is `environment` (the GitHub environment's protection rules, the default) or `none` |
| `drift report` or `drift reconcile`                | env         | what a drift the probe reports does: the deployment is `blocked` (`report`, the default) or the live build is applied again (`reconcile`)                                                         |

`{branch-slug}` in an env's `name` and a `destroy` form are reserved
for preview environments and the removal of a deployment; neither is
run yet.

One deployment target takes one artifact: a service with an image and
static assets is two targets, ordered by the artifacts' `from` and
build edges.

`vet map` refuses or warns:

| Code          | Level   | Condition                                                                                                                                                                                            |
| ------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-MAP016 | error   | `env`, `setting` or `deploy` on a kind that deploys nothing; `route` or `main` on an env of any kind but `cloudflare-worker`                                                                         |
| RELMAP-MAP017 | error   | a `deployment` target without `deploy`; `deploy` naming no action or one not `kind=deploy`; `promote from` naming no env of the target or itself; promotions in a cycle; two artifacts on one target |
| RELMAP-MAP018 | error   | an `oci-image` delivered to a deployment target and to no `oci-registry` target                                                                                                                      |
| RELMAP-MAP019 | warning | `promote from` an env on another channel of an artifact that embeds its version: the builds never equal                                                                                              |
| RELMAP-MAP020 | warning | a file artifact delivered to a deployment target and to no `github-release` or `object-store` target: `deploy apply` needs `--files`                                                                 |
| RELMAP-MAP021 | warning | a preset target whose default deploy action no imported library declares                                                                                                                             |

## Deploy actions

A deploy action is an ordinary action of `kind=deploy`, always
`on repo`: its tool, `needs-tool`, `secret`, `env`, `cwd`, `timeout`,
`grace`, `exclusive` and `network` apply, and `configure` overrides
them. Only `relmap deploy` runs it, once per deployment and form;
`relmap run` refuses it (`RELMAP-REQ035`).

| Form    | Required | Runs                                                                                                                                      |
| ------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `probe` | yes      | read-only: prints what is live (below)                                                                                                    |
| `apply` | yes      | deploys the target version; with a `plan` form it applies `$RELMAP_DEPLOY_PLAN`                                                           |
| `plan`  | no       | writes a plan to `$RELMAP_DEPLOY_PLAN` for `apply` to apply; `deploy probe --prepare` runs it ahead, `deploy apply` when none is prepared |
| `drift` | no       | `deploy probe --drift`: exit `ok` is no drift, `findings` a drift                                                                         |

A task of a deploy form receives, after relmap removes the caller's
`RELMAP_*` (a `RELMAP_*` the action's `env` declares is set):

| Variable                                                   | Value                                                                                            |
| ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| `RELMAP_DEPLOY_FORM`                                       | `probe`, `plan`, `apply` or `drift`                                                              |
| `RELMAP_DEPLOY_FILE`                                       | the input document, `relmap.deploy-input/1.0`                                                    |
| `RELMAP_DEPLOY_VARS`                                       | the vars file, `{"relmap": {...}}`, usable as `-var-file` or a Helm values file                  |
| `RELMAP_DEPLOY_PLAN`                                       | the plan file `plan` writes and `apply` applies; unset when the action has no `plan` form        |
| `RELMAP_DEPLOY_ID`, `_ENV`, `_NAME`                        | the deployment's id, its environment and its name in the cloud                                   |
| `RELMAP_DEPLOY_VERSION`, `_BUILD`, `_BUILD_COMMIT`, `_TAG` | the target version, its build identity, the tag's commit and the tag; for `drift`, the live ones |
| `RELMAP_DEPLOY_IMAGE`                                      | `REGISTRY/REPOSITORY@sha256:...` of an `oci-image`, else empty                                   |
| `RELMAP_DEPLOY_PREVIOUS_VERSION`, `_PREVIOUS_BUILD`        | what the probe saw live; empty when nothing is, and on `probe`                                   |

The same facts are placeholders in the forms, `env`, `exclusive` and
`cwd`: `{deploy.id}`, `{deploy.env}`, `{deploy.deployment}`,
`{deploy.line}`, `{deploy.channel}`, `{deploy.version}`,
`{deploy.build}`, `{deploy.build-commit}`, `{deploy.tag}`,
`{deploy.image}`, `{deploy.previous-version}`,
`{deploy.setting.NAME}`, `{deploy.file.NAME}` (the local path under
`--files`, else the file's first source URL), `{deploy.input}`,
`{deploy.vars}` and `{deploy.plan}`. None is a secret; outside a
deploy action each is `RELMAP-RUN003`. The two files lie in a private
directory removed when the form ends.

The vars file is the input document flattened to strings and string
maps, so one HCL type covers every deployment:

```hcl
variable "relmap" {
  type = object({ id = string, environment = string, deployment = string,
    line = string, channel = string, version = string, build = string,
    build_commit = string, tag = string, direction = string,
    previous_version = string, previous_build = string, image = string,
    files = map(string), settings = map(string) })
}
```

## The probe

A probe answers with one `relmap.deploy-live/1.0` document:

| Field              | Meaning                                                                                      |
| ------------------ | -------------------------------------------------------------------------------------------- |
| `state`            | `live`, `absent` (nothing deployed yet) or `unknown` (the probe cannot say; why in `detail`) |
| `version`, `build` | with `live`: what the deployment was stamped with; required                                  |
| `since`            | with `live`: RFC 3339 time the build went live, or null                                      |
| `drift`            | set by relmap when a `drift` form ran                                                        |
| `detail`           | free text                                                                                    |

- Without `parse`, stdout is the document.
- With `parse NS.P` of a `json` parser holding a `live` node, the
  answer is read from the tool's own JSON: `live "PATH"
[absent-when-missing=#true] { state "PATH" { map RAW live }; version
"PATH"; build "PATH"; since "PATH"; detail "PATH" }`. Without field
  sources the value at `PATH` is the document. Paths are keys joined by dots, as a json parser takes them; a field reads one value, so `[*]` takes the first element, `[key]` the first whose key is truthy and `[key=value]` the first whose key equals the value; a time may end in `Z`, `+HH:MM` or `+HHMM`.
- `outcome absent exit=N match=REGEX stream=stderr` turns a tool's
  "not found" into `absent`.
- A probe that exits with neither `ok` nor an outcome, prints nothing
  readable, or answers `live` without a version and build is
  `RELMAP-DEP001`: the run exits 3. `unknown` is an answer: the
  deployment is an `error`.

A deploy must leave the stamp its probe reads: labels, tags, an
environment variable, a version message or a `terraform_data` output.
The libraries' deploy actions are listed in `reference/run_libraries.md`.

An OpenTofu or Terraform stack stamps what it deployed this way:

```hcl
resource "terraform_data" "relmap" {
  triggers_replace = [var.relmap.build]
  input            = { version = var.relmap.version, build = var.relmap.build, since = plantimestamp() }
  lifecycle { ignore_changes = [input] }
}
output "relmap" {
  value = merge({ schema = "relmap.deploy-live/1.0", state = "live" }, terraform_data.relmap.output)
}
```

## What is deployed

For each deployment, relmap takes the releases of its line on its
channel that are sealed and not yanked, highest first. A release is
published when the remote's tag of it is annotated, carries its
version file's identity and names its release commit, as `decide`
judges; a tag that exists and fails is an `error`. The target version
is the highest published one (or `--to`); a higher one not published
yet is `pending`. The tag must list the sha256 of each of the
artifact's files and, for an `oci-image`, the image's manifest digest
(`oci sha256:... FILE`), else the deployment is an `error`,
`tag-incomplete` (`RELMAP-DEP005`). Deploys converge on the newest
release; versions in between are not deployed.

What is live is then compared with the target:

| Live                                                    | Outcome                                                           |
| ------------------------------------------------------- | ----------------------------------------------------------------- |
| `absent`                                                | `deploy`, `forward`                                               |
| the target build, no drift                              | `live`                                                            |
| the target build, drifted                               | `drift reconcile`: `deploy`, `reconcile`; else `blocked`, `drift` |
| an older release's build                                | `deploy`, `forward`                                               |
| a newer release's build, that release yanked, or `--to` | `deploy`, `back`                                                  |
| a newer release's build otherwise                       | `blocked`, `live-ahead` (`RELMAP-DEP002`)                         |
| a build no release of the line has                      | `blocked`, `live-unknown` (`RELMAP-DEP003`), unless `--to`        |

A `deploy` then waits, in order, for what it follows in its
environment (`after`: the deliveries the delivery export orders it
after, live or deploying first in the same apply), for its promotion
(the same target's source environment live with the same build, by
its probe or a result document of the run) and for the soak (the
source's `since` plus `soak`; `since: null` with a soak is `blocked`,
`since-unknown`). A roll back, a reconcile and `--to` wait for no
promotion. Approval is not relmap's: the protected environment's job
is where a person says yes.

Rolling back is a yank (`reference/release_records.md`): the next run
sees the yanked release live and deploys the release below it.
`deploy plan --to VERSION --env E` rolls one environment and records
nothing.

The commands and the documents they print are in the usage profile's
`reference/verbs.md` and `reference/exports.md`.
