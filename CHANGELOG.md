# Changelog

## 0.4.0 (2026-11-23)

Deployments, commit policy, tools outside runs

relmap deploy rolls published releases out to environments, decide publishes
each sealed release at its release commit, a commit policy judges messages and
identities before and after committing, and the tools a map needs install
outside its runs.

### Breaking

- Deploy published releases to environments with relmap deploy
- Publish each sealed release at its release commit
- Name each target's settings and object keys; answer published releases

### Added

- Check a message and identities before committing, and state the policy
- Subject forms, trailer rules and identity lists in the commit policy
- A commit policy's floor, open types, and lowercase and period rules
- Exempt one commit from coverage by its full hash
- Fail check on comment blocks over declared limits
- Map ctxmod context modules and vet them with ctxmod
- Run the work tests of ctxmod work items by reference
- Run govulncheck, gremlins and StrykerJS as opt-in heavy checks
- Pass request options to actions: test filter, race, build tags, GOOS
- Count Rust files under tests/ and cfg-gated test functions as tests
- Read scan patterns in comments or prose, spared forms, marker comments
- Give a secret source its main argument right after its name
- Let tools doctor take tool names, as tools install does
- Install and report the tools a map needs outside its runs

### Changed

- Judge a tool's findings exit by the findings relmap read
- Install the hooks beside a shared core.hooksPath
- Scan merge resolutions, and skip text files over 500 KiB

### Fixed

- Read zone-less and unstamped answers in the cloud deploy probes
- Read the worker probe's messages in full; create namespaces in helm deploys
- Keep the built-in library when sources.kdl names no relmap source
- Check workflow run: scripts with shellcheck on any machine

## 0.3.0 (2026-11-22)

Pattern scans, graph exports, quieter runs

check scans files and history for declared patterns, export writes the graph and
delivery documents under named schemas, an lfs rule sends large files through
git-lfs, and runs no longer open with a dir-source note.

### Breaking

- Name the changelog exports' schemas

### Added

- Export the graph and delivery documents
- Send files over a size through git-lfs with an lfs rule
- Scan tracked files and history for declared patterns
- Let a map policy withhold a check that leaves files unchecked
- Evaluate check undeclared-import in vet map

### Changed

- Accept changelog as a type under the conventional commit style
- Say the scan's excuses for one target and reason in one line

### Fixed

- Stop noting a dir source as unpinned before every verb
- Install relmap from the releases of its own repository

### Migration

- A reader that checks for schema 1 must accept the named identity instead:
  compare the name and the major (relmap.changelog/1, relmap.changelog-index/1,
  relmap.changelog-metadata/1) and ignore members it does not know. --json
  documents keep schema 1.

## 0.2.0 (2026-11-20)

Dependency rules, more test runners, faster runs

decide exits 3 when it cannot decide. vet map evaluates dependency rules, relmap
runs Maven, PHPUnit, RSpec and Minitest tests and runs a verb over several
roots, release state is answered per channel, and each task starts once it is
ready.

### Breaking

- Exit 3 from decide when it could not decide

### Added

- Draft and place change records, and write rewrite records
- Bound coverage at a base: only a branch's own commits
- Run Maven projects' tests: jvm.maven and jvm.maven-test
- Let --only name the built-in tasks of check and fix
- Run a Composer package's PHPUnit or Pest tests: php.phpunit
- Declare relmap as a tool installed from its release
- Declare the repositories a repository needs, and list their state
- Run a bundle's RSpec and Minitest suites: ruby.rspec, ruby.minitest
- Evaluate dependency rules and the cycle check in vet map
- Run a verb over several repository roots in one invocation
- Tell a task how many process slots it holds with {slots}
- Let a tool say what makes the host provide it
- Use the tools a map resolves from a shell: tools path, exec, shims
- Say which files of a check nothing selected

### Changed

- Hold every change record to the date folder of its newest commit
- Pass a test run whose every test action the map disables
- Write every --json document with keys in byte order
- Seed pytest-randomly and size pytest-xdist to the run's slots
- Answer release state per channel in every verb
- List many like skips of one action as one row
- Give the tools verbs one versioned JSON record stream

### Fixed

- Mark an owned file fixable only where fix writes it
- Word the index-option refusal truly for config and latest
- Read every JUnit report a test action prints, and place JVM failures
- Re-check nothing after a fix whose --only names built-in tasks alone
- Keep PHPUnit's result cache out of the tree
- Plan what the run would do with each tool and the network
- Do not withhold a run over a prerequisite whose findings fail it
- Say a failed version probe in one line, without a backtrace
- Keep the whitespace fix out of code, check final newlines in one process
- Leave fixture data alone in every formatter and linter of the libraries
- Report a broken Go dependency once, and tidy modules as a generator
- Treat a touched but unchanged pnpm lockfile as installed
- Check Python without writing; install and run pytest only where needed
- Check Ruby in one process; skip testless Zig; require Erlang for Gleam
- Never rewrite Cargo.lock from a check, and read cargo's own errors
- Withhold a check, test or fix re-check that changes the work tree
- Name each task's scratch directory by the task, not by its start
- Say a checkout is shallow instead of reporting commits as missing
- Draft a first map that vets where map/ holds an empty file
- Widen a task whose form hands its tool no file
- Make a test run that executed no test vacuous
- Bump a 0.x line by zero-major for a breaking category too

### Performance

- Start each task as soon as what it waits for is done
- Keep formats and lints of files on the request under --dependents
- Remember clean format verdicts of unchanged inputs; --no-cache runs all
- Type-check TypeScript incrementally, the build information in the store
- Default --max-tools to the processors the run may use
- Read the map, configuration and changelog once per run
- Scan the files asked for with betterleaks as one directory
- Format without waiting for the type checker
- Run only the fixers a check calls for, and re-check only what they wrote

### Internal

- Bring the profile library fixes together with the run verdicts

### Migration

- A pipeline that reads relmap version for a default (stable) build may now see
  +unknown with a hash where it saw a bare version: release the changes on that
  channel, or name the channel that released them with --channel.
- Run relmap changes place --write once to move every misfiled record, then
  commit the moves.
- A reader of tools list, install or doctor --json skips the first line (type
  header), and reads state recorded on the records of tools list, which had no
  state.
- A pipeline that treats any non-zero decide exit as failure needs no change.
  One that tells the two cases apart by exit, or that accepts exit 1 alone as a
  decided run, must read 3 as no decision.

## 0.1.1 (2026-11-17)

First pinnable relmap release

- Keep the version of the relmap line in the workspace manifest
- Build from a committed lockfile and a pinned toolchain
- Run relmap check and the fixture suite on every change

## 0.1.0 (2026-11-16)

Baseline of the first relmap development line
