# release-plan

A composite action that says what a pushed branch releases and which
of it this run may publish. It fetches the remote's tags, runs `relmap
decide --branch <branch> --json` and reads its `release` decisions; it
never builds, tags or publishes anything. relmap must be on `PATH`
(the setup-relmap action) and the checkout must hold the history
(`fetch-depth: 0`).

```yaml
- uses: actions/checkout@v7
  with:
    fetch-depth: 0
- uses: ludvigalden/relmap/.github/actions/setup-relmap@main
- id: plan
  uses: ludvigalden/relmap/.github/actions/release-plan@main
```

## Which releases this run publishes

A release decision names the commit its release is built from
(`build_commit`): the commit that sealed its release record, which can
be older than the commit the run is for when later work landed in the
same push. A run vouches only for its own commit, so a release is
publishable by it when

- its `build_commit` is the commit the run vouches for (the `sha`
  input, by default `GITHUB_SHA`), or
- decide reports `head_equivalent: true` for it and the commit decide
  ran at is the commit the run vouches for: `build_commit` is an
  ancestor of that commit and no path that differs between them reaches
  the release's line (as coverage judges the lines a commit reaches, a
  version file of the line included), so the run's own gate covers the
  tree that would be built, or
- its `build_commit` already has a successful run of the gating
  workflow (the `gate-workflow` input, by default the file
  `GITHUB_WORKFLOW_REF` names: this same workflow), which the action
  asks GitHub for.

A release workflow that a gate's completion starts (`workflow_run`)
runs on the default branch's newest commit, not the one the gate
passed: it gives the gate's commit as `sha` and the gate's file as
`gate-workflow`.

Any other release waits, with a warning naming the commit on which a
new run of the workflow must pass before a later run publishes it, or,
for a caller that runs no checks in CI, the run by hand that vouches
for the build commit (`gh workflow run relmap --ref <branch> -f
release=true -f sha=<build commit>`; see `verify-sha`). A
re-run is no substitute: it keeps the workflow ref the first run
resolved, so a run that failed because the released relmap was broken
fails again.

decide lists the releases of one line and channel in ascending version
order, and they must be published in that order: the first release of
a line and channel that waits holds back every later one of the same
line and channel, which wait too. Releases of other lines and channels
go ahead.

Each waiting release is named in the log and in the job summary
(`GITHUB_STEP_SUMMARY`) with why it waits, the commit it is built from
and the way out: start a new run of the gate's workflow on the release
commit, or publish the earlier release it waits behind first. A sealed
release record is never touched.

## Failures

The step fails, with decide's own stderr shown, when decide exits 1
(a decision is an `error`: uncovered commits, unreleased code, a
published version changed, a tag moved; each gets an annotation) or 3
(it could not decide). It also fails on a document whose `schema` is
not 3, the
contract this action reads: use the action from the same revision as
the relmap that decides.

## Inputs and outputs

| Input               | Default           | What it does                                                                                                                              |
| ------------------- | ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `branch`            | `github.ref_name` | the branch to decide for                                                                                                                  |
| `sha`               | `github.sha`      | the commit this run vouches for                                                                                                           |
| `verify-sha`        | empty             | `true`: `sha` was named by a person; it must be a full commit id on the first-parent history of the checked-out head, or the action fails |
| `gate-workflow`     | empty             | the workflow file whose green runs gate a commit                                                                                          |
| `token`             | `github.token`    | reads this repository's workflow runs (actions read)                                                                                      |
| `working-directory` | `.`               | the repository root holding `map/`                                                                                                        |

| Output            | What it holds                                                                                           |
| ----------------- | ------------------------------------------------------------------------------------------------------- |
| `releases`        | a JSON array of the release decisions to publish, in decide's order                                     |
| `count`           | how many `releases` holds; `'0'` when there is nothing to publish                                       |
| `waiting`         | a JSON array of the release decisions that wait for an older commit's gate, or behind another           |
| `published`       | a JSON array of decide's `published` decisions: each line and channel's current release, tagged already |
| `published-count` | how many `published` holds                                                                              |

Each decision is decide's object unchanged (`line`, `channel`,
`version`, `tag`, `build_commit`, `tag_message`, `order`, `components`
with each artifact's files and the targets it goes to), ready for a
build matrix and for the release actions.

## Published releases

decide also gives each line and channel's current release, already
tagged with the right identity at its release commit, as a `published`
decision with the same fields. The action passes them on in `published`
without a gate (nothing is built from them by default): give them to
[release-verify](../release-verify/README.md), which says which are
incomplete, so a pipeline can finish a publish that broke off after
the tag was minted.

The job needs `actions: read` for the runs query, and `contents: read`.

## Testing

`test.sh` runs the script against stubs of `relmap` and `gh` and a
local origin, with no network: nothing to release, a release at the
run's commit, one at an older commit with and without a green run, two
versions where the first waits, a `published` decision beside a release
and alone (no gate asked), a release at an older commit that decide reports
equivalent to the run's commit and one it reports changed, with
`head_equivalent` missing or decided at another commit, an `error` decision, decide failing to
decide, and a schema 2 document.

```sh
.github/actions/release-plan/test.sh
```
