# release-github

A composite action that publishes one `release` decision of `relmap
decide` (from the release-plan action) as a GitHub release: the built
files and their `SHA256SUMS` as assets, and the annotated tag of the
release at its build commit. Run it once per release, in the order
release-plan gives them.

```yaml
- uses: ludvigalden/relmap/.github/actions/release-github@main
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
```

## What it does

1. **Check.** `files` must hold exactly the files the decision's
   artifacts deliver to the target (`publish[].files[].name`), no more
   and no fewer. It writes their `SHA256SUMS`, in the format
   `sha256sum` writes, sorted by name.
2. **Stage.** It finds the draft release of the tag, or creates one
   (`<line> <version>`, at the build commit), and uploads the files and
   `SHA256SUMS`. An asset already there with the right digest is kept;
   one with another digest, an upload that broke off, or an asset of no
   file of the release is replaced or removed, on the draft only.
3. **Mint.** It creates the annotated tag at `build_commit`, with the
   message `tag_message`, a blank line, and the `SHA256SUMS` lines.
4. **Publish.** It turns the draft into the release, and checks every
   asset of it against the tag's digests.

The tag is minted before the release is published because publishing a
release whose tag does not exist makes GitHub create a lightweight tag
of its own.

## Running it again

Every step can be run again after a failure in any of them; re-run the
failed jobs of the workflow run, which keeps the decisions it planned.

- Before the tag exists, a re-run uploads what the draft lacks and goes
  on.
- Once the tag exists, its digests are what the release carries. A
  re-run accepts the tag only when it is annotated, points at
  `build_commit` and its first line is `tag_message`; any other tag of
  that name fails the step before anything is changed. Files rebuilt
  with other digests do not replace draft assets the tag lists; when
  neither the files nor the draft hold what the tag lists, the step
  fails and the draft and tag are for a person to sort out.
- A published release of the tag is never changed: the step succeeds
  when each asset's digest (GitHub's `digest`, or the downloaded
  asset's) is what the tag lists, and fails loudly when one is not.

The tag's annotation records what was released: `git cat-file tag
<tag>` shows the same digest list as the release's `SHA256SUMS`.

## Inputs

| Input     | Default        | What it does                                                                        |
| --------- | -------------- | ----------------------------------------------------------------------------------- |
| `release` |                | one release decision, as JSON                                                       |
| `files`   |                | the directory of the built files                                                    |
| `target`  |                | the github-release target to publish to; by default the only one the artifacts name |
| `token`   | `github.token` | writes the target repository's releases and tags                                    |

The target names the repository (`target github kind=github-release
repo="owner/name"` in the map). The job needs `contents: write` on
it; the workflow's own token has it only for its own repository.

## Testing

`test.sh` runs the whole flow against `fake-gh`, a stand-in for `gh
api` that keeps releases, assets, refs and tag objects in a directory
and can fail a chosen call: a fresh publish; a re-run after a failure
in each step and after a complete publish; an incomplete and a stray
draft asset; files rebuilt after the tag was minted; a tag that points
elsewhere, is lightweight or carries another message; and a published
release with an asset of another digest. It runs each case with and
without GitHub's `digest` field.

```sh
.github/actions/release-github/test.sh
```
