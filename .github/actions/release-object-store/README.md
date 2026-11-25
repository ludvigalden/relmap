# release-object-store

A composite action that uploads the objects of one release decision's
`object-store` targets, once [release-mint](../release-mint/README.md)
has minted the release's tag. Each object is a file of the release
stored at its key under the target's url, with the file's SHA-256 as
the object's `sha256` metadata. Nothing is ever overwritten.

```yaml
- uses: aws-actions/configure-aws-credentials@v6
  with:
    role-to-assume: arn:aws:iam::123456789012:role/tern-release
    aws-region: eu-north-1
- uses: ludvigalden/relmap/.github/actions/release-object-store@main
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
```

## Stores and auth

The url's scheme picks the cloud's own CLI, already on GitHub's hosted
runners; its credentials come from the job, best through OIDC (the
job's `id-token: write`):

| url                                                      | CLI                                                     | login                                   |
| -------------------------------------------------------- | ------------------------------------------------------- | --------------------------------------- |
| `s3://BUCKET/PREFIX`                                     | `aws s3api head-object` / `put-object`                  | `aws-actions/configure-aws-credentials` |
| `gs://BUCKET/PREFIX`                                     | `gcloud storage objects describe` / `cp`                | `google-github-actions/auth`            |
| `https://ACCOUNT.blob.core.windows.net/CONTAINER/PREFIX` | `az storage blob show` / `upload` (`--auth-mode login`) | `azure/login`                           |

An object's key is appended to the url's prefix. Any other url fails
the step.

## What it does

1. **Before any upload**, every object's file must be one the target's
   artifacts deliver and must have the sha256 the release's tag lists;
   then each object is probed (`head-object`, `objects describe --raw`,
   `blob show`):
   - absent: to upload;
   - present with `sha256` metadata equal to the file's: uploaded
     already, skipped;
   - present with another `sha256`, or with none (nothing says what it
     is): the step fails, and nothing is uploaded.
2. **Upload** what is absent, create-only, so an object that appears
   between the probe and the upload is kept and fails the step:
   `put-object --if-none-match '*' --metadata sha256=…`, `storage cp
--if-generation-match=0 --custom-metadata=sha256=…`, `blob upload
--if-none-match '*' --metadata sha256=…`. Each object is read back
   and its `sha256` checked.

A target of a kind no release action knows is reported with a warning
and skipped.

## Running it again

The stores are the record: a re-run skips every object uploaded with
the right digest and uploads the rest. An object with another digest is
never replaced by a re-run; a person decides what it is.

## Inputs

| Input        | Default             | What it does                                          |
| ------------ | ------------------- | ----------------------------------------------------- |
| `release`    |                     | one release or published decision (schema 3), as JSON |
| `files`      |                     | the directory holding the files (others may be there) |
| `target`     |                     | the object-store target; by default every one         |
| `repository` | `github.repository` | the repository holding the release's tag              |
| `token`      | `github.token`      | reads the tag (`contents: read`)                      |

## Testing

`test.sh` runs the script against the fake `aws`, `gcloud`, `az` and
`gh` of [`../release-lib/fakes`](../release-lib/README.md), with the
sample release's objects in an S3, a Cloud Storage and an Azure store:
a fresh upload, create-only in each; a re-run once uploaded; a re-run
after an upload fails in each cloud; an object of another digest and
one with no digest (refused, no writes); one that appears between the
probe and the upload (kept, the step fails); an unknown target kind
(reported, skipped); and the checks before any write: the tag not
minted, a rebuild the tag does not list, an unknown url scheme, an
object of a file the target does not get; and the `target` input.

The gcloud fake's not-found message is the one gcloud 570 printed
against a public bucket; the aws and az fakes follow their CLIs'
documentation.

```sh
.github/actions/release-object-store/test.sh
```
