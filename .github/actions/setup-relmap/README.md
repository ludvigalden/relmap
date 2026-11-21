# setup-relmap

A composite action that puts `relmap` on `PATH` and keeps its store
between runs, so a workflow's `relmap check`, `relmap test` and
release steps start with their tools already installed and their build
directories warm.

It installs a pinned release: the archive of the runner's platform
(`relmap-X.Y.Z-<target>.tar.gz`, Linux x64/arm64 glibc or musl, macOS
x64/arm64), checked against the release's `SHA256SUMS` before it is
unpacked. With `source` or `ref` it builds relmap instead, from a
checkout or from a revision of the relmap repository.

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0
- uses: ludvigalden/relmap/.github/actions/setup-relmap@main
  with:
    version: "0.2.0"
    token: ${{ secrets.RELMAP_READ_TOKEN }}
- run: relmap check
- run: relmap test
```

## Inputs

| Input               | Default                                                                         | What it does                                                                                                        |
| ------------------- | ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `version`           | `0.2.0`                                                                         | the release to install, `X.Y.Z`; `latest` is refused, so the tools and cache keys never move under a pipeline       |
| `source`            |                                                                                 | the path of a relmap checkout to build from (relmap's own gate uses `.`)                                            |
| `ref`               |                                                                                 | a branch, tag or commit of `repository` to fetch and build, to try an unreleased relmap                             |
| `repository`        | `ludvigalden/relmap`                                                            | where releases and sources come from                                                                                |
| `token`             | `github.token`                                                                  | reads the releases (and, with `ref`, the sources) of `repository`                                                   |
| `libc`              | `auto`                                                                          | `gnu` or `musl` for Linux; `auto` takes `musl` on Alpine or another musl system                                     |
| `store`             | `$RUNNER_TEMP/relmap-ci/store`                                                  | the store directory, exported as `RELMAP_STORE`; point a self-hosted runner at a lasting one and set `cache: false` |
| `cache`             | `true`                                                                          | restore and save the store through the Actions cache                                                                |
| `save-cache`        | `true`                                                                          | `false` restores only; for pull requests, so the cache quota stays with the branches others restore from            |
| `cache-key-files`   | `map`, `sources.kdl`, `rust-toolchain.toml`, `rust-toolchain`, `.tool-versions` | git pathspecs, one per line, of the tracked files whose content decides the tools; relative to `working-directory`  |
| `cache-prefix`      | `relmap-v1`                                                                     | the start of every cache key; change it to start afresh                                                             |
| `install-tools`     | `false`                                                                         | run `relmap tools install` after setup; the run verbs install what they use on demand either way                    |
| `working-directory` | `.`                                                                             | the repository root holding `map/`                                                                                  |

Outputs: `version`, `path` (the executable), `store`, `target` (such as
`x86_64-unknown-linux-gnu`) and `tools-cache-hit`.

## Caches

relmap keeps everything it installs and builds in its store, so the
store is what is cached, in three parts with keys that change at
different rates:

- **relmap** itself, per version and target (`relmap-bin-X.Y.Z-<target>`).
  A hit downloads nothing and does not use the token.
- **The tools**: the store's installed entries and the downloads they
  came from, keyed on the relmap version and the blob ids of
  `cache-key-files`. A hit saves nothing. A miss restores the newest
  tools of the same relmap, else of the same target, prunes entries
  not used for 30 days (`relmap store gc --older-than 30`), installs
  what the new pins need and saves the result under the new key.
- **The build caches**: the store's per-checkout and per-user caches,
  which is where relmap points each tool's declared cache (cargo's
  `CARGO_TARGET_DIR`, the pnpm, npm, uv and Go caches, the verdicts
  `check` keeps), plus the target directory relmap is built in from
  source. Every run saves its own key and restores the newest one.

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

## Pinning

Pin both the action and relmap: the action by a tag or commit of this
repository, relmap by `version`. The tags up to `v0.2.0` predate the
action, so until a release carries it, pin the commit that added it
rather than `@main`. Renovate and Dependabot can bump both.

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
      - uses: ludvigalden/relmap/.github/actions/setup-relmap@<sha>
        with:
          version: "0.2.0"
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
whether the line's latest sealed version is to be released; it reads
git and the remote's tags and never tags or publishes. A release
workflow turns its `release` decisions into a matrix:

```yaml
name: release
on:
  push:
    branches: [main, staging]

jobs:
  decide:
    runs-on: ubuntu-latest
    outputs:
      releases: ${{ steps.decide.outputs.releases }}
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - uses: ludvigalden/relmap/.github/actions/setup-relmap@<sha>
        with:
          version: "0.2.0"
          token: ${{ secrets.RELMAP_READ_TOKEN }}
      - id: decide
        run: |
          relmap decide --branch "$GITHUB_REF_NAME" --json > decide.json
          echo "releases=$(jq -c '[.decisions[] | select(.decision == "release")]' decide.json)" >> "$GITHUB_OUTPUT"

  release:
    needs: decide
    if: needs.decide.outputs.releases != '[]'
    strategy:
      matrix:
        release: ${{ fromJSON(needs.decide.outputs.releases) }}
    runs-on: ubuntu-latest
    environment: ${{ matrix.release.channel }}
    steps:
      - uses: actions/checkout@v4
      # Build and publish matrix.release.line at matrix.release.version,
      # then push matrix.release.tag.
```

`relmap export --target delivery` writes the same decisions as a
document of what should be live, with each delivery's build and one
total order across the lines, for a deploy that must respect it.

A workflow that releases from a pushed tag instead can hold the tag to
the changelog first, as relmap's own `release.yml` does: the tag must
be the latest sealed release of its line (`relmap latest --json`) and
the version files must agree (`relmap versions`).

### Previews

A pull request or `staging` build that carries changes no release
includes has no version of its own: `relmap version <component>`
presents `unknown` for it. Name such builds by the commit
(`pr-${{ github.event.number }}`, `${{ github.sha }}`) and keep the
changelog's versions for what `decide` releases.
