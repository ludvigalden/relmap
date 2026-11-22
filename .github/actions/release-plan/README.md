# release-plan

A composite action that says what a pushed branch releases and which
of it this run may publish. It fetches the remote's tags, runs `relmap
decide --branch <branch> --json` and reads its `release` decisions; it
never builds, tags or publishes anything. relmap must be on `PATH`
(the setup-relmap action) and the checkout must hold the history
(`fetch-depth: 0`).

```yaml
- uses: actions/checkout@v4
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

- its `build_commit` is the run's commit (`GITHUB_SHA`), or
- its `build_commit` already has a successful run of this same
  workflow (the file `GITHUB_WORKFLOW_REF` names), which the action
  asks GitHub for.

Any other release waits, with a warning naming the commit whose run of
the workflow must be re-run (or run) before a later run publishes it.

decide lists the releases of one line and channel in ascending version
order, and they must be published in that order: the first release of
a line and channel that waits holds back every later one of the same
line and channel, which wait too. Releases of other lines and channels
go ahead.

## Failures

The step fails, with decide's own stderr shown, when decide exits 1
(a decision is an `error`: uncovered commits, a published version
changed, a tag moved; each gets an annotation) or 3 (it could not
decide). It also fails on a document whose `schema` is not 2, the
contract this action reads: use the action from the same revision as
the relmap that decides.

## Inputs and outputs

| Input               | Default           | What it does                                         |
| ------------------- | ----------------- | ---------------------------------------------------- |
| `branch`            | `github.ref_name` | the branch to decide for                             |
| `token`             | `github.token`    | reads this repository's workflow runs (actions read) |
| `working-directory` | `.`               | the repository root holding `map/`                   |

| Output     | What it holds                                                                                 |
| ---------- | --------------------------------------------------------------------------------------------- |
| `releases` | a JSON array of the release decisions to publish, in decide's order                           |
| `count`    | how many `releases` holds; `'0'` when there is nothing to publish                             |
| `waiting`  | a JSON array of the release decisions that wait for an older commit's gate, or behind another |

Each decision is decide's object unchanged (`line`, `channel`,
`version`, `tag`, `build_commit`, `tag_message`, `components` with
what each artifact publishes and where), ready for a build matrix and
for the release-github action.

The job needs `actions: read` for the runs query, and `contents: read`.

## Testing

`test.sh` runs the script against stubs of `relmap` and `gh` and a
local origin, with no network: nothing to release, a release at the
run's commit, one at an older commit with and without a green run, two
versions where the first waits, an `error` decision, decide failing to
decide, and a schema 1 document.

```sh
.github/actions/release-plan/test.sh
```
