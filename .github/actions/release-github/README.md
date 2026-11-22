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
- uses: ludvigalden/relmap/.github/actions/release-mint@main
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
- uses: ludvigalden/relmap/.github/actions/release-github@main
  with:
    step: publish
    release: ${{ toJSON(matrix.release) }}
```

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

| Input     | Default        | What it does                                                                        |
| --------- | -------------- | ----------------------------------------------------------------------------------- |
| `step`    |                | `stage` or `publish`                                                                |
| `release` |                | one release or published decision (schema 3), as JSON                               |
| `files`   |                | for `stage`, the directory of the built files                                       |
| `target`  |                | the github-release target to publish to; by default the only one the artifacts name |
| `token`   | `github.token` | writes the target repository's releases and reads its tags                          |

The target names the repository (`target github kind=github-release
repo="owner/name"` in the map), which must hold the tag: release-mint
mints it in the workflow's own repository unless told otherwise. The
job needs `contents: write` on it; the workflow's own token has it only
for its own repository.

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
publish with no draft) and a missing or unknown `step`. It runs each
case with and without GitHub's `digest` field.

```sh
.github/actions/release-github/test.sh
```
