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

1. It serves one page on `127.0.0.1:8617` (`--port` or `--listen`
   change it) and opens it. The page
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
reach every repository of the organization without this. Installing
the App does the rest: [onboarding](#onboarding) proposes relmap's
workflow to each repository and stores the key where it is needed.

### On a headless host

GitHub sends your browser back to the callback URL, which by default
is `http://127.0.0.1:8617/callback`, so the browser must reach the
script's port. When the script runs on another machine, forward that
port from the machine with the browser. No options are needed:

```bash
ssh -L 8617:127.0.0.1:8617 host
# on the host:
.github/app/create.sh --no-open --repo you/one
# then open http://127.0.0.1:8617/ in your local browser
```

Behind a tunnel or reverse proxy instead, bind the address the tunnel
forwards to and give the public URL GitHub should send the browser to.
The URL must end in `/callback`:

```bash
.github/app/create.sh --no-open --listen 0.0.0.0:8617 \
  --callback-url https://tunnel.example/callback --repo you/one
```

The page is then `https://tunnel.example/`. A listen address other than
loopback serves the one-time form to that whole network until the run
ends; the run accepts only the answer carrying its own `state`, but
keep the window short.

## What it may do

| Permission    | Access | For                                                                                                                   |
| ------------- | ------ | --------------------------------------------------------------------------------------------------------------------- |
| Contents      | write  | releases, their assets and tags; a Homebrew tap's formula; a GitOps deploy's commit; onboarding's branch              |
| Workflows     | write  | a tag or release at a commit whose workflow files differ from the default branch's; the workflow file onboarding adds |
| Pull requests | write  | the pull requests relmap opens, onboarding's among them                                                               |
| Secrets       | write  | onboarding: whether a repository sees an organization's `RELMAP_APP_KEY`, and storing the key in one that does not    |
| Actions       | read   | whether a commit passed the gate before it is released                                                                |
| Environments  | read   | a deployment environment's protection rules, which deploy-apply checks before it deploys behind them                  |
| Metadata      | read   | always granted                                                                                                        |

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

## Onboarding

Installing the App on a repository is enough to start: within six
hours (or at once, run by hand), relmap's [onboard workflow](../workflows/onboard.yml) opens a
pull request there that adds `.github/workflows/relmap.yml`, a caller
of relmap's reusable workflow with the App's ID written in, set to
run on pushes to the repository's default branch
([onboarding/relmap.yml](onboarding/relmap.yml), the template). It
does so in each repository the App is installed on that has a `map/`
directory at its default branch, and leaves alone the ones that are
archived, forks, or empty, and the ones that already run relmap: a
workflow at the default branch calling
`ludvigalden/relmap/.github/workflows/relmap.yml` or using a
`setup-relmap` action. relmap's own repository is one of those.

- **Merging** the pull request is the opt-in; nothing runs before.
- **Overriding** is editing the inputs under `with:` in the file, in
  the pull request or later. Once merged, the file is the
  repository's: onboarding never touches it again.
- **Closing** the pull request unmerged declines for good. Onboarding
  never reopens it or proposes again to that repository on its own.
- **Asking again** after a decline takes a run by hand naming the
  repository, with `again` (below). It opens a new pull request.

Each run prints a line per repository: `onboarded`, `pending` (its
pull request is open), `declined`, `done` (merged, or calling relmap's
workflow already), `own-workflow`, `no-map`, `skipped` with the reason,
or `failed` with the reason and an error naming the fix. One that
fails does not stop the others, and the next run finishes one left
half-way, such as a branch with no pull request.

### The App's key

The workflow it adds mints its tokens from the App's ID, which the
file carries, and its private key, which it reads from the Actions
secret `RELMAP_APP_KEY`. Where the repository can see an
organization's secret of that name, nothing is stored. Everywhere
else, onboarding stores the key as the repository's own Actions secret
`RELMAP_APP_KEY` before it opens the pull request, and the pull request
says so. That is every repository of a personal account, and each
repository of an organization that has not shared its secret with it.
An existing repository secret is kept as it is.

Anyone who can push a workflow to such a repository, which is anyone
with write access, can read the key, and with it act as the App on
every repository it is installed on, within the permissions above. The
same holds for each repository an organization's secret reaches; a
repository secret puts the key in one more place. Install the App only
on repositories whose writers you would trust with the others, and see
[Keeping the key safe](#keeping-the-key-safe).

Storing the key needs the App's Secrets permission. An installation
made before the App asked for it must accept it (the installation's
settings show the request); until then, onboarding fails for that
installation's repositories and says so.

### Running it by hand

Run the onboard workflow with its inputs: `repositories` (owners and
names, separated by spaces or commas; all when empty), `again`, and
`dry-run`, which reads everything and writes nothing.

```bash
gh workflow run onboard.yml --repo ludvigalden/relmap \
  -f repositories=you/repo -f again=true
```

Where `gh workflow` is not available, the same through the REST API:

```bash
gh api -X POST repos/ludvigalden/relmap/actions/workflows/onboard.yml/dispatches \
  -f ref=main -f 'inputs[repositories]=you/repo' -f 'inputs[again]=true'
```

The script runs anywhere with `gh`, `jq` and `openssl`, with the App's
ID and key in the environment. This is also how an App of your own is
onboarded, since the workflow runs for relmap's App alone:

```bash
APP_ID=123456 APP_KEY="$(cat ~/.config/relmap/apps/SLUG.pem)" \
  .github/app/onboarding/onboard.sh --dry-run --repo you/repo
```

It takes `--repo OWNER/NAME` (repeatable), `--again` (with `--repo`)
and `--dry-run`, and reads `TEMPLATE`, `BRANCH` (default
`relmap/onboard`) and `GITHUB_API_URL` from the environment.

The workflow is skipped where the variable `RELMAP_APP_ID` is unset,
so forks and copies without the App stay green.

## Keeping the key safe

Anyone who can read `RELMAP_APP_KEY` can act as the App on every
repository it is installed on. Workflows of repositories that can read
the secret can therefore reach the others. So:

- install the App only where relmap works;
- onboarding stores the key in each repository that cannot see an
  organization's (see [The App's key](#the-apps-key));
- with an organization, keep the variable and secret to the
  repositories that need them (`--visibility selected` in GitHub's
  settings);
- if the key leaks, generate a new one in the App's settings and
  delete the old one there.

## Testing

`test.sh` drives `create.sh` through the manifest flow, with curl in
the browser's place and a fake `gh`. It covers:

- the page and its manifest;
- a callback URL and a listen address of your choosing, and a callback
  URL not ending in `/callback`, which is refused;
- a callback carrying another run's state, which is refused;
- this run's callback;
- the key's file mode;
- the per-repository and organization-wide variables and secrets;
- a spent code, which stores nothing.

It talks to nothing but `127.0.0.1`.

`onboarding/onboard-test.sh` drives `onboard.sh` against a fake `gh`
that keeps a small GitHub in a file and a fake `openssl`, over a
repository per case: a fresh personal one, an organization's with its
secret shared and one without, one without a `map/`, relmap's own, an
open, a declined and a merged pull request, a branch left half-way,
archived, forked and empty ones, a suspended installation, a second
page of repositories, and one failing while the rest go on. It runs
again, with `--repo` and `--again`, and with `--dry-run`, which must
write nothing. Where `openssl` is installed, it then checks the App's
JWT against a key made for the run.
