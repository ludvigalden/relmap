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
  in: a pull request gets the relmap of its own tree. A build reads
  nothing remote, so it needs no token; a `token` given anyway must
  read `repository`, or the step fails rather than ignore a broken
  secret. Only a checkout that is a release has its archive downloaded,
  with `token`, and is built where that cannot be had.

  A workflow that checks relmap out at a release's commit and uses the
  action from there needs `fetch-tags: true` on that `actions/checkout`
  step: it fetches no tags by default, and without `vX.Y.Z` the action
  cannot tell that the commit is a release and builds it from source.
  With `fetch-tags: true` alone the release is installed but presented
  as `X.Y.Z+unknown` (`released` is `false`), for want of the history;
  `fetch-depth: 0` fetches the tags and the history both.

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
- uses: actions/checkout@v7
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
| `token`             | `github.token`                                                                  | reads the releases and the history of `repository`; unused for a checkout, but refused there when given and unable to read `repository`            |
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

In a container job (Alpine, say), the checkout belongs to the runner's
user and git refuses it as of dubious ownership. The action then adds
that checkout to git's global `safe.directory`, and only then: on a
runner where git accepts the checkout, the global config is left as it
is.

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
build cache carries a record of the files those pathspecs name: each
one's blob id and the time it took that content, under a header naming
the record's format, the toolchain and the relmap in use.

The action gives every input whose blob is the record's its recorded
time back. An input that is new or changed gets this job's start, and
so does each directory above an input that is gone; a directory
otherwise takes the newest time of the inputs under it. cargo then
judges each unit as it would on a machine that kept its checkout: a
unit built after every input it reads is reused, and the others are
built again. A change to one crate rebuilds that crate and what depends
on it, not the workspace. A record with another header is not read:
every input takes this job's start, and cargo rebuilds what reads them.
A job saves its caches, the record with them, only when it passes.

List every tracked file a build reads (sources, manifests, lockfile,
toolchain pin, and the map that makes relmap's commands); a file the
list leaves out is not compared, and keeps the checkout's time.

### Building once for several jobs

Jobs run on machines of their own, so each restores the caches and
builds what its commands need. `build-group` names the build caches
after a group instead of the job: a job that builds everything the
others compile, followed by jobs that `need` it with the same group and
`save-cache: false`, has those jobs restore that build and compile
nothing more. relmap's own `gate` workflow does this: `build` runs
`relmap run relmap.bins`, `rust.check` and `rust.clippy`, and `check`
and the fixture shards restore it.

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
  own repository. The [relmap App](../../app/README.md), installed on
  `ludvigalden/relmap` as well, does it without a token of its own:
  mint its token with `owner: ludvigalden` and `repositories: relmap`
  and pass it as `token`.
- `uses: ludvigalden/relmap/...` needs the relmap repository's Actions
  settings to allow access from the caller's repositories (_Settings →
  Actions → General → Access_). That setting exists only for
  repositories an organization owns. A personal account's private
  repository cannot share its actions, and `uses:` fails with
  "repository not found". From a personal account, check relmap out
  with a token that reads it and use the local action form, as
  [relmap.yml](../../workflows/relmap.yml) does.

## Choosing the ref

The ref in `uses:` is the relmap version, so it is the one thing to
choose: `@main` follows relmap as it lands (built, and presenting
`X.Y.Z+unknown.HASH` until the next release), a release tag takes that
release's archive. A full commit hash keeps the job on one relmap and
lets the cached relmap be used without resolving the ref. Renovate
and Dependabot bump a tag or a hash in `uses:`.

A hash also fixes the actions of others that relmap's run: this
repository's `action.yml` files and the reusable workflow name each by
a full commit, with its version in a comment.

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
      - uses: actions/checkout@v7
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
which sealed versions are to be released (`release` decisions) and
which release is each channel's current one (`published`); it reads git
and the remote's tags and never tags or publishes. The actions beside
this one turn that into releases once the gate has passed, in this
order for each release:

1. [release-plan](../release-plan/README.md) says which releases this
   run may publish;
2. the caller's own build makes their files, from each release's
   `build_commit`;
3. [release-github](../release-github/README.md) (`step: stage`) stages
   what can be staged privately: the GitHub files on a draft release;
4. [release-mint](../release-mint/README.md) mints the annotated tag at
   the build commit, listing the sha256 of every file: the release's
   commitment, before anything is public;
5. one publisher per target kind, each refusing files the tag does not
   list: release-github (`step: publish`),
   [release-npm](../release-npm/README.md),
   [release-oci](../release-oci/README.md),
   [release-object-store](../release-object-store/README.md);
6. [release-homebrew](../release-homebrew/README.md) last, as its
   formula downloads the published GitHub assets.

Each target is the record of its own completeness: every publisher
probes it, skips what is there with the right digest, and fails before
writing on what is there with another. Each job runs the releases one
at a time (`max-parallel: 1`), in decide's order.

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
      - uses: actions/checkout@v7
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
        part: [cli-linux, cli-macos, npm, image]
        include:
          - { part: cli-linux, runner: ubuntu-latest }
          - { part: cli-macos, runner: macos-15 }
          - { part: npm, runner: ubuntu-latest }
          - { part: image, runner: ubuntu-latest }
    runs-on: ${{ matrix.runner }}
    steps:
      - uses: actions/checkout@v7
        with:
          ref: ${{ matrix.release.build_commit }}
      # Build this part's files, as matrix.release.components[].publish[]
      # .files[] names them (an OCI image as a layout archive:
      # `docker buildx build --output type=oci,dest=<name>`), into out/.
      - uses: actions/upload-artifact@v7
        with:
          name: ${{ matrix.release.line }}-${{ matrix.release.version }}-${{ matrix.part }}
          path: out/*

  # Stage the GitHub draft, then mint the tag over every file.
  mint:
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
      - uses: actions/download-artifact@v8
        with:
          pattern: ${{ matrix.release.line }}-${{ matrix.release.version }}-*
          path: dist
          merge-multiple: true
      - uses: ludvigalden/relmap/.github/actions/release-github@main
        with:
          step: stage
          release: ${{ toJSON(matrix.release) }}
          files: dist
          token: ${{ secrets.RELMAP_RELEASE_TOKEN || github.token }}
      - uses: ludvigalden/relmap/.github/actions/release-mint@main
        with:
          release: ${{ toJSON(matrix.release) }}
          files: dist
          token: ${{ secrets.RELMAP_RELEASE_TOKEN || github.token }}

  github:
    needs: [plan, mint]
    strategy:
      max-parallel: 1
      matrix:
        release: ${{ fromJSON(needs.plan.outputs.releases) }}
    runs-on: ubuntu-latest
    permissions:
      contents: write
    steps:
      - uses: ludvigalden/relmap/.github/actions/release-github@main
        with:
          step: publish
          release: ${{ toJSON(matrix.release) }}
          token: ${{ secrets.RELMAP_RELEASE_TOKEN || github.token }}

  npm:
    needs: [plan, mint]
    strategy:
      max-parallel: 1
      matrix:
        release: ${{ fromJSON(needs.plan.outputs.releases) }}
    runs-on: ubuntu-latest
    permissions:
      contents: read
      id-token: write # npm --provenance, from a public repository
    steps:
      - uses: actions/download-artifact@v8
        with:
          pattern: ${{ matrix.release.line }}-${{ matrix.release.version }}-npm
          path: dist
          merge-multiple: true
      - uses: actions/setup-node@v7
        with:
          node-version: 22
          registry-url: https://registry.npmjs.org
      - uses: ludvigalden/relmap/.github/actions/release-npm@main
        with:
          release: ${{ toJSON(matrix.release) }}
          files: dist
        env:
          NODE_AUTH_TOKEN: ${{ secrets.NPM_TOKEN }}

  oci:
    needs: [plan, mint]
    strategy:
      max-parallel: 1
      matrix:
        release: ${{ fromJSON(needs.plan.outputs.releases) }}
    runs-on: ubuntu-latest
    permissions:
      contents: read
      packages: write
    steps:
      - uses: actions/download-artifact@v8
        with:
          pattern: ${{ matrix.release.line }}-${{ matrix.release.version }}-image
          path: dist
          merge-multiple: true
      - uses: imjasonh/setup-crane@v0.7
      - uses: docker/login-action@v4
        with:
          registry: ghcr.io
          username: ${{ github.actor }}
          password: ${{ github.token }}
      - uses: ludvigalden/relmap/.github/actions/release-oci@main
        with:
          release: ${{ toJSON(matrix.release) }}
          files: dist

  store:
    needs: [plan, mint]
    strategy:
      max-parallel: 1
      matrix:
        release: ${{ fromJSON(needs.plan.outputs.releases) }}
    runs-on: ubuntu-latest
    permissions:
      contents: read
      id-token: write # the clouds' OIDC logins
    steps:
      - uses: actions/download-artifact@v8
        with:
          pattern: ${{ matrix.release.line }}-${{ matrix.release.version }}-cli-*
          path: dist
          merge-multiple: true
      - uses: aws-actions/configure-aws-credentials@v6
        with:
          role-to-assume: ${{ vars.RELEASE_ROLE_ARN }}
          aws-region: eu-north-1
      - uses: ludvigalden/relmap/.github/actions/release-object-store@main
        with:
          release: ${{ toJSON(matrix.release) }}
          files: dist

  homebrew:
    needs: [plan, github]
    strategy:
      max-parallel: 1
      matrix:
        release: ${{ fromJSON(needs.plan.outputs.releases) }}
    runs-on: ubuntu-latest
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@v7 # the formula template
      - id: app
        uses: actions/create-github-app-token@v3
        with:
          app-id: ${{ vars.TAP_APP_ID }}
          private-key: ${{ secrets.TAP_APP_KEY }}
          owner: ${{ github.repository_owner }}
          repositories: homebrew-tap
      - uses: ludvigalden/relmap/.github/actions/release-homebrew@main
        with:
          release: ${{ toJSON(matrix.release) }}
          template: .github/formula.rb.in
          tap-token: ${{ steps.app.outputs.token }}
```

The release steps need a token that may write workflows: GitHub
refuses to create a release, tag or ref at a commit whose
`.github/workflows` differ from the default branch's otherwise, and
`GITHUB_TOKEN` never may; a release is built from its own commit, so
after any later workflow edit it needs one. The general way is a GitHub
App of your own with _Contents_ and _Workflows_ read and write
([`.github/app/create.sh`](../../app/README.md) makes one), its
token minted per run by `actions/create-github-app-token` (relmap's own
gate does this); `RELMAP_RELEASE_TOKEN` above stands for that token or
a fine-grained one stored as a secret. Without either the `mint` and
`github` jobs fail with an error saying so (see
[release-mint](../release-mint/README.md#the-release-token)).

A failure stops the job it is in, and the jobs that need it; re-run
the failed jobs of the run, which keeps the decisions it planned, and
every step finishes what it had not done.

relmap's own `gate` workflow is this pipeline for its one target, a
GitHub release: `publish` stages, mints and publishes in one job, and
`verify` checks each published release. `relmap export --target
delivery` writes the same decisions as a document of what should be
live, with each delivery's build and one total order across the lines,
for a deploy that must respect it.

#### Finishing an interrupted release

Once its tag is minted, decide no longer plans a release: it is the
channel's `published` release. When a publish broke off after the mint
(a job failed, or the run is too old to re-run), a later run finishes
it: [release-verify](../release-verify/README.md) probes the
`published` decisions' targets read-only and outputs the `incomplete`
ones, and the pipeline builds and publishes those again, ahead of the
new releases, through the same jobs. Every step is idempotent, and the
mint and the publishers compare digests with the tag, so a rebuild that
is not byte for byte the minted build is refused rather than published.

```yaml
# In plan, after release-plan; the job also needs the read
# credentials of the targets it probes.
- id: verify
  uses: ludvigalden/relmap/.github/actions/release-verify@main
  with:
    releases: ${{ steps.plan.outputs.published }}
- id: todo
  env:
    NEW: ${{ steps.plan.outputs.releases }}
    UNFINISHED: ${{ steps.verify.outputs.incomplete }}
  run: |
    todo="$(jq -c --argjson unfinished "$UNFINISHED" '$unfinished + .' <<<"$NEW")"
    echo "releases=$todo" >>"$GITHUB_OUTPUT"
    echo "count=$(jq length <<<"$todo")" >>"$GITHUB_OUTPUT"
```

with the job's `releases` and `count` outputs taken from `todo`. Where
the GitHub draft holds every built file, as for relmap, nothing needs
rebuilding: release-github's `publish` step finishes it.

### Deploying what is published

A map whose targets include deployment environments deploys each
published release with `relmap deploy`, through
[deploy-plan](../deploy-plan/README.md),
[deploy-probe](../deploy-probe/README.md) and
[deploy-apply](../deploy-apply/README.md): a deploy workflow the gate
calls after `verify`, which probes each environment under a read-only
identity, decides, and applies in each environment's protected job.
Copy the template in [deploy-lib](../deploy-lib/README.md), which also
says how to set up the GitHub environments and the clouds' OIDC trust.

### Previews

A pull request or `staging` build that carries changes no release
includes has no version of its own: `relmap version <component>`
presents `unknown` for it. Name such builds by the commit
(`pr-${{ github.event.number }}`, `${{ github.sha }}`) and keep the
changelog's versions for what `decide` releases.

## Testing

`test.sh` runs the token paths of `setup.sh` against a git server on
127.0.0.1 that reads its repository with one token only, behind a
stale header persisted for the server as `actions/checkout` persists
its own: the local action taking a working token and refusing a broken
one, a ref resolved, and a revision cloned and built by a stub `cargo`.
It also builds a checkout in a directory restored from a build cache,
last used 29 and 32 days ago, one whose directory is gone when the
build should move, and one whose move breaks off; checks out a
release's commit with its tag and without; and holds every action
relmap's own actions and reusable workflow use to a full commit.

```sh
.github/actions/setup-relmap/test.sh
```
