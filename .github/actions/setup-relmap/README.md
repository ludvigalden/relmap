# setup-relmap

A composite action that puts `relmap` on `PATH` and keeps its store
between runs, so a workflow's `relmap check`, `relmap test` and
release steps start with their tools already installed and their build
directories warm.

## Which relmap

By default, the relmap of the action's own revision: the ref the
action is named by in `uses:` is the relmap the job gets.

- Named by a release tag (`@v0.3.0`), or by the commit of one, it is
  that release: the archive of the runner's platform
  (`relmap-X.Y.Z-<target>.tar.gz`, Linux x64/arm64 glibc or musl,
  macOS x64/arm64), checked against the release's `SHA256SUMS` before
  it is unpacked.
- Named by any other revision (`@main`, a branch, a commit after the
  last release), it is built from that revision's source, with the
  toolchain the revision pins.
- Used as a local action (`uses: ./.github/actions/setup-relmap`), as
  relmap's own gate uses it, it is the relmap of the checkout it sits
  in: a pull request gets the relmap of its own tree.

A revision is a release when its workspace version is `X.Y.Z` and the
tag `vX.Y.Z` is that commit. The version the job's relmap presents is
what `relmap version tools/relmap` says in that revision: `X.Y.Z` for
a release, `X.Y.Z+unknown.HASH` while the revision carries changes no
release includes. It is the `version` output, with `base-version`
(`X.Y.Z`) and `released` beside it; `relmap --version` says only the
workspace version.

`version`, `ref` and `source` override the default with a release, a
revision of `repository`, or another relmap checkout (with its history).

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0
- id: relmap
  uses: ludvigalden/relmap/.github/actions/setup-relmap@main
  with:
    token: ${{ secrets.RELMAP_READ_TOKEN }}
- run: echo "relmap ${{ steps.relmap.outputs.version }}"
- run: relmap check
- run: relmap test
```

## Inputs

| Input               | Default                                                                         | What it does                                                                                                                                       |
| ------------------- | ------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| `version`           |                                                                                 | a release to install instead, `X.Y.Z`                                                                                                              |
| `ref`               |                                                                                 | a branch, tag or commit of `repository` whose relmap to install instead                                                                            |
| `source`            |                                                                                 | the path of a relmap checkout whose relmap to build instead                                                                                        |
| `repository`        | the action's own                                                                | where releases and revisions come from                                                                                                             |
| `token`             | `github.token`                                                                  | reads the releases and the history of `repository`                                                                                                 |
| `libc`              | `auto`                                                                          | `gnu` or `musl` for Linux; `auto` takes `musl` on Alpine or another musl system                                                                    |
| `store`             | `$RUNNER_TEMP/relmap-ci/store`                                                  | the store directory, exported as `RELMAP_STORE`; point a self-hosted runner at a lasting one and set `cache: false`                                |
| `cache`             | `true`                                                                          | restore and save relmap and its store through the Actions cache                                                                                    |
| `save-cache`        | `true`                                                                          | `false` restores only; for pull requests, so the cache quota stays with the branches others restore from                                           |
| `cache-key-files`   | `map`, `sources.kdl`, `rust-toolchain.toml`, `rust-toolchain`, `.tool-versions` | git pathspecs, one per line, of the tracked files whose content decides the tools; relative to `working-directory`                                 |
| `build-inputs`      |                                                                                 | git pathspecs, one per line, of the tracked files the job's cargo builds read; with them unchanged since the cached build, cargo reuses it (below) |
| `build-group`       | the job's id                                                                    | the name the build caches are kept under; jobs that share one restore each other's builds (below)                                                  |
| `cache-prefix`      | `relmap-v1`                                                                     | the start of every cache key; change it to start afresh                                                                                            |
| `install-tools`     | `false`                                                                         | run `relmap tools install` after setup; the run verbs install what they use on demand either way                                                   |
| `working-directory` | `.`                                                                             | the repository root holding `map/`                                                                                                                 |

Outputs: `version` (presented), `base-version`, `released`, `commit`
(of `repository`), `path` (the executable), `store`, `target` (such as
`x86_64-unknown-linux-gnu`) and `tools-cache-hit`.

## Caches

relmap keeps everything it installs and builds in its store, so the
store is what is cached, in three parts with keys that change at
different rates:

- **relmap** itself with the version it presents, per commit and
  target (per release and target for a `version` given). A commit's
  relmap never changes, so a hit builds and downloads nothing, and
  with a full commit hash in `uses:` it does not use the token either.
- **The tools**: the store's installed entries and the downloads they
  came from, keyed on the release relmap is based on and the blob ids
  of `cache-key-files`. A hit saves nothing. A miss restores the newest
  tools of the same release, else of the same target, prunes entries
  not used for 30 days (`relmap store gc --older-than 30`), installs
  what the new pins need and saves the result under the new key.
- **The build caches**: the store's per-checkout and per-user caches,
  which is where relmap points each tool's declared cache (cargo's
  `CARGO_TARGET_DIR`, the pnpm, npm, uv and Go caches, the verdicts
  `check` keeps), plus the target directory relmap is built in from
  source, so a later build compiles relmap's own crates and none of
  its dependencies. Every run saves its own key, per job, and restores
  the newest one of the same job. Used as a local action in a relmap
  checkout, the action
  builds relmap in the very directory relmap's own cargo tasks use
  there (it learns it from `relmap tools exec cargo -- metadata` on
  the first run and records it), so the map's build action finds
  relmap built and builds only what it adds.

### Reusing builds across checkouts

A fresh checkout gives every file the time of the checkout, so cargo
would rebuild every crate of the workspace even when the build cache
holds them built from the very same sources. With `build-inputs`, the
build cache carries a record: a fingerprint of the files those
pathspecs name (their blob ids), the toolchain, the relmap in use and
the action's own script, and the time since which every unit built is
current for it.

When a restored cache carries this run's fingerprint, the action first
drops cargo's fingerprint of every unit of the workspace's packages
that no run has built since that time, so cargo builds those again
instead of trusting them. It then gives the build inputs a time older
than any build, and cargo reuses the rest. With any difference nothing
is touched, cargo rebuilds what the change reaches, and the record
starts over at this job's start. A job saves its caches only when it
passes.

List every tracked file a build reads (sources, manifests, lockfile,
toolchain pin, and the map that makes relmap's commands); a file the
list leaves out is not compared. A change to the listed files rebuilds
what it reaches, so the gain is largest for runs whose build inputs did
not change: documentation, changelog, test data, re-runs.

### Building once for several jobs

Jobs run on machines of their own, so each restores the caches and
builds what its commands need. `build-group` names the build caches
after a group instead of the job: a job that builds everything the
others compile, followed by jobs that `need` it with the same group and
`save-cache: false`, has those jobs restore that build and compile
nothing more. relmap's own `gate` workflow does this: `build` runs
`relmap run relmap.bins`, `rust.check` and `rust.clippy`, and `check`
and four fixture shards restore it.

The language caches come with the store: a tool that declares a
`cache` gets it under the store, so no separate `rust-cache` or
`setup-node` cache step is needed for what relmap runs. What a tool
reads from outside its declared caches (cargo's registry in
`~/.cargo`, say) is not covered; add an `actions/cache` step for it
where it matters.

Add to `cache-key-files` whatever else a tool's pin or recipe reads (a
`packageManager` in `package.json`, a recipe's `inputs`): a change
the key does not see leaves an exact hit in place, and the run
reinstalls that tool every time until the key moves.

## Access while relmap's repository is private

- `token` must read `ludvigalden/relmap`: a fine-grained token with
  _Contents: read_ on that repository alone, stored as a secret of the
  calling repository (`RELMAP_READ_TOKEN` above), or a GitHub App
  installation token. The workflow's own `github.token` reads only its
  own repository.
- `uses: ludvigalden/relmap/...` needs the relmap repository's Actions
  settings to allow access from the caller's repositories (_Settings →
  Actions → General → Access_).

## Choosing the ref

The ref in `uses:` is the relmap version, so it is the one thing to
choose: `@main` follows relmap as it lands (built, and presenting
`X.Y.Z+unknown.HASH` until the next release), a release tag takes that
release's archive. A full commit hash keeps the job on one relmap and
lets the cached relmap be used without resolving the ref. Renovate
and Dependabot bump a tag or a hash in `uses:`.

The tags up to `v0.2.0` predate the action; with one of them, give
the action a later ref and that release as `version`.

## Workflows

### Checks on every change

```yaml
name: ci
on:
  push:
    branches: [main, staging]
  pull_request:

concurrency:
  group: ${{ github.workflow }}-${{ github.ref }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          # Changelog coverage, the per-version files and the commit
          # checks read the commit graph and the tags.
          fetch-depth: 0
      - uses: ludvigalden/relmap/.github/actions/setup-relmap@main
        with:
          token: ${{ secrets.RELMAP_READ_TOKEN }}
          save-cache: ${{ github.event_name == 'push' }}
      - run: relmap install
      - run: relmap check
      - run: relmap test
```

A job that only builds or runs tests and reads no history can keep the
default shallow checkout; `check`, `coverage`, `decide`, `latest` and
the changelog's exports need `fetch-depth: 0`.

### Releasing what the changelog says

`relmap decide` answers, per line and channel of the pushed branch,
which sealed versions are to be released; it reads git and the
remote's tags and never tags or publishes. Two actions beside this one
turn that into releases once the gate has passed:
[release-plan](../release-plan/README.md) says which releases this run
may publish, and [release-github](../release-github/README.md)
publishes one as a GitHub release and mints its tag. The build between
them is the caller's own:

```yaml
jobs:
  plan:
    needs: check
    if: github.event_name == 'push'
    runs-on: ubuntu-latest
    permissions:
      contents: read
      actions: read
    outputs:
      releases: ${{ steps.plan.outputs.releases }}
      count: ${{ steps.plan.outputs.count }}
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - uses: ludvigalden/relmap/.github/actions/setup-relmap@main
        with:
          token: ${{ secrets.RELMAP_READ_TOKEN }}
      - id: plan
        uses: ludvigalden/relmap/.github/actions/release-plan@main

  build:
    needs: plan
    if: needs.plan.outputs.count != '0'
    strategy:
      matrix:
        release: ${{ fromJSON(needs.plan.outputs.releases) }}
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          ref: ${{ matrix.release.build_commit }}
      # Build the files matrix.release.components[].publish[].files
      # name, and upload them as artifacts named after the release.

  publish:
    needs: [plan, build]
    if: needs.plan.outputs.count != '0'
    strategy:
      max-parallel: 1
      matrix:
        release: ${{ fromJSON(needs.plan.outputs.releases) }}
    runs-on: ubuntu-latest
    permissions:
      contents: write
    steps:
      - uses: actions/download-artifact@v4
        with:
          pattern: ${{ matrix.release.line }}-${{ matrix.release.version }}-*
          path: dist
          merge-multiple: true
      - uses: ludvigalden/relmap/.github/actions/release-github@main
        with:
          release: ${{ toJSON(matrix.release) }}
          files: dist
```

relmap's own `gate` workflow does this for relmap's archives, after
its checks pass on a push to main. `relmap export --target delivery`
writes the same decisions as a document of what should be live, with
each delivery's build and one total order across the lines, for a
deploy that must respect it.

### Previews

A pull request or `staging` build that carries changes no release
includes has no version of its own: `relmap version <component>`
presents `unknown` for it. Name such builds by the commit
(`pr-${{ github.event.number }}`, `${{ github.sha }}`) and keep the
changelog's versions for what `decide` releases.
