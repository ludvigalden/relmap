# dependency-access

A composite action that lets git, and cargo through it, fetch the
private GitHub repositories a build depends on: a crate a `Cargo.lock`
takes by git URL, a `git+https` npm dependency, a Go module. The
reusable [relmap workflow](../../workflows/README.md) runs it in every
job that runs the repository's own actions (check, macos and build),
before `relmap install`.

```yaml
- uses: ludvigalden/relmap/.github/actions/dependency-access@main
  with:
    token: ${{ secrets.RELMAP_DEPENDENCY_TOKEN }}
    # or the relmap App's token, minted for these repositories:
    repositories: webprobe,kdlith
    app-id: ${{ vars.RELMAP_APP_ID }}
    private-key: ${{ secrets.RELMAP_APP_KEY }}
```

The token is `token`, else the relmap App's, minted read-only
(Contents: read) for `repositories` under `owner`; the App must be
installed on each of them. With neither it does nothing, and with
`repositories` but no token it fails and says which to set up.

`access.sh` writes the token into a git credential store file (mode 0600) under `RUNNER_TEMP` and names that file as the credential helper
of `https://github.com` in the global git configuration, so git sends
it only to github.com, and only when a fetch is refused without it. It
sets `CARGO_NET_GIT_FETCH_WITH_CLI=true` for the job's later steps,
since cargo's own fetcher reads no credential store. It never prints
the token. A checkout's own `http.extraheader` (actions/checkout's
`persist-credentials`) still wins inside that checkout, so a fetch of
another repository from inside it, rather than from cargo's or npm's
cache, sends the workflow's token.

The fixture case `run-workflow/dependency-access` of the fixture suite
runs `access.sh` with no network and checks what git hands out for
github.com and for another host.
