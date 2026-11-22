# release-verify

A composite action that probes every target of one or more release
decisions of `relmap decide`, read-only, and says whether each release
is complete. Give it release-plan's `published` output, each line and
channel's current release, to find a release whose publish broke off
after its tag was minted: decide then calls it `published`, and plans
no `release` for it any more.

```yaml
- id: verify
  uses: ludvigalden/relmap/.github/actions/release-verify@main
  with:
    releases: ${{ needs.plan.outputs.published }}
```

## What complete means

Every target is held to the release's annotated tag (its digest lines):

| Kind             | Complete when                                                                                                                         |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `github-release` | the release is published (not a draft) with exactly the assets the tag lists, at its digests, and `SHA256SUMS`                        |
| `npm-registry`   | `<package>@<version>` is in the registry, its tarball (`npm pack`) has the tag's sha256, and every channel tag points at it or higher |
| `oci-registry`   | `REF:<version>` is the manifest digest the tag lists, and every channel tag points at its digest or at a higher version's             |
| `object-store`   | every object is there with `sha256` metadata equal to the tag's                                                                       |
| `homebrew-tap`   | the formula is of a higher version, or of this one with every file's sha256 in it                                                     |

A target that receives no files of the release (its artifacts are
source tags, or name no files) gets the tag alone, and is complete once
the tag is minted; nothing else is probed for it.

A target that lacks something is **missing**: a publish adds it. A
target holding something else (a published GitHub asset, an npm
tarball or an object of another digest) is a **conflict**: a publish
would refuse it, so the step fails, after writing its outputs. A
release whose tag is not minted misses every target. A probe that
cannot ask its target (an error other than not-found) fails the step
with no outputs: there is no verdict without a probe. A target of a kind
no release action knows is reported with a warning, left out of
`complete`, and listed in `unverified`.

The OCI registry is held to the manifest digest of the image's layout
archive, which release-mint lists in the tag's third block (`oci
sha256:DIGEST  FILE`): a version tag at another manifest is a
conflict. A tag minted before release-mint wrote those lines lists
none, and the version tag is then checked for presence only, which the
step says.

## Finishing a release

A pipeline rebuilds and publishes again only the releases in
`incomplete`: build each from its `build_commit`, then run release-mint
and the publishers as for a new release. Every one of them is
idempotent, and their digest checks refuse a rebuild that is not the
minted build, byte for byte. Where the GitHub release is the store of
the built files (a draft holds them), no rebuild is needed: run
release-github's `publish` step.

## Inputs and outputs

| Input             | Default                | What it does                                                               |
| ----------------- | ---------------------- | -------------------------------------------------------------------------- |
| `releases`        |                        | one decision (schema 3), or a JSON array of them                           |
| `repository`      | `github.repository`    | the repository holding the tags                                            |
| `token`           | `github.token`         | reads the tags and the github-release targets' releases (`contents: read`) |
| `tap-token`       | `token`                | reads the homebrew-tap repositories                                        |
| `homebrew-path`   | `Formula/<formula>.rb` | as release-homebrew's `path`                                               |
| `homebrew-branch` | the tap's default      | as release-homebrew's `branch`                                             |

| Output       | What it holds                                                                           |
| ------------ | --------------------------------------------------------------------------------------- |
| `complete`   | `true` when every known target of every decision is complete                            |
| `missing`    | a JSON array of the names of the targets that miss something                            |
| `incomplete` | a JSON array of the decisions that are not complete, each with `missing` (target names) |
| `conflicts`  | a JSON array of the names of the targets that hold something else                       |
| `unverified` | a JSON array of the names of targets of unknown kinds                                   |

The other kinds' credentials are the publishers': npm's `.npmrc`,
crane's docker config, the clouds' logins (see each publisher's README);
only reads are made. A token with `contents: read` does not see draft
releases, so a draft reads as no release: missing either way.

## Testing

`test.sh` publishes the sample release of
[`../release-lib`](../release-lib/README.md) to every target with the
release actions and their fakes, then probes: everything complete (the
unknown kind unverified, nothing written); each target missing one
piece (a draft, an older formula, an absent object, an older dist-tag,
an absent npm version, an absent OCI channel tag); a tap and a dist-tag
at a higher version (complete); an object, a published GitHub asset, an
npm tarball and an OCI version tag of another digest (conflicts, the
step fails); a tag without OCI lines (the image checked for presence); a
published release beside one whose tag is not minted; a release of
no files (a source tag) before and after its tag is minted; probes of
GitHub, npm, crane, S3 and Cloud Storage that fail (the step fails, no
verdict); no decisions; a `none` decision.

```sh
.github/actions/release-verify/test.sh
```
