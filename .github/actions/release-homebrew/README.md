# release-homebrew

A composite action that writes the Homebrew formula of one release
decision of `relmap decide` into each `homebrew-tap` target's
repository. It runs last of a release's targets: the formula downloads
the release's GitHub assets, so the GitHub release must be published
(release-github, step `publish`) first, and the action checks it is.

```yaml
- id: app
  uses: actions/create-github-app-token@v3
  with:
    app-id: ${{ vars.TAP_APP_ID }}
    private-key: ${{ secrets.TAP_APP_KEY }}
    owner: tern-dev
    repositories: homebrew-tap
- uses: ludvigalden/relmap/.github/actions/release-homebrew@main
  with:
    release: ${{ toJSON(matrix.release) }}
    template: .github/tern.rb.in
    tap-token: ${{ steps.app.outputs.token }}
```

## The template

The formula is the caller's template file with these placeholders
filled in:

| Placeholder             | Value                                                         |
| ----------------------- | ------------------------------------------------------------- |
| `{{version}}`           | the release's version                                         |
| `{{tag}}`, `{{line}}`   | the release's tag and line                                    |
| `{{url:PLATFORM}}`      | the GitHub release asset download url of that platform's file |
| `{{sha256:PLATFORM}}`   | its sha256, as the release's tag lists it                     |
| `{{url}}`, `{{sha256}}` | the same, when the tap gets exactly one file                  |

`PLATFORM` is a file's `platform` in the decision (a target triple).
The files are those of the artifacts going to the tap target, and the
urls are those of the one github-release target those artifacts also
go to. A placeholder with no value fails the step.

```ruby
class Tern < Formula
  desc "Tern"
  homepage "https://tern.dev"
  version "{{version}}"

  on_macos do
    url "{{url:aarch64-apple-darwin}}"
    sha256 "{{sha256:aarch64-apple-darwin}}"
  end
  on_linux do
    url "{{url:x86_64-unknown-linux-gnu}}"
    sha256 "{{sha256:x86_64-unknown-linux-gnu}}"
  end

  def install
    bin.install "tern"
  end
end
```

The rendered formula must have a `version "<version>"` stanza: it is
how a later run tells which version the tap holds.

## Auth

`tap-token` has no default: the workflow's `GITHUB_TOKEN` cannot push
to another repository. Use a GitHub App installed on the tap with
_Contents: read and write_, and `actions/create-github-app-token` (as
above), or a fine-grained token with that permission on the tap alone.
`token` (the workflow's own, `contents: read`) reads the release's tag
and its GitHub release.

## Private releases

`{{url:PLATFORM}}` is the asset's browser download url, which answers
404 for a private repository's release even with a token. Homebrew no
longer ships a download strategy for private GitHub release assets
(`GitHubPrivateRepositoryReleaseDownloadStrategy` was removed), so the
formula of a private release needs its own: a `CurlDownloadStrategy`
subclass in the tap that fetches the asset through the API
(`https://api.github.com/repos/OWNER/NAME/releases/assets/ID` with
`Accept: application/octet-stream`), authenticated with
`HOMEBREW_GITHUB_API_TOKEN`, and the template names it with
`using:`. The action renders the template as written and does not add
one. A public repository needs none of this.

## What it does

For each homebrew-tap target (all of them, or the one `target` names):

1. Read the tag's digests (the tag must be minted), render the
   template, and check the GitHub release is published with each asset
   at the digest the tag lists.
2. Read `Formula/<formula>.rb` (or `path`) from the tap through the
   contents API:
   - identical to the rendered one: skipped;
   - a formula of a higher version: skipped, with a warning (a patch of
     an older line does not take the tap back);
   - anything else (none, a lower version, the same version from a
     changed template): one commit through the contents API, with the
     message `<formula> <version>`, conditional on the blob it read,
     so a formula changed meanwhile is not overwritten (HTTP 409) and
     the step fails; run it again.

A target of a kind no release action knows is reported with a warning
and skipped.

## Inputs

| Input        | Default                | What it does                                          |
| ------------ | ---------------------- | ----------------------------------------------------- |
| `release`    |                        | one release or published decision (schema 3), as JSON |
| `template`   |                        | the formula template file                             |
| `tap-token`  |                        | writes the tap repository's contents                  |
| `target`     |                        | the homebrew-tap target; by default every one         |
| `path`       | `Formula/<formula>.rb` | the formula's path in the tap                         |
| `branch`     | the tap's default      | the branch to commit to                               |
| `repository` | `github.repository`    | the repository holding the release's tag              |
| `token`      | `github.token`         | reads the tag and the GitHub release                  |

## Testing

`test.sh` runs the script against the fake `gh` of
[`../release-lib/fakes`](../release-lib/README.md), after publishing
the sample release on GitHub with release-github and release-mint: a
fresh formula (committed with the tap token, read with the workflow's);
a re-run once written; a re-run after the commit fails; a tap at a
higher version (skipped with a warning) and then a lower one (updated);
a changed template; a formula changed meanwhile (HTTP 409); an unknown
target kind (reported, skipped); and the checks before any write: the
GitHub release not published, no tap token, a placeholder of no
platform, a template without `{{version}}` or without a version stanza,
the tag not minted.

```sh
.github/actions/release-homebrew/test.sh
```
