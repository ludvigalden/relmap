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
  App and store them), else a secret `RELMAP_READ_TOKEN`, a read-only
  token for relmap's repository.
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

## Triggers and minutes

Every run bills Actions minutes, rounded up per job, against the
account's included minutes when the repository is private. The caller
file therefore runs on pushes to the default branch and by hand only:

    gh workflow run relmap --ref BRANCH

or the Actions tab's Run workflow. A run by hand on a branch reports
on the branch's head commit, so on its pull request too. Add
`pull_request:` under `on` to check every push of every pull request
as well; that is the largest cost a busy repository can add.

## Concurrency

The caller file runs one workflow per ref at a time and never cancels
a run: a run on the default branch may be publishing a release, and a
cancelled publish leaves a tag or a draft half made. A repository with
`releases: "false"` may set `cancel-in-progress: true`, so a newer
push cancels the run it overtakes. The reusable workflow sets no
concurrency of its own.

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
