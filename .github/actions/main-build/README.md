# main-build

The scripts of the reusable workflow
[`main-build.yml`](../../workflows/main-build.yml), which builds a
tool's default branch once and publishes the build for the sessions that
follow it, so that none of them compiles it.

A repository calls it from a file of its own:

```yaml
# .github/workflows/main-build.yml
name: main-build

on:
  push:
    branches: [main]
    # What the program is built from. Each later line takes out of, or
    # puts back into, what the lines before it matched.
    # Search for include_str!, include_dir!, go:embed and build.rs first.
    paths: ["**", "!**.md", "!changelog/**", "!tests/**", "tools/tern/help/**"]
  workflow_dispatch:

permissions: {}

jobs:
  main:
    uses: ludvigalden/relmap/.github/workflows/main-build.yml@<full commit>
    permissions:
      contents: write # the prerelease main-build, by the publish job alone
      actions: read # the minutes its runs have used
    with:
      runner-label: ${{ vars.RUNNER_LABEL }}
      minutes-a-month: "500" # what a private repository may spend
      tool: tern
      component: tools/tern
      build: |
        cargo build --release --locked -p tern
        cp "$CARGO_TARGET_DIR/release/tern" "$OUT/"
      check: tern --help >/dev/null
```

- **`paths`** must keep every file the program embeds, a `.md` included
  (`tools/tern/help/**` above): a file left out by mistake leaves the
  build stale with nothing said. A program that embeds its changelog
  or reads its version from it keeps `changelog/**` too; `map/**` stays
  everywhere, since it pins the compiler. A reader that asks whether
  main is ahead goes by the same list.
- The caller sets no `concurrency`: the workflow has its own, and
  `cancel-in-progress` would cut off the publishing.
- **`build`** gets the tools the map pins (`cargo`, `go`) first on
  `PATH`, `RELMAP_BIN`, and `PRESENTED`: the version relmap presents,
  with the commit as build metadata and no leading `v`, for a program
  that takes its version at link time
  (`go build -ldflags "-X main.version=v$PRESENTED"`). It writes plain files into `$OUT`, one of them
  the program `tool` names.
- **`version`** is the command that prints the version
  (`<tool> --version`), **`check`** the tool's own cheap check. Both run
  the programs unpacked from the archive.
- No secret is passed, and none is needed.
- A private repository runs nothing unless `runner-label` is
  `ubicloud-standard-<cores>`. Empty, the runners are GitHub's; any other
  label fails the build of a public repository.
- One tool a repository: there is one `main.json`.

A push builds and publishes. A run by hand, of any branch, builds and
publishes nothing. While one run builds, the newest push waits and those
between are dropped (GitHub shows them as cancelled): the one that waits
holds their changes. To build a commit again after a failure, re-run its
run, the newest push's only: re-running an older one takes the place of a
push that waits. A commit that is published is not published again; a bad
build is replaced by the next commit.

## What it costs

`minutes-a-month` is the limit: the runner minutes the workflow may use
in any 30 days, whatever used them. A push that finds them used builds
nothing, with a warning on its run and a note in `main-failed.json`,
until older runs have left the 30 days. A repository that is not public must give one.

- The run that reaches the limit still ends, in 35 minutes at most, and
  each push after it costs a minute, the first of them two.
- A run by hand and a second attempt are a person's decision: they count
  and are not held back.
- Another file, or the same one renamed, is another workflow to GitHub
  and starts at nothing.
- A second attempt counts from the day of the first.

`budget.sh` reads the minutes from the list of runs, to within some two
minutes a run. By the jobs of every run, from a checkout of relmap:

```sh
.github/actions/main-build/minutes.sh 7 OWNER/REPO...   # the last 7 days
```

## What a reader finds

The prerelease `main-build` holds:

| File                                              | What it is                                                                      |
| ------------------------------------------------- | ------------------------------------------------------------------------------- |
| `main.json`                                       | the current build                                                               |
| `<tool>-main-<commit, 12 digits>-<triple>.tar.gz` | the current build's programs, at the archive's top level, and the two before it |
| `main-failed.json`                                | why a commit has no build, only while the newest has none                       |

`main.json`: `schema` (1), `tool`, `commit`, `version` (as the tool
prints it, for people: do not parse it), `release`, `file`, `sha256`, `time`, `run`, and `previous`,
the older builds that are kept, newest first, each with the same fields
but `schema`, `tool` and `previous`.

`main-failed.json`: `schema` (1), `tool`, `commit`, `time`, `run` and
`step`: `build` or `publish`, which failed, or `limit`: the minutes are
used up, and no push from `commit` on is built until older runs have left
the 30 days. That is written once, not at every push, and goes with the
next build published: the pause itself may have ended before.

Rules for a reader:

- **Take the build only when `release` is at least the latest release**;
  else take the release. `release` is the newest release the commit
  contains, `null` for none. A build that failed, or merges that build
  nothing, can leave the build older than a release.
- **Read the commit from `main.json`, never from the tag.** The tag is
  made once, on a commit of its own outside main's history, and never
  moves: a tag that moves makes
  `git fetch --tags` fail in every clone that has it.
- **Check `sha256`** before unpacking, and keep what is installed when it
  differs.
- **`main.json` can be missing.** GitHub replaces no asset in one call,
  so the old one is deleted and the new one renamed; a run cut off
  between the two leaves none until the next. On a 404 try again after
  some seconds, then keep what is installed, or with nothing installed
  take the release.
- **Main ahead of `main.json` is no fault by itself**: some merges build
  nothing. `main-failed.json` says when a build failed or the minutes are
  used up. A runner that dies, or a
  run cancelled by hand, leaves none.
- Any other file is what a run that was cut off left; the next that
  publishes clears it.

## What it does

- **`build.sh`** runs in a job that may only read the repository. It runs
  the build script, packs `$OUT`, runs the version command and the check
  on the programs unpacked from the archive, refuses a program whose
  version names another commit (`+g` and 12 digits), and writes `build.json` beside the archive. The files
  go to the publish job through [release-files](../release-files/README.md).
- **`publish.sh`** runs in a job that may write contents and runs none of
  the repository's scripts. The build's files are unpacked there before
  the scripts are fetched, by a `tar` that writes nothing outside the
  workspace, so that code which got into the build reaches nothing that
  holds the token. It uploads the archive, then the manifest as
  `main.next.json`, holds both to the digest GitHub received, switches
  the manifest, and deletes the builds past three. It never goes back to
  an older commit, unless main itself was put back, and it finishes what a run that was cut off left.

What a build trusts is what its lock files name: a dependency that turns
bad can put what it likes into the published program, and into the cache
of compiled dependencies, which outlives its removal. Then raise the
number in the cache key, or delete the repository's caches.

`test.sh` runs both without GitHub: `.github/actions/main-build/test.sh`.
