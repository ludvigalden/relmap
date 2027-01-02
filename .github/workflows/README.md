# relmap's workflows

- `ci.yml` is relmap's own gate: it builds this tree's relmap once,
  checks and runs the fixture suite in shards, on pushes to main and by
  hand for a branch (`gh workflow run gate --ref BRANCH`); pull
  requests start no run, and a newer push to main cancels an older
  run.
- `release.yml` releases relmap itself once the gate has passed on
  main; it is never cancelled.
- `relmap.yml` is the reusable workflow any repository with a `map/`
  calls: it runs the checks and tests that repository's map declares,
  and on its default branch publishes what `relmap decide` releases.
  The rest of this page is about it.
- `main-build.yml` is a second reusable workflow, for a tool whose
  sessions follow its default branch: it builds each merge once and
  publishes the build on a rolling prerelease
  ([main-build](../actions/main-build/README.md)).
  `main-build-self.yml` calls it for relmap itself.

## The caller file

GitHub runs no workflow a repository does not hold, so a repository
holds one file that calls `relmap.yml`: a copy of
[`.github/caller/relmap.yml`](../caller/relmap.yml) as
`.github/workflows/relmap.yml`, taken as it is. relmap's usage context
(`reference/github_workflows.md` in its running package) says what a
repository sets up first and how to choose its triggers:

```yaml
name: relmap

on:
  push:
    branches: [main]
  workflow_dispatch:

concurrency:
  group: ${{ github.workflow }}-${{ github.ref }}
  cancel-in-progress: false

permissions: {}

jobs:
  relmap:
    uses: ludvigalden/relmap/.github/workflows/relmap.yml@v0
    permissions:
      contents: write
      actions: write
      packages: write
      id-token: write
    secrets: inherit
    with:
      app-id: ${{ vars.RELMAP_APP_ID }}
```

Every other input is an override, listed commented out in the file with
its default. Without any, `relmap check` and `relmap test` run what the
map declares, and releases go out when the map says what to build
(below). A repository whose default branch is not `main` names its own
under `push`. Pull requests start no run unless the repository adds
`pull_request:` to `on`: each run bills minutes, and a run by hand
(`gh workflow run relmap --ref BRANCH`) checks a branch when it is
wanted.

## What runs when

| Event                           | Jobs                                                                                                                        |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| pull request                    | `check`: `relmap check` (from the pull request's base) and `relmap test`; caches restored, none saved                       |
|                                 | then `macos`, where `check` planned a task bound to macOS (see [The platform job](#the-platform-job))                       |
| push to another branch it names | `check` and `macos`, saving the caches                                                                                      |
| push to the default branch      | `check` and `macos`, then `plan`; with releases planned: `build`, `sign`, `publish`, then `npm`, `oci`, `store`, `homebrew` |
|                                 | `verify` beside them, whenever a line has a current release                                                                 |

- **check** sets up relmap (setup-relmap, with its caches), runs
  `relmap install` (the map's install actions, such as `pnpm install`,
  where their probes say they are needed), then `relmap check` and
  `relmap test`, each with `check-args` and
  `test-args`. A map that declares no test makes `relmap test` withhold
  its verdict; the job says so in a notice and passes instead. Before
  them it plans what a macOS host would run of the same change, which
  decides whether `macos` starts, and its own runs leave the actions
  bound to macOS to that job.
- **macos** runs, on `macos-runs-on`, the checks and tests bound to
  macOS (`platform macos` on an action), once `check` passed and only
  when it planned some ([The platform job](#the-platform-job)).
- **plan** runs [release-plan](../actions/release-plan/README.md) once
  `check` and `macos` passed (or were turned off or not needed), then
  [release-targets](../actions/release-targets/README.md) over what it
  planned, which says what needs building and which publishers run.
- **build** runs `release-build` for each planned release that ships
  files, from its build commit, once per runner (below).
- **sign**, only where `sign-environment` is named: signs each release's
  files ([release-sign](../actions/release-sign/README.md)) in that
  environment, before anything publishes them. See
  [Signed releases](#signed-releases).
- **publish**, one release after another in decide's order: stages the
  GitHub draft where a github-release target receives files, mints the
  release's annotated tag ([release-mint](../actions/release-mint/README.md)),
  then publishes the draft. A release of no files (source tags) gets its
  tag alone.
- **npm**, **oci**, **store** and **homebrew** run each planned release
  through [release-npm](../actions/release-npm/README.md),
  [release-oci](../actions/release-oci/README.md),
  [release-object-store](../actions/release-object-store/README.md) and
  [release-homebrew](../actions/release-homebrew/README.md), each only
  when the plan has a target of its kind receiving files; homebrew runs
  after the GitHub release is published, which its formula downloads.
- **verify** probes each line's current release with
  [release-verify](../actions/release-verify/README.md) and fails the
  run when one is incomplete: re-run the failed jobs of the run that
  minted its tag. Every step can run again.

## Inputs

| Input                            | Default                              | What it does                                                                                                                                                            |
| -------------------------------- | ------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `app-id`                         | `vars.RELMAP_APP_ID`                 | the relmap App's ID; the caller file passes `vars.RELMAP_APP_ID`                                                                                                        |
| `checks`                         | `true`                               | run `relmap check`                                                                                                                                                      |
| `tests`                          | `true`                               | run `relmap test`                                                                                                                                                       |
| `install`                        | `true`                               | run `relmap install` first: the install actions the map declares, where needed                                                                                          |
| `releases`                       | `auto`                               | `auto`, `true` or `false`; see [Releases](#releases)                                                                                                                    |
| `release`                        | `false`                              | on a run by hand on the default branch, plan and publish what decide plans there; the caller passes its input                                                           |
| `sha`                            |                                      | on that run with `release`, the commit it vouches for instead of its own: a full commit id on the default branch's first-parent history; ignored otherwise              |
| `version`                        |                                      | install this relmap release, `X.Y.Z`, instead of the relmap of the commit `uses:` names                                                                                 |
| `relmap-ref`                     |                                      | build relmap from this branch, tag or commit instead                                                                                                                    |
| `check-args`                     |                                      | more arguments for `relmap check`, split on white space                                                                                                                 |
| `test-args`                      |                                      | more arguments for `relmap test`, split on white space                                                                                                                  |
| `runs-on`                        | `runner-label`, else `ubuntu-latest` | every job's runner but `macos`: a label, or a JSON array of labels                                                                                                      |
| `runner-label`                   |                                      | the caller's RUNNER_LABEL variable: every Linux job's runner where `runs-on` is empty; a Ubicloud label also replaces GitHub's Ubuntu labels of `release-build-runs-on` |
| `macos-runs-on`                  |                                      | the `macos` job's runner, a label or a JSON array of labels; empty, no `macos` job                                                                                      |
| `macos`                          | `auto`                               | `auto`, `always` or `never`; see [The platform job](#the-platform-job)                                                                                                  |
| `working-directory`              | `.`                                  | the directory holding `map/`, from the checkout's root                                                                                                                  |
| `release-build`                  |                                      | the `relmap run` action, `NS.NAME`, that writes a release's files; see [Releases](#releases)                                                                            |
| `release-build-runs-on`          | `[runs-on]`                          | a JSON array of the runners `release-build` runs on, once each per release                                                                                              |
| `sign-environment`               |                                      | an environment of the caller's holding `RELMAP_SIGNING_KEY`: sign each release's files; see [Signed releases](#signed-releases)                                         |
| `homebrew-template`              |                                      | the formula template, from `working-directory`, for homebrew-tap targets                                                                                                |
| `npm-registry`                   | `https://registry.npmjs.org`         | the registry release-npm publishes to                                                                                                                                   |
| `oci-username`                   |                                      | the user for OCI registries other than ghcr.io, ECR, Artifact Registry and ACR; its password is `OCI_PASSWORD`                                                          |
| `aws-role`, `aws-region`         | , `us-east-1`                        | the AWS OIDC login, for `s3://` stores and ECR                                                                                                                          |
| `gcp-workload-identity-provider` |                                      | the Google Cloud OIDC login, with `gcp-service-account`, for `gs://` stores and Artifact Registry                                                                       |
| `azure-client-id`                |                                      | the Azure OIDC login, with `azure-tenant-id` and `azure-subscription-id`, for blob stores and ACR                                                                       |

Which checks and tests run is the map's to say: `relmap check` runs what
the map declares and enables. The inputs only turn the jobs off, add
arguments, and give the release jobs what no map can hold: a runner,
credentials, a template.

## The platform job

An action a map binds to a platform (`platform macos`) runs only on a
host of it: on Linux its tasks skip as `other-platform`, a skip that
withholds the verdict. Such actions get a job of their own, `macos`,
on a runner the repository names, and the Linux job's verdict is its
own: its runs pass `--allow-skip other-platform` and leave those tasks
to `macos`. macOS is the one platform with a job today.

`check` plans, before its own runs, what a macOS host would run of the
same change: `relmap plan check --platform macos --json` (from the
pull request's base, with `check-args`, as its `relmap check` is
scoped) and `relmap plan test --platform macos --json` (with
`test-args`). A plan for another platform resolves no tool, so this
costs the Linux job a few seconds. Only the actions bound to macOS
count; one bound to no platform runs on Linux and is not repeated.

| `macos`  | With `macos-runs-on`                                          | Without                                                     |
| -------- | ------------------------------------------------------------- | ----------------------------------------------------------- |
| `auto`   | `macos` starts when the change plans a task bound to macOS    | no job; a change that plans one withholds `check`'s verdict |
| `always` | `macos` starts on every run that has `check`                  | `check` fails: always needs a runner                        |
| `never`  | no job; a change that plans one passes `check` with a warning | the same                                                    |

`macos` starts after `check` passed, so a change that fails on Linux
spends no Mac minutes. It sets up relmap as `check` does (setup-relmap
installs the release's macOS archive, or builds relmap from source for
a commit that is no release), runs `relmap install` where `install` is
on, then `relmap check --platform macos` and
`relmap test --platform macos` with the same arguments, each only where
the Mac's own plan has a task for it. Those run the actions bound to
macOS alone; an action bound to Linux alone skips there as
`other-platform`, allowed, since `check` ran it. The run fails when
either job fails, and `plan`, and so every release job, waits for
`macos` where it runs and goes on where it was skipped. A branch
protection rule that requires `check` should require `macos` too: a
skipped job counts as passed.

**What it costs.** GitHub bills a macOS runner by the minute, rounded
up per job, at about ten times a Linux runner's rate against a private
repository's included minutes (public repositories' standard runners
are free), and the job pays for its own checkout, relmap set-up and
`relmap install` before it checks anything. That is why `auto` starts
it only on a change that plans a task for it, and why a repository
with no action bound to macOS never starts it. A self-hosted Mac costs
no Actions minutes: give its labels, as a JSON array such as
`'["self-hosted", "macOS", "ARM64"]'`. A release whose files a Mac must
build is `release-build-runs-on`'s, not this job's.

```yaml
with:
  macos-runs-on: macos-15
  # macos: auto
```

## Tokens

| Token                | Used for                                                             | Order                                                                                                                                  |
| -------------------- | -------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| relmap's own         | reading `ludvigalden/relmap` while it is private                     | in the jobs that publish or verify, the App's (`owner: ludvigalden`, `repositories: relmap`); then `RELMAP_READ_TOKEN`, `github.token` |
| the release token    | the draft, the tag and the GitHub release                            | the App's (Contents and Workflows write), `RELMAP_RELEASE_TOKEN`, `github.token`                                                       |
| the tap token        | the Homebrew formulas                                                | the App's (owner and repositories of the taps), `RELMAP_TAP_TOKEN`                                                                     |
| the workflow's own   | the caller's checkout, decide's run query, reading tags, ghcr.io     | `github.token`                                                                                                                         |
| the dependency token | git and cargo fetching the private repositories the build depends on | `RELMAP_DEPENDENCY_TOKEN` (Contents read on those repositories, nothing else)                                                          |

The jobs that run the repository's own code (check, macos, plan and
build) get no token but those that read: `RELMAP_READ_TOKEN`,
`RELMAP_DEPENDENCY_TOKEN` and the workflow's own, read-only there. The
jobs that publish run none of that code. `test.sh` beside this file
reads every workflow here and fails where a job names another secret or
writes with the workflow's token without being listed as publishing,
and where a listed one checks the repository out without need, takes
an action of its own or runs a build.

Each job that publishes or verifies mints its App tokens itself, with
`actions/create-github-app-token@v3`, asking only for what the job
uses, whenever `app-id` (or the variable `RELMAP_APP_ID`) is set; the
key is the Actions secret `RELMAP_APP_KEY`, the organization's or the
repository's. For that, the App must be
installed on the repository, on `ludvigalden/relmap`, and on any
Homebrew tap. Where it is not installed on relmap, minting relmap's
token fails in a step that does not fail the job, which then reads
relmap with `RELMAP_READ_TOKEN` or the workflow's own token (enough
once relmap is public). The
publish job tells the release steps which token they got
(`RELMAP_RELEASE_TOKEN_SOURCE`), so a refused ref names it.

A called workflow sees the caller's configuration variables, not those
of relmap's repository, and the caller's secrets only as passed:
`secrets: inherit` passes them all, which GitHub documents for a
caller in the same organization or enterprise as the workflow. Any
other caller passes each secret by name
(`secrets: { RELMAP_APP_KEY: ... }`); the workflow declares every one
it reads, none required.

While `ludvigalden/relmap` is private, its Actions settings must also
allow the callers' repositories to use its workflows and actions
(_Settings → Actions → General → Access_).

## Permissions

A called workflow's token can only keep or lose permissions, never
gain them: its jobs get no more than the calling job grants, and a job
that asks for more than that is refused when the run starts, whether
or not it would have run. So the caller grants what the jobs ask for,
together, and each job asks for its own part:

| Job          | Asks for                                                                         |
| ------------ | -------------------------------------------------------------------------------- |
| check, macos | `contents: read`                                                                 |
| build        | `contents: read`                                                                 |
| plan         | `contents: read`, `actions: read` (whether a commit's run passed)                |
| publish      | `contents: write` (the workflow's own token, when no other is set up)            |
| npm, store   | `contents: read`, `id-token: write` (provenance, the clouds' OIDC)               |
| oci          | `contents: read`, `packages: write` (ghcr.io), `id-token: write`                 |
| homebrew     | `contents: read`                                                                 |
| verify       | `contents: read`, `packages: read`, `id-token: write`                            |
| cleanup      | none of its own: the caller's; `actions: write` deletes the files' cache entries |

The release files travel from build to publish, npm, oci and store as
cache entries of the run, one a build runner (eight runners at most),
each file with its SHA-256, which every job that restores them checks.
The cache is each repository's own free allowance (10 GB on GitHub,
30 GB in Ubicloud's cache on its runners), where artifacts would count
against the account's Actions storage. All of a release's build jobs
and the jobs that restore their files must use one cache, so a private
repository builds on Ubicloud alone, not on GitHub's macOS runners
beside it. Once those jobs have succeeded or had nothing to do, cleanup
deletes the entries from GitHub's cache; a run that failed keeps them,
so re-running its failed jobs finds them, and an entry no run reads is
evicted after seven days.

A run whose `sign` job failed takes either "Re-run failed jobs" or
"Re-run all jobs": the entries and the sums artifacts carry the attempt
that planned them. Take "Re-run all jobs" where `sign` says a build's
files are not in the cache or not the ones its job summed: a build job
that succeeded is not run again by the other, though its entry may have
been lost. The sums of a signed release are kept a day, so later than
that, too, only "Re-run all jobs" signs it. Re-running a single
build job is not a way: it cannot replace its entry. cleanup asks for no permission, because a
caller granting less than a job asks for fails the whole run: with the
caller's `actions: read` it leaves them to eviction and says so.

The caller's top-level `permissions: {}` keeps the token of any other
job it adds to nothing.

## Concurrency

The caller file holds one run per workflow and ref, and its runs wait
for each other rather than cancel, so a publish is never cut off. A
repository that publishes nothing (`releases: "false"`) may cancel
instead. While one runs, GitHub
keeps one waiting run per group and replaces it with a newer one, as
relmap's own gate does; a release whose build commit's run was so
replaced waits, with a warning, until that commit's run is re-run.

The reusable workflow sets no concurrency of its own. Its `github`
context is the caller's, so the usual group there would equal the
caller's, and GitHub warns that a called workflow sharing the caller's
group with `cancel-in-progress` cancels the run already in progress.
GitHub documents concurrency for the calling side; holding it there
keeps one rule in one place.

## Which relmap

The commit named in `uses:` decides both the relmap actions every job
runs and the relmap it installs: a reusable workflow can name actions
only by a fixed ref, and a `./` path is the caller's checkout, so each
job checks out relmap's `.github/actions` at the workflow's own commit
(`job.workflow_sha`) into `.relmap-workflow` (left out of git's status;
relmap never walks a nested work tree), and setup-relmap installs that
commit's relmap: the release archive when the commit is a release,
else a build from source, cached per commit.

`version` or `relmap-ref` install another relmap with the same actions;
release-plan fails on a decide document of another schema, so keep them
to a relmap of the same contract, and prefer changing the ref in
`uses:`.

The caller names `@v0`. relmap's releases mint one tag per version
(`v0.4.0`), and relmap's gate moves `v0` to the newest release once it
is published, so `@v0` runs the newest release's workflow and
setup-relmap installs that release's archive: no relmap is built. Name
a version tag (`@v0.4.0`) to stay on one release, or `@main` to run
relmap's newest commit, which is built from source once per commit and
cached.

## Signed releases

With `sign-environment: release-signing`, each release that ships files
carries `release-manifest` and `release-manifest.sig` among them, so
that whoever installs it can check who built the files
([release-sign](../actions/release-sign/README.md) has the format). The
repository sets up, before it names the input:

1. The environment, with the default branch as its only deployment
   branch. In a private repository an environment needs GitHub Pro or
   Team.
2. Its secret `RELMAP_SIGNING_KEY`: an Ed25519 private key, PEM
   (`openssl genpkey -algorithm ed25519`). The caller passes
   `secrets: inherit`.
3. In its `map/`, the two files as artifacts of no platform, named
   `release-manifest` and `release-manifest.sig`.

The `sign` job fails where one of these is missing, and nothing is then
published. The key never reaches the jobs that run the repository's own
code. A signed release is built without the Actions caches, and `sign`
holds the files it restores to the digests the build jobs uploaded as
artifacts of the run.

The caller's `uses:` names a full commit of relmap, not `v0` or a
branch. A reusable workflow's job may name any environment of the
caller's and gets its secrets, so whoever can move what any `uses:` on
the default branch names can take the key, with or without
`sign-environment` on that call.

It does not stop code merged to the default branch from being built and
signed, nor whoever can push to that branch, change the environment's
deployment branches, or register a runner under a label the workflow
runs on: an admin's token can do all three.

## Releases

On a push to the default branch, `plan` asks decide what to release and
whether this repository can build it:

- With `releases: auto` (the default), the releases go out when every
  file they ship can be built: `release-build` names how, or they ship
  none (source tags). Otherwise a notice says why, and nothing is
  published or verified.
- `true` fails the run instead of skipping. `false` never plans.

relmap's map says what a release ships (each artifact's file names,
platforms and targets), and `release-build` names the `relmap run`
action that makes the files. For archives of binaries (`tarball` and
`binary` artifacts) that is relmap's own, `core.release-build` (of
`$relmap/profiles/core/tools.kdl`): `relmap release build` runs each
component's build action (`rust.build` for a Rust crate) for the
runner's targets, packs the component's binaries at the top level of
each archive the release names, and writes it only once each binary
unpacked from it answers `--version` with the release's version. A
runner builds the targets of its own system and architecture, the arm64
macOS runner both macOS ones; the others are left to their runners.

```yaml
with:
  release-build: core.release-build
  release-build-runs-on: '["ubuntu-22.04", "ubuntu-22.04-arm", "macos-15"]'
```

Files of another kind need an action of the repository's own. The
`build` job runs `release-build` from the release's build commit, once
per runner of `release-build-runs-on`, with:

| Variable           | Holds                                                              |
| ------------------ | ------------------------------------------------------------------ |
| `RELEASE_DIR`      | the directory to write the release's files into, under their names |
| `RELEASE_FILES`    | the file names of the release, one a line, of every platform       |
| `RELEASE_DECISION` | decide's decision, JSON (artifacts, platforms, targets)            |
| `RELEASE_LINE`     | the line                                                           |
| `RELEASE_VERSION`  | the version                                                        |
| `RELEASE_TAG`      | the tag                                                            |
| `RELEASE_SLOT`     | the runner's index among the build runners, from 0                 |

relmap passes the caller's environment to the action's tasks less its
own `RELMAP_*` variables, which is why these are named otherwise; it
withholds credentials too, and a build should need none. Each runner
writes the files it can build there (a macOS runner the macOS
archives, say), and the first (`RELEASE_SLOT` 0) the files of no
platform, which two runners would otherwise both upload; the job fails when a runner writes nothing or a file no
artifact names, and release-mint fails unless the runners together
wrote exactly the release's files. An OCI image is a layout archive
(`docker buildx build --output type=oci,dest=$RELEASE_DIR/<name>`), an
npm package its `npm pack` tarball.

```kdl
action dist kind=build tool=core.sh {
    about "Writes this runner's npm package into RELEASE_DIR"
    on repo
    run "sh" "scripts/pack.sh"
}
```

```yaml
with:
  release-build: tern.dist
```

The publishers' credentials stay the repository's:

| Target kind      | Credentials                                                                                                                          |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `github-release` | the release token (above)                                                                                                            |
| `npm-registry`   | the secret `NPM_TOKEN`, or npm's trusted publishing; provenance through the job's OIDC token, from a public repository only          |
| `oci-registry`   | ghcr.io with the workflow's token; ECR, Artifact Registry and ACR through the cloud logins; others `oci-username` and `OCI_PASSWORD` |
| `object-store`   | the cloud logins (`aws-role`, `gcp-workload-identity-provider`, `azure-client-id`)                                                   |
| `homebrew-tap`   | the tap token (above), and `homebrew-template`                                                                                       |

## Testing

[`../caller/test.sh`](../caller/test.sh) holds the caller file to this
workflow without GitHub: the ref it names, its triggers (pushes and
runs by hand), the inputs it passes and shows (each with this
workflow's default), the App's ID from `vars.RELMAP_APP_ID` and no
placeholder to fill in, `secrets: inherit`, the permissions (exactly
what the jobs ask for), and the concurrency (the caller's, never
cancelling; none here). It then breaks a copy of the caller in each of those ways and
checks each is caught, and, with actionlint at hand, lints the pair
with the call made local, which checks the inputs' names against this
workflow's. `relmap check .github` lints this workflow with actionlint.

`.github/actionlint.yaml` ignores one message in this file: actionlint
1.7.7 does not know `job.workflow_sha` and `job.workflow_repository`,
which GitHub documents.
