# release-lib

What the release actions beside this directory share. It is no action
of its own: their scripts source it as `$GITHUB_ACTION_PATH/../release-lib`,
which a `uses: ludvigalden/relmap/.github/actions/<action>@<ref>`
checks out with them.

| File          | What it holds                                                                                          |
| ------------- | ------------------------------------------------------------------------------------------------------ |
| `release.sh`  | annotations, digests, semantic-version order, reading one decision of `relmap decide` (schema 3)       |
| `github.sh`   | the GitHub API, the release's annotated tag (read and held to the decision), releases and their assets |
| `npm.sh`      | the npm registry: integrity and dist-tags                                                              |
| `oci.sh`      | OCI registries through crane: digests, channel tags, OCI layout archives                               |
| `store.sh`    | object stores through `aws`, `gcloud` and `az`                                                         |
| `brew.sh`     | Homebrew taps through the contents API                                                                 |
| `test-lib.sh` | the tests' sample release, its built files, and the case runner                                        |
| `fakes/`      | stand-ins for `gh`, `npm`, `crane`, `aws`, `gcloud` and `az`                                           |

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

| Fake                  | State              | Failure                             |
| --------------------- | ------------------ | ----------------------------------- |
| `gh`                  | `FAKE_GH_STATE`    | `FAKE_GH_FAIL` over `METHOD PATH`   |
| `npm`                 | `FAKE_NPM_STATE`   | `FAKE_NPM_FAIL` over `npm ARGS`     |
| `crane`               | `FAKE_CRANE_STATE` | `FAKE_CRANE_FAIL` over `crane ARGS` |
| `aws`, `gcloud`, `az` | `FAKE_STORE_STATE` | `FAKE_STORE_FAIL` over `CLI ARGS`   |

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
