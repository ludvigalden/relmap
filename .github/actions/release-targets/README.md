# release-targets

A composite action that says what one or more release decisions of
`relmap decide` ship and where to, so a workflow can choose its build
and publish jobs before it runs them. It reads the decisions and calls
nothing. The reusable [relmap workflow](../../workflows/README.md)
runs it on the plan and on each release.

```yaml
- id: ships
  uses: ludvigalden/relmap/.github/actions/release-targets@main
  with:
    releases: ${{ toJSON(matrix.release) }}
- if: steps.ships.outputs.npm-registry == 'true'
  uses: ludvigalden/relmap/.github/actions/release-npm@main
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
```

## What it reads

A target receives a file when an artifact that goes to it names one
(`publish[].files[]`). A source tag names no file, so a release of
source tags alone ships nothing and receives nothing anywhere: its tag
is the whole release, which [release-mint](../release-mint/README.md)
mints from an empty directory. A target of a kind no release action
knows counts toward no output.

## Inputs and outputs

| Input      | Default | What it does                                                  |
| ---------- | ------- | ------------------------------------------------------------- |
| `releases` |         | one release or published decision (schema 3), or a JSON array |

| Output             | What it holds                                                                         |
| ------------------ | ------------------------------------------------------------------------------------- |
| `files`            | how many distinct files the decisions ship; `'0'` for source tags alone               |
| `github-release`   | `'true'` when a target of that kind receives a file, else `'false'`                   |
| `npm-registry`     | the same for npm-registry                                                             |
| `oci-registry`     | the same for oci-registry                                                             |
| `object-store`     | the same for object-store                                                             |
| `homebrew-tap`     | the same for homebrew-tap                                                             |
| `oci-registries`   | the registry hosts of those oci-registry targets, one per line                        |
| `tap-owner`        | the owner of those homebrew-tap targets' repositories                                 |
| `tap-repositories` | their names without the owner, comma-separated, as create-github-app-token takes them |

Taps of more than one owner fail the step: a workflow mints one tap
token, for one owner.

## Testing

`test.sh` runs the script on the sample release of
[`../release-lib`](../release-lib/README.md): the full sample (five
files, every known kind, its registry and tap), a release of source
tags alone, a published source tag beside a release, no decisions,
taps of two owners, input that is not JSON and a `none` decision.

```sh
.github/actions/release-targets/test.sh
```
