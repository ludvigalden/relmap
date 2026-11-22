# release-github

A composite action that makes one `release` decision of `relmap
decide` (from the release-plan action) a GitHub release, in two steps
on either side of [release-mint](../release-mint/README.md): `stage`
puts the built files and their `SHA256SUMS` on a draft release, and
`publish`, once the annotated tag is minted, publishes the draft. Run
them once per release, in the order release-plan gives them.

```yaml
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
- uses: ludvigalden/relmap/.github/actions/release-github@main
  with:
    step: publish
    release: ${{ toJSON(matrix.release) }}
    token: ${{ secrets.RELMAP_RELEASE_TOKEN || github.token }}
```

`RELMAP_RELEASE_TOKEN` is needed wherever the release commit's workflow
files differ from the default branch's: see [The release
token](#the-release-token).

`step` has no default, and any value but `stage` or `publish` fails
the step before it calls GitHub.

## What it does

**stage**

1. **Check.** `files` must hold every file of the decision's artifacts
   that go to the target (`publish[].files[].name` of the artifacts
   whose `targets` name it), and nothing that is no file of the release
   (the other artifacts' files may be there, so one download serves
   this step and release-mint). It writes
   their `SHA256SUMS`, in the format `sha256sum` writes, sorted by
   name, into `files` too.
2. **Stage.** It finds the draft release of the tag, or creates one
   (`<line> <version>`, at the build commit, a prerelease for a
   prerelease version), and uploads the files and `SHA256SUMS`. An
   asset already there with the right digest is kept; one with another
   digest, an upload that broke off, or an asset of no file of the
   release is replaced or removed, on the draft only.

**publish**

1. **Require the tag.** The release's annotated tag must exist (as
   release-mint makes it); its digest lines are what the release
   carries.
2. **Publish.** The draft's every asset must have the digest the tag
   lists, and `SHA256SUMS` must be the tag's lines for these files;
   then the draft becomes the release, and its assets are checked
   again.

The draft is staged before the tag is minted, so that the tag names
files already uploaded, and the tag is minted before the release is
published, because publishing a release whose tag does not exist makes
GitHub create a lightweight tag of its own.

## Running it again

Both steps can be run again after a failure anywhere; re-run the failed
jobs of the workflow run, which keeps the decisions it planned.

- Before the tag exists, a staging re-run uploads what the draft lacks.
- Once the tag exists, its digests are what the release carries. Either
  step accepts the tag only when it is annotated, points at
  `build_commit`, its first line is `tag_message` and it lists exactly
  the release's files; any other tag of that name fails the step
  before anything is changed. Files rebuilt with other digests do not
  replace draft assets the tag lists; when neither the files nor the
  draft hold what the tag lists, `stage` fails and the draft and tag are
  for a person to sort out.
- `publish` with a draft that does not carry what the tag lists fails
  without publishing: run `stage` again.
- A published release of the tag is never changed: either step
  succeeds when each asset's digest (GitHub's `digest`, or the
  downloaded asset's) is what the tag lists, and fails loudly when one
  is not.

## Inputs

| Input     | Default        | What it does                                                                                  |
| --------- | -------------- | --------------------------------------------------------------------------------------------- |
| `step`    |                | `stage` or `publish`                                                                          |
| `release` |                | one release or published decision (schema 3), as JSON                                         |
| `files`   |                | for `stage`, the directory of the built files                                                 |
| `target`  |                | the github-release target to publish to; by default the only one the artifacts name           |
| `token`   | `github.token` | writes the target repository's releases and tags; see [The release token](#the-release-token) |

The target names the repository (`target github kind=github-release
repo="owner/name"` in the map), which must hold the tag: release-mint
mints it in the workflow's own repository unless told otherwise. The
job needs `contents: write` on it; the workflow's own token has it only
for its own repository.

## The release token

GitHub refuses to create a release, a tag or a ref (HTTP 403,
"Resource not accessible by integration") at a commit whose
`.github/workflows` differ from the default branch's unless the token
may write workflows, and the workflow's own `GITHUB_TOKEN` never may,
whatever its `contents: write`. A release is built from its own
commit, so after any later workflow edit this is the common case.

The general answer is a GitHub App of your own: one App, installed on
the repositories that release, gives every run a token of its own that
expires within the hour, and nothing to rotate or tie to a person.

1. Create a GitHub App (_Settings → Developer settings → GitHub Apps_,
   for your account or an organization) with no webhook and the
   repository permissions _Contents: read and write_ and _Workflows:
   read and write_. Generate a private key.
2. Install it on the repositories that release.
3. In each of them (or once for an organization), store the App's ID as
   the Actions variable `RELMAP_RELEASE_APP_ID` and its private key as
   the Actions secret `RELMAP_RELEASE_APP_KEY`.
4. Mint the token before the release steps and pass it:

```yaml
- id: app-token
  if: vars.RELMAP_RELEASE_APP_ID != ''
  uses: actions/create-github-app-token@v2
  with:
    app-id: ${{ vars.RELMAP_RELEASE_APP_ID }}
    private-key: ${{ secrets.RELMAP_RELEASE_APP_KEY }}
    permission-contents: write
    permission-workflows: write
# ...
token: ${{ steps.app-token.outputs.token || secrets.RELMAP_RELEASE_TOKEN || github.token }}
```

A fine-grained personal access token with the same two permissions on
the repository, stored as the secret `RELMAP_RELEASE_TOKEN`, works as
well, at the cost of an expiry to renew and a person it belongs to.

On a 403 from such a call the step fails with one error naming the
cause and what to set up. Tell it which token it was given, and the
error says which one GitHub refused and what that one lacks:

```yaml
- name: Name the release token
  env:
    SOURCE: ${{ steps.app-token.outputs.token != '' && 'app' || secrets.RELMAP_RELEASE_TOKEN != '' && 'secret' || 'workflow' }}
  run: echo "RELMAP_RELEASE_TOKEN_SOURCE=$SOURCE" >>"$GITHUB_ENV"
```

## Testing

`test.sh` runs stage, release-mint and publish, in the order relmap's
publish job does, against the fake `gh` in
[`../release-lib/fakes`](../release-lib/README.md), which keeps
releases, assets, refs and tag objects in a directory and can fail a
chosen call: a fresh publish; a re-run after a failure in each step and
after a complete publish; an incomplete and a stray draft asset; files
rebuilt after the tag was minted (mint refuses them; the publish step
alone publishes the draft); a tag that points elsewhere, is lightweight
or carries another message; a published release with an asset of
another digest; the steps out of order (publish before stage or mint,
publish with no draft), a missing or unknown `step`, and GitHub
refusing the token (HTTP 403) the draft, the publish and the tag's ref. It runs each
case with and without GitHub's `digest` field.

```sh
.github/actions/release-github/test.sh
```
