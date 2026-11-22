# The relmap GitHub App

relmap's workflows write to GitHub in ways the workflow's own
`GITHUB_TOKEN` cannot:

- a release's tag and GitHub release at a commit whose
  `.github/workflows` differ from the default branch's;
- a Homebrew tap or a GitOps repository other than the workflow's own;
- reading a deployment environment's protection rules.

A GitHub App of your own covers all of it. Install it on the
repositories relmap works in, and each job mints a token of the App's
that expires within the hour and carries only the permissions that job
asks for. There is no personal token to renew, and nothing is tied to a
person.

## Creating it

```bash
.github/app/create.sh --org YOUR-ORG
```

For a personal account, name the repositories instead of an
organization:

```bash
.github/app/create.sh --repo you/one --repo you/two
```

The script runs these steps:

1. It serves one page on `127.0.0.1:8617` and opens it. The page
   submits [manifest.json](manifest.json) to GitHub, where you confirm
   the new App.
2. When GitHub sends the browser back, it trades the one-time code for
   the App's ID and private key.
3. It keeps the key in `~/.config/relmap/apps/<slug>.pem`, readable by
   you alone. GitHub shows the key only this once.
4. It stores the ID as the Actions variable `RELMAP_APP_ID` and the
   key as the Actions secret `RELMAP_APP_KEY`: organization-wide with
   `--org`, or in each `--repo`.
5. It prints the App's install link. Install it on the repositories
   relmap works in.

App names are unique across GitHub, so the App is named
`relmap-<org>` or `relmap-<your login>` unless you give `--name`. The
script needs `gh` (signed in, and allowed to set the variables and
secrets), `jq` and `python3`.

Every App the script creates is private: only the account or
organization that owns it can install it. To use it in another
repository of the same personal account later, store the same two
values there:

```bash
gh variable set RELMAP_APP_ID --repo you/three --body APP-ID
gh secret set RELMAP_APP_KEY --repo you/three < ~/.config/relmap/apps/SLUG.pem
```

An organization's variable and secret, stored with `--visibility all`,
reach every repository of the organization without this.

## What it may do

| Permission    | Access | For                                                                                                  |
| ------------- | ------ | ---------------------------------------------------------------------------------------------------- |
| Contents      | write  | releases, their assets and tags; a Homebrew tap's formula; a GitOps deploy's commit                  |
| Workflows     | write  | a tag or release at a commit whose workflow files differ from the default branch's                   |
| Pull requests | write  | the pull requests relmap opens                                                                       |
| Actions       | read   | whether a commit passed the gate before it is released                                               |
| Environments  | read   | a deployment environment's protection rules, which deploy-apply checks before it deploys behind them |
| Metadata      | read   | always granted                                                                                       |

The App has no webhook and subscribes to no events: it acts only
through the tokens workflows mint from it. A job asks for less than
this where it needs less: the release job mints its token with
`permission-contents: write` and `permission-workflows: write` alone.

## Using it in a workflow

```yaml
- id: app
  if: vars.RELMAP_APP_ID != ''
  uses: actions/create-github-app-token@v2
  with:
    app-id: ${{ vars.RELMAP_APP_ID }}
    private-key: ${{ secrets.RELMAP_APP_KEY }}
    permission-contents: write
    permission-workflows: write
- uses: ./.github/actions/release-mint
  with:
    release: ${{ toJSON(matrix.release) }}
    files: dist
    token: ${{ steps.app.outputs.token || github.token }}
```

relmap's own gate does this in its `publish` job. It falls back to a
fine-grained token stored as `RELMAP_RELEASE_TOKEN`, then to the
workflow's own token, and the error names the one GitHub refused (see
[release-mint](../actions/release-mint/README.md#the-release-token)).

## Keeping the key safe

Anyone who can read `RELMAP_APP_KEY` can act as the App on every
repository it is installed on. Workflows of repositories that can read
the secret can therefore reach the others. So:

- install the App only where relmap works;
- with an organization, keep the variable and secret to the
  repositories that need them (`--visibility selected` in GitHub's
  settings);
- if the key leaks, generate a new one in the App's settings and
  delete the old one there.

## Testing

`test.sh` drives `create.sh` through the manifest flow, with curl in
the browser's place and a fake `gh`. It covers:

- the page and its manifest;
- a callback carrying another run's state, which is refused;
- this run's callback;
- the key's file mode;
- the per-repository and organization-wide variables and secrets;
- a spent code, which stores nothing.

It talks to nothing but `127.0.0.1`.
