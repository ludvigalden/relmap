# release-lib

What the release and deploy actions beside this directory share. It
is no action of its own: their scripts source it as
`$GITHUB_ACTION_PATH/../release-lib`, which a
`uses: ludvigalden/relmap/.github/actions/<action>@<ref>` checks out
with them.

| File          | What it holds                                                                                                                                                          |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `release.sh`  | annotations, digests, semantic-version order, reading one decision of `relmap decide` (schema 3)                                                                       |
| `github.sh`   | the GitHub API, the release's annotated tag (read and held to the decision: its digest lines, and its OCI manifest digest lines after them), releases and their assets |
| `npm.sh`      | the npm registry: integrity and dist-tags                                                                                                                              |
| `oci.sh`      | OCI registries through crane: digests, channel tags, OCI layout archives                                                                                               |
| `store.sh`    | object stores through `aws`, `gcloud` and `az`                                                                                                                         |
| `brew.sh`     | Homebrew taps through the contents API                                                                                                                                 |
| `deploy.sh`   | the deploy actions': running `relmap deploy`, its documents' schemas, a plan's environments, a GitHub environment's protection, a deployment's sources held to its tag |
| `test-lib.sh` | the tests' sample release, its built files, the deployment contract's published state, and the case runner                                                             |
| `fakes/`      | stand-ins for `gh`, `npm`, `crane`, `aws`, `gcloud`, `az`, `relmap` and `git`                                                                                          |

## The rules every publisher follows

- The release's annotated tag, minted by release-mint, is its
  commitment: a publisher refuses to send a file whose sha256 is not
  the one the tag lists, and refuses to run before the tag exists.
- Each target is the record of its own completeness: a publisher
  probes it, skips what is there with the right digest, publishes what
  is absent, and fails, before any write of its run, on what is there
  with another digest.
- A channel tag (an npm dist-tag, an OCI tag, a formula) never moves to
  a lower version: it stays, with a warning.
- A target kind no release action knows is reported and skipped, never
  guessed at.

## The fakes

Each fake keeps its state in a directory and appends each call to a
log, and fails a call whose command line matches a regular expression,
changing nothing:

| Fake                  | State                              | Failure                             |
| --------------------- | ---------------------------------- | ----------------------------------- |
| `gh`                  | `FAKE_GH_STATE`                    | `FAKE_GH_FAIL` over `METHOD PATH`   |
| `npm`                 | `FAKE_NPM_STATE`                   | `FAKE_NPM_FAIL` over `npm ARGS`     |
| `crane`               | `FAKE_CRANE_STATE`                 | `FAKE_CRANE_FAIL` over `crane ARGS` |
| `aws`, `gcloud`, `az` | `FAKE_STORE_STATE`                 | `FAKE_STORE_FAIL` over `CLI ARGS`   |
| `relmap`              | `FAKE_RELMAP_CONTRACT` (read only) | `FAKE_RELMAP_SCENARIO`              |
| `git`                 | `FAKE_GIT_HEAD`, `FAKE_GIT_TIP`    | `FAKE_GIT_FAIL` over `git ARGS`     |

`gh` also serves a repository's deployment environments
(`GET repos/{repo}/environments/{name}`, from `environments.json`).
`relmap` answers `relmap deploy plan|probe|apply --json` only: it
replays the contract documents of
[`../deploy-lib/contract`](../deploy-lib/contract), relmap's
`tests/fixtures/contract/deploy`, as relmap prints them, or a
document derived from one, as the scenario `FAKE_RELMAP_SCENARIO`
names (the table is in the fake's header), and refuses any other verb
and any flag the deploy verb does not take. As relmap does, it refuses
a `--to` without exactly one `--env` (exit 2), probes when a plan has
neither `--live` nor `--no-probe`, limits a plan with `--env` to those
environments and lists the ones they promote from with `apply: false`
(needing their `live-<env>.json` with `--live`), holds `apply` to the
plan's branch tip through `git ls-remote` (`RELMAP-DEP020`;
`--allow-behind` skips it) and to the plan's build (`RELMAP-DEP013`),
and prints its diagnostics as relmap renders them (`error[CODE]:
MESSAGE`, then `  --> ID`), in relmap's words. `git` answers `fetch`,
`rev-parse HEAD` and `ls-remote [--] REMOTE refs/heads/BRANCH` (the tip
`FAKE_GIT_TIP` names, else `FAKE_GIT_HEAD`), and refuses the rest.

They answer the commands the scripts run, with the output shapes and
error lines of the real tools: npm 10's `--json` errors and gcloud
570's not-found line as observed against the public registry and a
public bucket, the others as their documentation gives them. `test-lib.sh`
refuses to run when a fake is not executable, so a real tool on `PATH`
can never answer in its place.

Run every action's tests:

```sh
for t in .github/actions/*/test.sh; do "$t" || echo "FAILED: $t"; done
```
