# release-files

A composite action that hands a release's built files from the build
jobs of the reusable [relmap workflow](../../workflows/README.md) to the
jobs that publish them (publish, npm, oci, store), through the Actions
cache rather than artifacts.

Artifacts count against the account's Actions storage, which a private
repository's releases can fill: GitHub then refuses every upload until
the month's metered usage falls. The cache is a separate, free
allowance of each repository: 10 GB on GitHub's runners, and 30 GB in
Ubicloud's own cache, which its runners use in place of GitHub's.

```yaml
# In a build job, slot being its runner's index among the build runners:
- uses: ludvigalden/relmap/.github/actions/release-files@main
  with:
    mode: save
    key: relmap-files-${{ github.run_id }}-${{ matrix.release.line }}-${{ matrix.release.version }}
    dir: ${{ runner.temp }}/relmap-release
    slot: ${{ matrix.slot }}
# In a job that publishes them, count being how many build slots there are:
- uses: ludvigalden/relmap/.github/actions/release-files@main
  with:
    mode: restore
    key: relmap-files-${{ github.run_id }}-${{ matrix.release.line }}-${{ matrix.release.version }}
    dir: ${{ runner.temp }}/release
    count: 2
```

## What it does

- **save** copies the build's files into `.relmap-files/<slot>` under
  the working directory, with a `SHA256SUMS` of them, and saves that as
  the cache entry `<key>-<slot>`. The directory must hold plain files
  only, and none named `SHA256SUMS`.
- **restore** restores the entries of slots `0` to `count - 1`, one
  step a slot (up to eight: a composite action has no loop), checks
  each against its `SHA256SUMS`, and moves the files it names into
  `dir`. A file two slots both built must be byte for byte the same.
  Of an entry only its own slot's directory is unpacked (`files.sh
confine`), and only plain files are taken.

restore fails when a slot's entry is missing: the build job did not
run, its entry was evicted, or it saved to another cache than the one
restoring it. GitHub's runners and Ubicloud's keep separate caches, so
every build runner of a release and the jobs that restore its files
must be of one kind.

The entries' key starts with the run id, so a run never reads another
run's files, and a re-run of the run's failed jobs finds what its
successful build jobs saved. The workflow's cleanup job deletes them
from GitHub's cache once they are published; any left are evicted after
seven days unread.

`test.sh` runs `files.sh`, the action's script, on the sample release
of [release-lib](../release-lib/README.md), with directories standing
in for the cache.
