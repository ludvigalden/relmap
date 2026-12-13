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

| Node                                               | On          | Meaning                                                                                                                                                                                                                                                                                               |
| -------------------------------------------------- | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kind=deployment`                                  | target      | a generic deployment target; `deploy` is required                                                                                                                                                                                                                                                     |
| `kind=cloudflare-worker`                           | target      | a preset of the same shape whose `deploy` defaults to `cloudflare.worker-deploy`                                                                                                                                                                                                                      |
| `deploy NS.ACTION`                                 | target      | the `kind=deploy` action that probes and applies each environment                                                                                                                                                                                                                                     |
| `setting NAME "VALUE"`                             | target, env | a free string setting, the env's over the target's; `{deploy.setting.NAME}` in the action, and in both files a task receives. `route=` and `main=` of a `cloudflare-worker` env are settings too (`cloudflare.worker-deploy` passes `route`; it ignores `main`, as the released file is what deploys) |
| `env NAME name= channel=`                          | target      | an environment, bound to one channel; `name` is the deployment's name in the cloud. Environments of one name across targets are one GitHub environment                                                                                                                                                |
| `promote from=ENV soak="DUR" approval=environment` | env         | the env deploys a build only once the same target's `ENV` holds it live for `soak` (default: no soak); `approval` is `environment` (the GitHub environment's required reviewers, the default) or `none`                                                                                               |
| `drift report` or `drift reconcile`                | env         | what a drift the probe reports does: the deployment is `blocked` (`report`, the default) or the live build is applied again (`reconcile`)                                                                                                                                                             |
| `steps newest` or `steps all`                      | env         | which release the env moves to: the newest it may take (`newest`, the default) or each release in turn, the lowest published one above what is live (`all`); see "What is deployed"                                                                                                                   |
| `after NS.ACTION optional=#true`                   | env         | a follow-up `kind=run` action, run once the environment is delivered; `optional` (default `#false`) runs it only when `--with` asks (below)                                                                                                                                                           |

`after NS.ACTION` on an env names a follow-up: a `kind=run` action
the environment runs once it is delivered, in the order written, as
`relmap run NS.ACTION` runs it (its own tool, `secret` and `env`; none
of the deploy action's). Without `optional`, it runs after each apply
of the environment that deployed something; with `optional=#true`,
only when asked, by `deploy plan --with ACTION` (the plan records it)
or `deploy apply --with ACTION`, even when every delivery is already
live. Either runs only once every deployment of the environment is
`deployed` or `live`, and one that fails stops those after it and fails
the apply. The plan lists each follow-up of an environment, and the
apply's result says what became of each (`reference/exports.md`).

```kdl
target api-run kind=deployment {
    deploy terraform.tofu-deploy
    env production name="tern-api" channel=stable {
        after tern.cache-warm
        after tern.import-sync optional=#true
    }
}
```

`{branch-slug}` in an env's `name` and a `destroy` form are reserved
for preview environments and the removal of a deployment; neither is
run yet.

One deployment target takes one artifact: a service with an image and
static assets is two targets, ordered by the artifacts' `from` and
build edges.

`vet map` refuses or warns:

| Code          | Level   | Condition                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-MAP016 | error   | `env`, `setting` or `deploy` on a kind that deploys nothing; `route` or `main` on an env of any kind but `cloudflare-worker`                                                                                                                                                                                                                                                                                                                         |
| RELMAP-MAP017 | error   | a `deployment` target without `deploy`; `deploy` naming no action or one not `kind=deploy`; `promote from` naming no env of the target or itself; promotions in a cycle; two artifacts on one target; an env with `steps all` promoted from one without it; `after` naming no action or one not `kind=run`; an `oci-image` delivered to a deployment target whose `name` does not end `.oci.tar` (the tag lists the image's OCI digest by that file) |
| RELMAP-MAP018 | error   | an `oci-image` delivered to a deployment target and to no `oci-registry` target                                                                                                                                                                                                                                                                                                                                                                      |
| RELMAP-MAP019 | warning | `promote from` an env on another channel of an artifact that embeds its version: the builds never equal                                                                                                                                                                                                                                                                                                                                              |
| RELMAP-MAP020 | warning | a file artifact delivered to a deployment target and to no `github-release` or `object-store` target: `deploy apply` needs `--files`                                                                                                                                                                                                                                                                                                                 |
| RELMAP-MAP021 | warning | a preset target whose default deploy action no imported library declares                                                                                                                                                                                                                                                                                                                                                                             |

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

Each form receives every secret of its action unless it names the ones
it receives: `secrets NAME…` in the form's block, `secrets` alone for
none (`reference/credentials.md`). A probe that only asks what is live
needs no more than the cloud's token, and a secret is resolved only
for a form that receives it. The forms of one `relmap deploy` command
share what their secret sources read: every deployment's probe, plan
and apply read a credential once between them, and the command notes
how many commands its sources ran (`secret_sources` in `--json`).

A task of a deploy form receives, after relmap removes the caller's
`RELMAP_*` (a `RELMAP_*` the action's `env` declares is set):

| Variable                                                   | Value                                                                                                                            |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `RELMAP_DEPLOY_FORM`                                       | `probe`, `plan`, `apply` or `drift`                                                                                              |
| `RELMAP_DEPLOY_FILE`                                       | the input document, `relmap.deploy-input/1.1`                                                                                    |
| `RELMAP_DEPLOY_VARS`                                       | the vars file, `{"relmap": {...}}`, usable as `-var-file` or a Helm values file                                                  |
| `RELMAP_DEPLOY_PLAN`                                       | the plan file `plan` writes and `apply` applies; unset when the action has no `plan` form                                        |
| `RELMAP_DEPLOY_NOTES`, `_NOTES_TEXT`                       | the release notes of the version handed (below), as markdown and as plain text; each file is empty when no version is handed     |
| `RELMAP_DEPLOY_ID`, `_ENV`, `_NAME`                        | the deployment's id, its environment and its name in the cloud                                                                   |
| `RELMAP_DEPLOY_VERSION`, `_BUILD`, `_BUILD_COMMIT`, `_TAG` | the target version, its build identity, the tag's commit and the tag; for `drift`, the live ones                                 |
| `RELMAP_DEPLOY_BUILT`                                      | the release's built digest (`built digest=` of its record); empty when its line declares no fingerprint                          |
| `RELMAP_DEPLOY_IMAGE`                                      | `REGISTRY/REPOSITORY@sha256:...` of an `oci-image`, else empty                                                                   |
| `RELMAP_DEPLOY_PREVIOUS_VERSION`, `_PREVIOUS_BUILD`        | what the probe saw live; empty when nothing is (a pending build is not live), and on `probe`                                     |
| `RELMAP_DEPLOY_SETTING_<NAME>`                             | each setting, its name upper-cased with every character but a letter or digit `_`; unset when the deployment has no such setting |

The same facts are placeholders in the forms, `env`, `exclusive` and
`cwd`: `{deploy.id}`, `{deploy.env}`, `{deploy.deployment}`,
`{deploy.line}`, `{deploy.channel}`, `{deploy.version}`,
`{deploy.build}`, `{deploy.built}`, `{deploy.build-commit}`, `{deploy.tag}`,
`{deploy.image}`, `{deploy.previous-version}`,
`{deploy.setting.NAME}`, `{deploy.file.NAME}` (the local path under
`--files`, else the file's first source URL), `{deploy.input}`,
`{deploy.vars}`, `{deploy.notes}`, `{deploy.notes-text}` and
`{deploy.plan}`. None is a secret; outside a
deploy action each is `RELMAP-RUN003`. The two files and the two
notes files lie in a private directory removed when the form ends.

A `{deploy.setting.NAME}` the deployment does not set does not expand:
the form fails to plan. A setting a library makes optional is read
where an unset one is simply absent: as `${RELMAP_DEPLOY_SETTING_NAME:-default}`
in a `sh` form, as the libraries' deploy actions read theirs, or from `.environment.settings` of
`$RELMAP_DEPLOY_FILE` (`.relmap.settings` of the vars file).

The vars file is the input document flattened to strings and string
maps, so one HCL type covers every deployment:

```hcl
variable "relmap" {
  type = object({ id = string, environment = string, deployment = string,
    line = string, channel = string, version = string, build = string,
    build_commit = string, tag = string, direction = string,
    previous_version = string, previous_build = string, image = string,
    files = map(string), settings = map(string), notes = string })
}
```

## Release notes

Every form is handed the notes of the release its version is, from
the line's release record: what `CHANGELOG.md` renders of the release
in full (`reference/release_records.md`), from the same default
selection, as the branch deployed from reads it, with no component
filter: the summary, the paragraph (or the notes files' paragraphs),
the curated items and the included changes' summaries under their
categories, and the changes' migration notes. A prerelease that the
markdown does not keep carries what it carries less what the kept
releases older than it carry. A drift form is handed the notes of the
release live.

`notes` in the input document holds them as data and rendered:

| Member       | Holds                                                                                                    |
| ------------ | -------------------------------------------------------------------------------------------------------- |
| `summary`    | the release's summary, as written                                                                        |
| `paragraphs` | the paragraphs, as written                                                                               |
| `sections`   | each category with entries, in the configuration's order: `category`, its `label`, and its `items` texts |
| `migrations` | the migration notes of the changes shown                                                                 |
| `markdown`   | the summary, paragraphs, a `## LABEL` list per section and `## Migration`, wrapped as the export wraps   |
| `text`       | the same as plain text: nothing wrapped, `LABEL:` above each list, one `- ITEM` line per entry           |

`notes` is null, the vars file's `notes` (the `text`) empty and both
notes files empty when the form is handed no version, as a probe of a
deployment with nothing published is. Translations and a store's
length limits are the deploy action's to apply.

## The probe

A probe answers with one `relmap.deploy-live/1.1` document (relmap
reads every `relmap.deploy-live/1.x`; `pending` is new in 1.1):

| Field              | Meaning                                                                                                                                                                                         |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `state`            | `live`, `pending` (a build was handed over and waits on something outside the pipeline: a review, an approval, processing), `absent` (nothing deployed yet) or `unknown` (the probe cannot say) |
| `version`, `build` | with `live`: what the deployment was stamped with; with `pending`: what waits; required with both                                                                                               |
| `built`            | optional, with `live`: the built digest the stamp carries (below); null or absent when it carries none                                                                                          |
| `since`            | with `live`: RFC 3339 time the build went live; with `pending`: when it was handed over; or null                                                                                                |
| `drift`            | set by relmap when a `drift` form ran; what a probe answers here is ignored                                                                                                                     |
| `detail`           | free text: why it is `unknown`, what a `pending` build waits for                                                                                                                                |

- Without `parse`, stdout is the document.
- With `parse NS.P` of a `json` parser holding a `live` node, the
  answer is read from the tool's own JSON:

  ```kdl
  parser function-live format=json {
      live "Tags" absent-when-missing=#true absent-when-unstamped=#true {
          state "STATE-PATH" { map "RAW" live }
          version "relmap-version" strip-prefix="v"
          build "relmap-build"
          built "relmap-built"
          since "SINCE-PATH"
          detail "DETAIL-PATH"
      }
  }
  ```

  Without field sources the value at the `live` path is the document.
  Each field reads the value at its path, else its `default`, maps it
  by exact value (`map`; `like` is refused), then strips
  `strip-prefix` and prepends `prefix`, both literal text. `state`
  maps the tool's own words to `live`, `pending`, `absent` or
  `unknown` (`map "WAITING_FOR_REVIEW" pending`); without a `state`
  source the answer is `live`.
  `absent-when-missing=#true`: nothing at the path reads as `absent`.
  `absent-when-unstamped=#true`: with field sources, an answer with
  neither a version nor a build (a resource that exists and no deploy
  has stamped yet) reads as `absent`, so the first deploy can update
  it.

- Paths are keys joined by dots, as a json parser takes them; a field
  reads one value, so `[*]` takes the first element, `[key]` the first
  whose key is truthy and `[key=value]` the first whose key equals the
  value. A time may end in `Z`, `+HH:MM` or `+HHMM`.
- `outcome absent exit=N match=REGEX stream=stderr` turns a tool's
  "not found" into `absent`.
- A probe that exits with neither `ok` nor an outcome, prints nothing
  readable, answers `live` or `pending` without a version and build,
  or a `since` that is no RFC 3339 time, is `RELMAP-DEP001`: the run
  exits 3. `unknown` is an answer: the deployment is an `error`,
  `probe-unknown` (`RELMAP-DEP014`). `pending` is an answer too, and
  no error (below).
- What a form prints is masked (every secret value the task knew)
  before relmap keeps or shows any of it: a probe's `detail`, a
  prepared plan's `plan.txt`, and stderr.

A deploy must leave the stamp its probe reads: labels, tags, an
environment variable, a version message or a `terraform_data` output.
The libraries' deploy actions are listed in `reference/run_libraries.md`.

### The built digest

A line that declares a `fingerprint` (`reference/release_lines.md`)
keeps the digest it printed in each release record (`built digest=`).
relmap hands it to every form of a deployment of that release: as
`RELMAP_DEPLOY_BUILT`, `{deploy.built}` and `built` of the input
document (the vars file is unchanged, so its HCL type still covers every
deployment). A deploy action that stamps it (as one more label, tag or
output beside the version and build) lets the probe answer it as
`built`, and a `built` field source of a json `live` node reads it from
the tool's own JSON.

A live answer whose `built` equals the target release's `built digest`
runs that release's code, so the deployment is `live` even where its
`build` is another identity, as when a release was written for a
change that left the artifact as it was. The plan's `from` and `live`
show what the stamp says; nothing is applied. Without a digest on
either side (a line with no fingerprint, a release written before one,
a stamp that carries none) the build identity alone decides, as before.
Only a `live` answer is judged by its digest, never a `pending` one,
and a digest never makes a deployment `drift`, `live-ahead` or known:
the table below applies to builds as before. A promotion counts a
source environment that runs the release by its digest as holding it.

An OpenTofu or Terraform stack stamps what it deployed this way:

```hcl
resource "terraform_data" "relmap" {
  triggers_replace = [var.relmap.build]
  input            = { version = var.relmap.version, build = var.relmap.build, since = timestamp() }
  lifecycle { ignore_changes = [input] }
}
output "relmap" {
  value = merge({ schema = "relmap.deploy-live/1.0", state = "live" }, terraform_data.relmap.output)
}
```

`timestamp()` is the time of the apply, unknown until then, so `since`
is when the build went live: a plan saved in the probe job and applied
after an approval would otherwise (`plantimestamp()`) stamp the time it
was planned and shorten the next environment's soak by the wait.
`ignore_changes` keeps the stamp until the build changes.

## What is deployed

For each deployment, relmap takes the releases of its line on its
channel that are sealed and not yanked, highest first. A release is
published when the remote's tag of it is annotated, carries its
version file's identity and names its release commit, as `decide`
judges; a tag that exists and fails is an `error`: `tag-not-annotated`
(`RELMAP-TAG002`), `tag-moved` (`RELMAP-DEP017`),
`published-version-changed` (`RELMAP-DEP018`), or
`release-commit-unknown` (`RELMAP-DEP019`, no commit of HEAD's history
holds the release record, as in a shallow checkout: run
`git fetch --unshallow`). Every release of the line yanked is
`blocked`, `no-release` (`RELMAP-DEP016`): nothing is left to run.

Releases go out in order. Order means never backwards (only a yank or
`--to` moves a deployment back) and never past a release above what is
live that is not published yet or whose tag fails: such a release is
`pending` (not published) or the deployment's `error` (a failed tag),
and the deployment stays where it is however many releases above it are
published. Within that, an environment's `steps` says where it moves:

- `steps newest`, the default, converges: the target is the highest
  published release, so the releases in between are never deployed.
  An environment three releases behind takes the third at once. The
  consequence for migrations: `before_code` is handed for the target
  version only, so a stack whose migrations must run version by
  version skips those of the releases in between; give it
  `steps all`.
- `steps all` takes each release in turn: the target is the lowest
  published release above what is live, one per apply, and the next
  run takes the next. An environment with `steps all` that promotes
  from another needs `steps all` there too (`RELMAP-MAP017`); its
  promotion of a release holds while the source runs it or has moved
  past it to a later release that is not yanked (the source stepped
  through it; its soak is not measured then).
- With nothing live (`absent`) there is no order to keep: both take
  the highest published release.
- A `pending` build stands where it would stand live: the order is
  kept from its release. With `steps all`, a published release pending
  stays the target until it goes live; with `steps newest`, a newer
  published release is the target and replaces it.

The target is that release, or `--to`. The tag must list the sha256 of
each of the artifact's files and, for an `oci-image`, the OCI digest of
the image's own file (`oci sha256:... FILE.oci.tar`; another file's
digest never stands in), else the deployment is an `error`,
`tag-incomplete` (`RELMAP-DEP005`).

An image whose release was tagged before the `oci` block existed can
never be deployed by that tag (`tag-incomplete`), and tags are never
rewritten. The way out is a new patch release of the line: its tag
lists the digest, and the deployment takes it (forward, or as the
release below a yanked one).

What is live is then compared with the target:

| Live                                                    | Outcome                                                           |
| ------------------------------------------------------- | ----------------------------------------------------------------- |
| `absent`                                                | `deploy`, `forward`                                               |
| the target build, no drift                              | `live`                                                            |
| the target build, `pending`                             | `waiting`, `probe-pending`: nothing is applied again              |
| the target build, drifted                               | `drift reconcile`: `deploy`, `reconcile`; else `blocked`, `drift` |
| an older release's build                                | `deploy`, `forward`                                               |
| a newer release's build, that release yanked, or `--to` | `deploy`, `back`                                                  |
| a newer release's build otherwise                       | `blocked`, `live-ahead` (`RELMAP-DEP002`)                         |
| a build no release of the line has                      | `blocked`, `live-unknown` (`RELMAP-DEP003`), unless `--to`        |

A build `pending` that is not the target is compared as a live one
is: an older release's is replaced (`deploy`, `forward`; the input
document's `pending` says what is replaced), a yanked one's rolled
back, a newer one's `live-ahead`, an unknown one's `live-unknown`.
`probe-pending` is no finding: `deploy plan` and `deploy apply` exit 0
on it, `deploy probe --prepare` prepares no plan for it, and
`deploy apply` reports it `pending` (`reference/verbs.md`).
A `deploy` then waits, in order, for what it follows in its
environment (`after`: the deliveries the delivery export orders it
after, live or deploying first in the same apply), for its promotion
(the same target's source environment live with the same build, by
its probe or a result document of the run) and for the soak (the
source's `since` plus `soak`; `since: null` with a soak is `blocked`,
`since-unknown`, `RELMAP-DEP015`). A source that holds the build
`pending` does not hold it live: the promotion waits, and the soak
starts from the `since` of the live answer once it goes live, never
from when the build was handed over. A deployment pending waits for
what follows it (`after`) in the same way. A roll back, a reconcile and `--to`
wait for no promotion. `deploy plan --env E` still reads every
environment E is promoted from, transitively, and lists them in the
plan with `apply: false`. Approval is not relmap's: the protected
environment's job is where a person (a required reviewer) says yes;
`deploy apply` holds what it deploys to the plan that person saw (the
plan's version, at the commit its branch is at).

Rolling back is a yank (`reference/release_records.md`): the next run
sees the yanked release live and deploys the release below it.
`deploy plan --to VERSION --env E` rolls one environment and records
nothing.

The commands and the documents they print are in the usage profile's
`reference/verbs.md` and `reference/exports.md`.
