# release-mint

A composite action that creates the annotated tag of one release
decision of `relmap decide` at its `build_commit`. The tag is the
release's commitment: it is created after the build and after what can
be staged privately (the GitHub draft), and before anything is
published anywhere, and every publisher reads it and refuses files it
does not list.

```yaml
- uses: ludvigalden/relmap/.github/actions/release-mint@main
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
    token: ${{ secrets.RELMAP_RELEASE_TOKEN || github.token }}
```

The workflow's own token cannot mint a tag at a commit whose workflow
files differ from the default branch's: see [The release
token](#the-release-token).

## The tag

- Name: the decision's `tag`; object: its `build_commit`.
- Message: `tag_message` on the first line, a blank line, then the
  `sha256sum` lines of every file of the release (all artifacts, all
  platforms), sorted by name; then, when the release has OCI image
  layout archives (`*.oci.tar`), a blank line and one
  `oci sha256:DIGEST  FILE` line per archive, the digest of the one
  manifest its `index.json` names, sorted by name:

  ```text
  blake3:…

  0b9c…  tern-1.4.0-aarch64-apple-darwin.tar.gz
  7d1e…  tern-1.4.0-x86_64-unknown-linux-gnu.tar.gz
  a4f2…  tern-api-1.4.0.oci.tar
  c8e0…  tern-runtime-1.4.0.tgz

  oci sha256:5e3a…  tern-api-1.4.0.oci.tar
  ```

A release of no files (its artifacts are source tags, or name no
files) gets the `tag_message` line alone: the tag is all it publishes,
and `files` is an empty directory.

`git cat-file tag <tag>` shows what was released, and the GitHub
release's `SHA256SUMS` is the same lines as the second block for its
own files. The manifest digest is what release-oci pushes the image
as, what release-verify holds the registry's version tag to, and what
`relmap deploy` pins a deployment's image by
(`REGISTRY/REPOSITORY@sha256:…`), never by its mutable tag. Readers of
the digest lines (`tag_read` in [`../release-lib`](../release-lib/README.md))
read the second block only. The grammar is relmap's `relmap.tag`, frozen with the deployment
contract in relmap's `tests/fixtures/contract/deploy/tag-grammar.txt`.

An archive named `*.oci.tar` that is no OCI image layout of one
manifest fails the step before anything is written.

It is written through the Git database API: `POST git/tags` makes the
tag object, then `POST git/refs` the ref, which fails when the ref
exists, so a tag made meanwhile by anyone is never taken over.

## Running it again

- No tag yet: it is minted. A stray tag object from a run that failed
  before its ref is harmless; the re-run makes another.
- A tag of that name exists: it is accepted only when it is annotated,
  peels to `build_commit`, its first line is `tag_message`, its digest
  lines equal those of `files`, and its OCI lines those of the
  archives; the step then changes nothing. A tag minted before
  release-mint wrote OCI lines (it has none) is accepted with a
  warning: it is never rewritten, and `relmap deploy` refuses to deploy
  its image (`tag-incomplete`).
  Anything else fails the step without writing: a lightweight tag,
  another commit, another message, another list of files, or files
  rebuilt with other digests (a build that is not reproducible cannot
  be published under a tag minted from another one).
- A `published` decision is accepted the same way; with no tag at all,
  the step fails (decide read other tags than the repository has).

## Inputs and outputs

| Input        | Default             | What it does                                                                                                               |
| ------------ | ------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `release`    |                     | one release or published decision (schema 3), as JSON                                                                      |
| `files`      |                     | the directory holding exactly every file of the release                                                                    |
| `repository` | `github.repository` | the repository to mint in, the one holding the build commit                                                                |
| `token`      | `github.token`      | writes the repository's contents and, for most release commits, its workflows: see [The release token](#the-release-token) |

`files` must hold exactly the release's files, no more and no fewer; a
`SHA256SUMS` there (release-github's `stage` writes one) is ignored.

| Output    | What it holds                                     |
| --------- | ------------------------------------------------- |
| `tag`     | the tag's name                                    |
| `created` | `true` when this run created it, else `false`     |
| `sums`    | the sha256sum lines the tag lists, sorted by name |
| `oci`     | the `oci sha256:DIGEST  FILE` lines it lists      |

## The release token

GitHub refuses to create a draft release (HTTP 403, "Resource not
accessible by integration") at a commit whose `.github/workflows`
differ from the default branch's unless the token may write workflows,
and the workflow's own `GITHUB_TOKEN` never may, whatever its
`contents: write`. A release is built from its own commit, so after
any later workflow edit this is the common case. The annotated tag and
its ref at such a commit were accepted with each of these tokens; the
steps that create them still explain a 403 the same way, should GitHub
refuse them too.

The general answer is a GitHub App of your own: one App, installed on
the repositories that release, gives every run a token of its own that
expires within the hour, and nothing to rotate or tie to a person.

1. Create it with [`.github/app/create.sh`](../../app/README.md):
   one browser confirmation makes an App with these permissions and
   stores its ID as the Actions variable `RELMAP_APP_ID` and its key as
   the secret `RELMAP_APP_KEY`.
2. Install it on the repositories that release.
3. Mint the token before the release steps and pass it:

```yaml
- id: app-token
  if: vars.RELMAP_APP_ID != ''
  uses: actions/create-github-app-token@v2
  with:
    app-id: ${{ vars.RELMAP_APP_ID }}
    private-key: ${{ secrets.RELMAP_APP_KEY }}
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

`test.sh` runs the script against the fake `gh` of
[`../release-lib/fakes`](../release-lib/README.md) with the sample
release there: a fresh mint listing all five files of four artifacts; a
re-run once minted; a re-run after the tag object or the ref fails; a
rebuild with other digests; a missing file; a `SHA256SUMS` beside the
files; a lightweight tag, one at another commit, one with another
message and one listing other files; a tag minted before the OCI
lines, one listing another manifest digest, one with a line after the
digests that is no OCI line, and an `*.oci.tar` that is no layout; a
`published` decision with and without its tag; a `none` decision; GitHub refusing the token (HTTP 403) the tag object and the ref; a release
of no files (a source tag), minted, run again, with a stray file beside it, and a release with
files against its tag.

```sh
.github/actions/release-mint/test.sh
```
