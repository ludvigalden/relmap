# GitHub workflows

A repository with a `map/` runs relmap in GitHub Actions by calling
relmap's reusable workflow, `ludvigalden/relmap/.github/workflows/relmap.yml`,
from one file of its own. The file is a copy of
`.github/caller/relmap.yml` in relmap's repository, saved as
`.github/workflows/relmap.yml`. The workflow's every input, its jobs,
tokens and releases are documented in `.github/workflows/README.md`
beside it; this page is what a repository sets up and decides.

## Before the first run

- **Access to relmap's workflow.** While relmap's repository is
  private, its Settings → Actions → General → Access must allow
  workflows in repositories owned by the same account. A repository of
  another owner (an organization, when relmap is a personal
  account's) cannot call a private workflow at all.
- **Reading relmap.** The workflow reads relmap's actions and release
  with a token: the relmap GitHub App's (the Actions variable
  `RELMAP_APP_ID` and secret `RELMAP_APP_KEY`, the organization's or
  the repository's; `.github/app/README.md` says how to create the
  App and store them) in the jobs that publish or verify, else a
  secret `RELMAP_READ_TOKEN`, a read-only token for relmap's
  repository. The jobs that run the repository's own code take no App
  token: while relmap is public they need none.
- **Private dependencies.** A build that fetches a private repository
  (a crate `Cargo.lock` takes by git URL, a `git+https` npm package)
  needs a token that reads it: the secret `RELMAP_DEPENDENCY_TOKEN`, a
  token with Contents: read on those repositories and nothing else.
  Name them in `dependency-repositories` (with `dependency-owner` when
  another owner holds them) and a run without the token stops, saying
  which it lacks. The check,
  macos, plan and build jobs hand it to git's credential helper for
  github.com and set `CARGO_NET_GIT_FETCH_WITH_CLI`, through the
  `dependency-access` action; without it cargo fails with `failed to
authenticate when downloading repository`.
- **The default branch.** The caller file runs on pushes to `main`; a
  repository whose default branch has another name names it under
  `push`.

## What it runs

Without any input set, a run does `relmap install` (the map's install
actions, such as `pnpm install`, where their probes say they are
needed), `relmap check` and `relmap test`, and on a push to the
default branch publishes what `relmap decide` releases where the map
says how to build it. Set an input under `with:` to change that; the
file lists each one commented out with its default. The common ones:

- `releases: "false"`: checks and tests only, nothing published.
- `install: false`: no `relmap install`, for a repository whose checks
  need no dependencies or whose install cannot run on a runner.
- `tests: false`: `relmap check` alone.

## The same steps without Actions

A repository that runs no workflow on a push, to spend no Actions
minutes, runs the same steps in a session. `relmap install`, `relmap
check` and `relmap test` are the check job. `relmap publish` is the
plan and publish jobs for a release of source tags. It refuses a
working tree that differs from HEAD, a shallow checkout and a HEAD
that is not the remote branch's tip. It runs the check job's steps,
asks `relmap decide`, and mints each release's annotated tag at its
build commit with the message `release-mint` writes, then pushes it.
Where `release-plan` waits for a green run of an older build commit,
`publish` relies on `decide`, which refuses a line that any commit
after its release reaches. A release that ships files (GitHub
releases, npm, OCI, object stores, Homebrew) stays the workflow's:
its tag lists the digests only a build makes. `relmap deploy probe`
is the verify job.

## Runners

Every Linux job runs on `runs-on`; where it is empty, the default, on
`runner-label`, else `ubuntu-latest`. The caller passes its Actions
variable RUNNER_LABEL as `runner-label` (`${{ vars.RUNNER_LABEL }}`,
as the template does): a called workflow has no documented way to
read the caller's variables. A private repository sets it to a runner
that does not spend GitHub's minutes, such as Ubicloud's
`ubicloud-standard-2`. A Ubicloud label also stands in for GitHub's
Ubuntu labels of `release-build-runs-on`, keeping their Ubuntu and
architecture (`ubuntu-22.04` becomes `ubicloud-standard-2-ubuntu-2204`,
`ubuntu-22.04-arm` `ubicloud-standard-2-arm-ubuntu-2204`), so a native
build keeps its glibc floor; macOS runners stay GitHub's.

## Actions bound to macOS

An action with `platform macos` runs only on a Mac; on the Linux
runner its tasks skip as `other-platform`. A repository that has such
actions names a runner for them, and the workflow runs them in a
`macos` job of their own:

- `macos-runs-on`: a GitHub-hosted label such as `macos-15`, or a
  self-hosted Mac's labels as a JSON array
  (`'["self-hosted", "macOS", "ARM64"]'`). Empty, the default, is no
  `macos` job.
- `macos`: `auto` (the default) starts the job only when the run's
  change plans a task bound to macOS, which the Linux job asks with
  `relmap plan check|test --platform macos --json`; `always` starts it
  on every run; `never` leaves those tasks unrun, with a warning.

The decision is what a Mac minute is worth. GitHub bills a hosted
macOS runner at about ten times a Linux minute against a private
repository's included minutes, so `auto` is the choice unless a check
must run on every commit; a self-hosted Mac bills no minutes. Without a
runner and with `macos: auto`, a change that plans a macOS task
withholds the Linux job's verdict: give a runner, or say `never` to
accept that nothing runs them. A repository with no action bound to a
platform sets neither and never starts the job. The release jobs wait
for `macos` when it runs; building release files on a Mac is
`release-build-runs-on`'s.

## Release builds

A release that ships archives (`tarball` or `binary` artifacts) or
`file` artifacts needs `release-build`, the `relmap run` action the
build job runs on each runner of `release-build-runs-on`.
`core.release-build`, of `$relmap/profiles/core/tools.kdl`, is relmap's
own: it runs `relmap release build`, which builds each component's
binaries, and the shared libraries a tarball names, with their build
actions for the runner's targets, packs them under the names the
release expects and checks `--version` and each library's header
before writing them (`reference/verbs.md`). A runner builds the targets
of its own system and architecture, so give one runner per platform;
the first runner of the list also builds the files of no platform (the
job's `RELEASE_SLOT` is 0 there):

```yaml
with:
  release-build: core.release-build
  release-build-runs-on: '["ubuntu-22.04", "ubuntu-22.04-arm", "macos-15"]'
```

The arm64 macOS runner builds both macOS archives. `relmap release
init` writes both inputs into a new caller, and `relmap release
preflight --branch main --build core.release-build` builds the planned
releases here first. A repository whose files are of another kind (an
npm tarball, an OCI image) names a `kind=build` action of its own that
writes them into `RELEASE_DIR`.

## Triggers and minutes

Every run bills Actions minutes, rounded up per job, against the
account's included minutes when the repository is private. The caller
file therefore runs on pushes to the default branch and by hand only:

    gh workflow run relmap --ref BRANCH

or the Actions tab's Run workflow. A run by hand on a branch reports
on the branch's head commit, so on its pull request too. It plans no
release: on the default branch, `gh workflow run relmap --ref main -f
release=true` (the caller file's `release` input) plans and publishes
what is due at that commit, which the run vouches for. A sealed
release whose build commit is older than the head, and not equivalent
to it, waits: where CI runs no checks and the build's checks passed in
the session, `gh workflow run relmap --ref main -f release=true -f
sha=<build commit>` vouches for that commit instead (the caller file's
`sha` input; only with `release`, a full commit id on the default
branch's first-parent history, otherwise ignored; the plan fails
when it names another). Add
`pull_request:` under `on` to check every push of every pull request
as well; that is the largest cost a busy repository can add.

## Concurrency

The caller file runs one workflow per ref at a time and never cancels
a run: a run on the default branch may be publishing a release, and a
cancelled publish leaves a tag or a draft half made. A repository with
`releases: "false"` may set `cancel-in-progress: true`, so a newer
push cancels the run it overtakes. The reusable workflow sets no
concurrency of its own.

## Builds of the default branch

A tool that sessions should run at its default branch, ahead of its
release, can call a second workflow, `main-build.yml`: it builds a merge
once, checks the build, and publishes it on the rolling prerelease
`main-build`, with a manifest `main.json` that readers take it by. It
needs no secret, never touches a release, and `relmap decide` does not
see it. The caller file, the inputs and the rules for a reader are in
<https://github.com/ludvigalden/relmap/blob/main/.github/actions/main-build/README.md>.

## Which relmap

The call names `@v0`, a tag relmap's own release workflow moves to the
newest release: the run takes that release's workflow and installs its
archive, so no relmap is built. Name a version tag (`@v0.5.0`) to stay
on one release, or `@main` to run relmap's newest commit, which each
run builds from source (cached per commit).

## Checking the file

`actionlint .github/workflows/relmap.yml` lints the caller file;
`relmap check .github` does where the map enables `core.workflow-lint`.
A run by hand on the branch that adds the file is its first real run.
