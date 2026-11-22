# release-oci

A composite action that pushes the `oci-image` artifacts of one release
decision of `relmap decide` to the `oci-registry` targets they go to,
with [crane](https://github.com/google/go-containerregistry/tree/main/cmd/crane),
once [release-mint](../release-mint/README.md) has minted the release's
tag.

```yaml
- uses: imjasonh/setup-crane@v0.4
- uses: docker/login-action@v3
  with:
    registry: ghcr.io
    username: ${{ github.actor }}
    password: ${{ github.token }}
- uses: ludvigalden/relmap/.github/actions/release-oci@main
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
```

## The artifact

Each `oci-image` file is an OCI image layout archive (`*.oci.tar`)
the caller built, such as `docker buildx build --output
type=oci,dest=tern-api-1.4.0.oci.tar`. Its `index.json` must name one
manifest (an image, or the image index of a multi-platform build);
that manifest's digest is the image's identity, and the archive's
sha256 must be the one the release's tag lists.

## Install and auth

crane must be on `PATH`: `imjasonh/setup-crane` installs it (and logs
it in to ghcr.io with the workflow token). crane reads its credentials
from the docker config, so any login that writes it works:

- ghcr.io: `docker/login-action` with `github.token` and the job's
  `packages: write`;
- Amazon ECR: `aws-actions/configure-aws-credentials` (OIDC, the job's
  `id-token: write`) then `aws-actions/amazon-ecr-login`;
- Google Artifact Registry: `google-github-actions/auth` (workload
  identity federation) then `docker/login-action` with the access
  token, or `gcloud auth configure-docker`;
- Azure Container Registry: `azure/login` (OIDC) then `az acr login`.

## What it does

For each artifact of kind `oci-image` going to an `oci-registry` target
(all of them, or the one `target` names), with `REF` the target's
`registry/repository`:

1. **Before any write**, for every artifact: the archive's sha256 must
   be the tag's; the layout is unpacked and the manifest digest read
   from `index.json` (its blob is checked to have that digest); then
   `crane digest REF:<version>`: absent (`MANIFEST_UNKNOWN`,
   `NAME_UNKNOWN`, 404) means push; the same digest means pushed
   already, skip; another digest fails the step, and nothing is pushed.
2. **Push** what is absent: `crane push <layout> REF:<version>`, and
   the digest crane reports must be the layout's.
3. **Channel tags.** Each of the target's `channel_tags` is pointed at
   the digest with `crane tag REF@<digest> <tag>`, unless it points at
   a higher version today (its digest is that of a version tag of the
   repository above this one, from `crane ls`): then it stays, with a
   warning.

An artifact of another kind going to an oci-registry target, and a
target of a kind no release action knows, are reported with a warning
and skipped.

## Running it again

The registry is the record: a re-run skips a version tag at the same
digest, pushes one that is absent and points the channel tags that do
not point at the version yet; a failed push or tag is finished by
running the step again. A version tag at another digest is never moved:
the step fails, for a person to sort out.

## Inputs

| Input        | Default             | What it does                                                  |
| ------------ | ------------------- | ------------------------------------------------------------- |
| `release`    |                     | one release or published decision (schema 3), as JSON         |
| `files`      |                     | the directory holding the layout archives (others may be too) |
| `target`     |                     | the oci-registry target; by default every one                 |
| `repository` | `github.repository` | the repository holding the release's tag                      |
| `token`      | `github.token`      | reads the tag (`contents: read`)                              |

## Testing

`test.sh` runs the script against the fake `crane` and `gh` of
[`../release-lib/fakes`](../release-lib/README.md): a fresh push with
both channel tags; a re-run once pushed; a re-run after the push and
after a channel tag fail; the registry holding another build (refused,
no writes); a patch release while `latest` and `1` point at a higher
version (skipped with a warning), then a higher one that moves them; an
unknown target kind (reported, skipped); and the checks before any
write: the tag not minted, a rebuild the tag does not list, a layout of
two manifests, no OCI target.

```sh
.github/actions/release-oci/test.sh
```
