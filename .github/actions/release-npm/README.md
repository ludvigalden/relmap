# release-npm

A composite action that publishes the `npm-tarball` artifacts of one
release decision of `relmap decide` to the `npm-registry` targets they
go to, once [release-mint](../release-mint/README.md) has minted the
release's tag.

```yaml
- uses: actions/setup-node@v4
  with:
    node-version: 22
    registry-url: https://registry.npmjs.org
- uses: ludvigalden/relmap/.github/actions/release-npm@main
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
  env:
    NODE_AUTH_TOKEN: ${{ secrets.NPM_TOKEN }}
```

## Registry and auth

The registry and token are the caller's npm configuration:
`actions/setup-node` with `registry-url` (and `scope` for a scoped
package on another registry) writes an `.npmrc` that reads the token
from `NODE_AUTH_TOKEN`. The action never names a registry itself. With
the job's `id-token: write` permission, GitHub sets
`ACTIONS_ID_TOKEN_REQUEST_URL` and the action publishes with
`--provenance`; npm's trusted publishing (OIDC instead of a token) works
the same way once the package is set up for it.

## What it does

For each artifact of kind `npm-tarball` going to an `npm-registry`
target (all of them, or the one `target` names):

1. **Before any write**, for every artifact:
   - the tarball's sha256 must be the one the release's tag lists (a
     rebuild that is not the minted build is refused);
   - its `package.json` must say the decision's `package` and
     `version`: npm publishes what the tarball says;
   - its integrity (`sha512-<base64>`, ssri's format) is compared with
     `npm view <package>@<version> dist.integrity --json`: absent (npm's
     not-found error, HTTP 404)
     means publish; the same integrity means published already, skip;
     another integrity fails the step, and nothing is published.
2. **Publish** what is absent: `npm publish <tgz> --access <access>
--tag <channel tag>`, with the first channel tag that may point at
   the version; when none may, it publishes under the tag
   `relmap-publishing`, which it removes afterwards (npm needs a tag).
3. **Channel tags.** Each of the target's `channel_tags` is pointed at
   the version with `npm dist-tag add`, unless it points at a higher
   version today: then it stays, with a warning. A patch of an older
   line therefore never takes `latest` from a newer one. (On a
   package's very first publish the registry may set `latest` itself.)

An artifact of another kind going to an npm-registry target, and a
target of a kind no release action knows, are reported with a warning
and skipped.

## Running it again

The registry is the record: a re-run probes again, skips what is
published with the same integrity, publishes what is not, and points the
tags that do not point at the version yet. A failure of `npm publish`,
of a `dist-tag add` or of the parking tag's removal is finished by
running the step again. A version in the registry with another
integrity can never be fixed by a re-run: npm versions are immutable.

## Inputs

| Input        | Default             | What it does                                             |
| ------------ | ------------------- | -------------------------------------------------------- |
| `release`    |                     | one release or published decision (schema 3), as JSON    |
| `files`      |                     | the directory holding the tarballs (others may be there) |
| `target`     |                     | the npm-registry target; by default every one            |
| `repository` | `github.repository` | the repository holding the release's tag                 |
| `token`      | `github.token`      | reads the tag (`contents: read`)                         |

## Testing

`test.sh` runs the script against the fake `npm` and `gh` of
[`../release-lib/fakes`](../release-lib/README.md): a fresh publish
(with `--access`, `--tag`, and `--provenance` under an OIDC token); a
re-run once published; a re-run after `npm publish`, a `dist-tag add`
and the parking tag's removal fail; the registry holding another build
(refused, no writes); a patch release while `latest` and `1` point at a
higher version (skipped with a warning) and a prerelease channel; an
unknown target kind (reported, skipped); and the checks before any
write: the tag not minted, a rebuild the tag does not list, a tarball
of another package, no npm target.

```sh
.github/actions/release-npm/test.sh
```
