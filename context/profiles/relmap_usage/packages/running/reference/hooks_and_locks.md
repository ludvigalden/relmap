# Hooks and locks

## Hooks

relmap ships five git hooks. `relmap hook install` writes them into
git's hooks directory (`core.hooksPath` respected as a shared hooks
directory below says; the default `--root` names the repository) and
prints one `installed <path>` line per script. A hook file relmap did
not write is never overwritten (`foreign-hook`). `relmap hook install
--print` writes the five scripts to stdout instead and installs
nothing:

    # pre-commit
    #!/bin/sh
    # relmap hook: written by relmap hook install
    exec relmap hook run pre-commit

Each script is one `exec relmap hook run <hook>` line (commit-msg,
post-rewrite, post-merge and pre-push pass git's arguments through). `relmap
hook install --no-checks` writes a pre-commit script that runs `relmap
hook run --no-checks pre-commit`; `--checks` names the default
explicitly (`relmap hook run --checks pre-commit`).

Unless `--no-checks` is given, pre-commit also runs `check` over the
staged paths as they stand in the working tree, through the same
path-to-target resolution as a typed request. As in `relmap check`, a
tool the checks need and this machine lacks is installed first, at the
map's pin, from its recipe, and so is what an install action that
provisions (`provision #true`) places; the first commit that needs one
waits for it, and the hook says `hook checks: installing NS.TOOL
VERSION`. A tool that cannot be had (no network, no recipe for the
platform) is a `tool-missing` skip, and the hook exits 3: its line names
`relmap tools install NS.TOOL` where a recipe could have provided it,
and the tool's own hints otherwise. No other install action runs: a
check that needs one (a package's dependencies) is a `needs-install`
skip that names it. A staged path no action selects is listed (`note: no
action selects …`) and does not fail it, nor does a staged path that was
deleted or lies in no area.

The checks duty also holds the commit to the map's `committed-tests`
policy, over what is staged: test code the commit would add to a
tracked file refuses it (`RELMAP-POL001`), and so does a staged file
git's own ignore rules ignore (`RELMAP-POL003`). Nothing is run for
it; the staged content is read.

The hook runs no test unless the map asks for it. The map's
`policy { hook-tests never|staged }` decides:

- `never`, the default, written or not: the checks run and no test
  does. Where the staged paths select test actions the hook says so in
  one `hook checks:` line that names `relmap test`, and goes on;
- `staged`: after the checks, `test` runs over the staged paths the
  same way, and the hook's exit is the worst of the two runs.

A line under `map.local/` stands on that machine over the committed
one. `relmap hook install` and `relmap hook install --print` say on
stderr, before anything is written, which mode pre-commit runs in and
where the map says so:

    $ relmap hook install
    hook install: hook-tests never: pre-commit runs the checks of the staged paths and no test (the map's policy has no hook-tests line, and never is the default); relmap test runs tests, and policy { hook-tests staged } in the map has the hook run them
    installed .git/hooks/pre-commit

The scripts do not hold the mode: the hook reads the policy each time
it runs.

Migration: before this policy existed, pre-commit ran `check` and then
`test` over the staged paths in every repository. A repository that
relied on the hook running its tests writes `policy { hook-tests
staged }` in a map document to keep that; without the line the same
commit is now checked and not tested, and tests run when someone runs
`relmap test`.

| Hook           | Does                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `pre-commit`   | validates both families, checks the staged records (a staged change record naming a commit that is not an ancestor of HEAD, or, mid merge, of a merged head either, a staged change record filed under another directory than the UTC day of its newest commit (`RELMAP-PATH005`), a change record staged together with a path it touches, a release record staged while its line has uncovered commits), refreshes standing locks and version files, and stages them |
| `commit-msg`   | checks the message file git names against the map's `commits` policy and its scan patterns, then runs the check actions declared `on commits` against it, a tool they lack installed first; a finding refuses the commit (`{commit.sha}` is empty, `{commit.message-file}` is that file)                                                                                                                                                                              |
| `post-rewrite` | records rewritten commits                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `post-merge`   | refreshes standing locks and version files                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `pre-push`     | checks the author and committer of every commit the pushed refs reach that the remote does not hold, merges included, against the committed `commits` lists, a line bounded by `until` only for the commits its bound reaches; one they do not name, or a bound that does not read, refuses the push; then, where the root `.gitattributes` names `filter=lfs`, hands the push to `git lfs pre-push`                                                                  |

Where the root `.gitattributes` sends files through git-lfs (a line
naming `filter=lfs`), pre-push hands the push to `git lfs pre-push` once
every duty before it let the push go on: with the arguments git gave the
hook (the remote's name and URL) and the push lines as git wrote them, so
the objects the pushed commits name are uploaded before git pushes. The
hook's own verdict always stands first: a commit whose identity the map
does not name refuses the push and git-lfs is not started. `git lfs
pre-push` failing refuses the push. So does a missing git-lfs: where the
root names `filter=lfs` and git-lfs is not on PATH, nothing can upload
those files, so the hook names that on stderr and refuses rather than
let a push through that would fail at the remote or land incomplete.
Only the root file is read: a
rule in an attributes file below the root, or in a global one, is not
seen, and git-lfs is not started for it.

Where the map declares `commits { author … }` or `committer`, committed
or under `map.local/`, pre-commit compares `git var GIT_AUTHOR_IDENT` and
`GIT_COMMITTER_IDENT` with each list in effect and refuses a commit made
as anyone a list does not name (`RELMAP-COMMIT005`, `RELMAP-COMMIT011`);
this runs whether or not the checks do. The commit-msg hook reads the
message with the commit policy (the committed rules, and the trailer
values of both layers) and with the map's scan patterns
(`RELMAP-POL004`; only a `disable` without paths excuses a match there,
as the message has no path and no commit yet). See the authoring
reference on the git files and on pattern scans.

The checks duty also reads what is staged with the map's scan patterns:
each staged path, and each line of each staged text file as the index
holds it (not as the work tree does), excused as the `scan` task of
`relmap check` excuses the tree's (an acceptance pinned to the SHA-256
of the staged bytes). A match refuses the commit (`RELMAP-POL004`); the
history is not read.

When a staged path is a map document, an owned file, or a file a `var`
of an owned file reads, the pre-commit checks also check the owned
files in effect (the `files` task of `relmap check`); a file that is
missing, not current or not adopted refuses the commit.

Before a repository's first commit, HEAD names no commit and there is
no history: pre-commit then judges no coverage and writes no version
file, which are read from history, and lets the commit through on the
rest of its duties; the next commit refreshes the version files.

A repository that keeps a map and no `changelog/` has only its map
vetted; the duties that read the changelog have nothing to do there,
and `relmap hook run pre-commit` still runs the checks related to the
staged paths (and their tests under `hook-tests staged`). While a
merge, rebase, cherry-pick or revert is in progress, a staged file that still holds its conflict
markers is given to no file-level action (a formatter would choke on
it) and refuses the commit (`RELMAP-HOOK005`); the rest of what is
staged is still checked. The hook never runs a work test, and has no
duty of its own for work files: relmap knows no directory of them
ahead of a run. What keeps them out of a commit is that a work-test
directory inside the repository must be ignored, which
`relmap test --work` checks each time it runs one, together with
whatever the hook's validation of the map reports of a tracked file
the generated `.gitignore` ignores (`RELMAP-FILE011`), where relmap
owns that file. A staged path under `map.local/` refuses the
commit (`RELMAP-HOOK007`), whatever `--no-checks` says; a staged
removal of one is let through.

A hook writes only changelog records, per-version files and locks
that already stand, and never commits. On success it prints what it
touched:

    $ relmap hook run pre-commit
    ok: vet map documents=7 files=122 components=15 parts=17 edges=21
    ok: vet changelog documents=35
    wrote changelog/changes/2026/09.lock.rkyv files=2 fingerprint=blake3:… was=corrupt
    hook pre-commit: ok touched=1

### A shared hooks directory

A `core.hooksPath` the repository sets (its local or work-tree git
configuration) is where the scripts go. One the global or system
configuration sets names a directory of hooks every repository shares,
such as a development environment's, which git runs in place of the
repository's own: writing there would put relmap's scripts in every
repository, and the directory's own hooks are not relmap's to replace.
There `relmap hook install` writes into the repository's own `hooks/`
(of its common git directory, which every work tree of it shares) and
says so:

    hook install: core.hooksPath is ~/.config/git/hooks (global git configuration), whose hooks git runs in place of the repository's; relmap installs into ./.git/hooks, which they run
    installed ./.git/hooks/pre-commit
    …
    warning[RELMAP-HOOK008]: core.hooksPath ~/.config/git/hooks has no pre-commit: git runs no pre-commit hook in this repository, so relmap's ./.git/hooks/pre-commit never runs; add a pre-commit there that runs the repository's own hook of its name, or relmap hook run pre-commit
    note: git runs commit-msg, post-rewrite of ~/.config/git/hooks in place of the repository's; each reaches relmap's hook of its name only if it runs it

relmap's hooks run only through the shared directory's: each hook there
must run the repository's own hook of its name, as a hook manager
chains one, and a name the directory holds no hook of is run by
nothing, which `RELMAP-HOOK008` (a warning; the install succeeds) names.

### The contract for a hook that runs relmap's

A shared hook, an environment's or a hook manager's, composes with
relmap in either of two ways: it runs the repository's own hook of its
name, `$(git rev-parse --git-common-dir)/hooks/<name>`, when that file is
executable, with git's arguments and standard input; or, where the
repository has a `map/` and no hook of its own runs relmap, it runs
`relmap hook run --root "$(git rev-parse --show-toplevel)" <name>` with
them itself. Doing both runs relmap twice: a hook relmap installed holds
the line `exec relmap hook run`, which tells the two apart.

| Hook           | git passes                                                                                      | relmap reads                      | Exit                                                                                                                                               |
| -------------- | ----------------------------------------------------------------------------------------------- | --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| `pre-commit`   | nothing                                                                                         | the index, the work tree, the map | 0 the commit may go on; 1 refused (a finding); 2 a usage error; 3 a check could not run (`tool-missing`)                                           |
| `commit-msg`   | the file holding the message                                                                    | the file, the map                 | 0 the message holds; 1 refused; 2 no file given                                                                                                    |
| `post-rewrite` | `amend` or `rebase`; `<old> <new>` on stdin                                                     | stdin, the changelog              | 0; 1 the rewrite record could not be written (git ignores a post-rewrite hook's exit)                                                              |
| `post-merge`   | `1` for a squash merge, else `0`                                                                | the changelog                     | 0; 1 a lock or version file could not be refreshed (git ignores it)                                                                                |
| `pre-push`     | the remote's name and URL; `<local ref> <local sha> <remote ref> <remote sha>` per ref on stdin | stdin, the history, the map       | 0 the push may go on; 1 refused (an identity no list names; a bound, map or history not read; `git lfs pre-push` failed or git-lfs is not on PATH) |

Any exit but 0 of `pre-commit` and `commit-msg` stops the commit, and
of `pre-push` the push, as git reads a hook's exit. A hook runs at the top of the work tree; `--root`
names it explicitly. The hooks need git and `relmap` on `PATH`, and, for pre-push, git-lfs where the root `.gitattributes` sends files through it, without which it refuses the push, write
only what the table of hooks above says, and never commit. A hook that edits the
message before relmap reads it (one that strips trailers an agent
adds) runs first and hands the edited file on.

## Locks

A lock is a committed rkyv archive of one changelog period
(`<family>/<year>[/<month>]`) that serves as that period's index and
contents. It is re-created from its sources whenever it is truncated,
corrupt, incompatible or stale.

| Command                              | Does                                                                                                                                                 |
| ------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lock --check`                       | judge every standing lock against its sources; writes nothing and reads no git; exits 1 naming every lock that must be re-created                    |
| `lock regenerate <FAMILY/PERIOD>...` | write the locks of the named periods from their sources (`changes/2026/09`, or `changes/2026` for a year); `--all` re-creates every lock that stands |
| `lock suggest`                       | list the closed periods no lock covers yet, at the configured granularity, and why every other period is not closed; writes nothing; reads git       |

A re-run that changes nothing writes nothing (`unchanged <path>
files=2 fingerprint=blake3:…`). A period with no documents keeps no
lock, and a year lock replaces its year's month locks (a month lock
under a standing year lock is refused, `lock-under-year-lock`).

    $ relmap lock regenerate changes/2026/09
    wrote changelog/changes/2026/09.lock.rkyv files=2 fingerprint=blake3:… was=absent
    $ relmap lock --check
    lock changelog/changes/2026/09.lock.rkyv valid files=2 fingerprint=blake3:…
    ok: lock --check locks=1 recreate=0
    $ relmap lock suggest
    suggest changes/2026/09
    not-closed changes/2026/10: not before the month of HEAD (2026-10-21); …
    lock suggest granularity=month suggest=1 locked=0 not-closed=3

A lock that cannot be used as it stands fails `lock --check` with
`lock-needs-recreating` naming the reason (`corrupt` in the observed
drift run) and exit 1.
