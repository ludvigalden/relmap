# Changelog

## 0.9.0 (2026-11-28)

Exclusive batch claims; filter, pin, tool fixes

A suite or a provider can claim its batches exclusive of their run, a whole-deny
suite is judged by the cases its filters leave, a map whose relmap pin is unmet
still reads, and the gofumpt and hadolint recipes install again.

### Added

- Let a suite or a provider claim its batches exclusive of their run

### Fixed

- Judge a whole-deny suite by the cases --tag and --covers leave it
- Read a map whose pinned relmap cannot be had, saying how to meet the pin
- End quietly when the reader of stdout closes it early
- Write rewrite records and drafts in the layout core.kdl-format checks
- Check gofumpt 0.12.0 against digests the Go library writes
- Read the hadolint digest from the release's combined checksum file

## 0.8.1 (2026-11-27)

Memory claims side by side; faster shims, plans

Tasks that claim memory run side by side while the host has room for their
claims, a shim keeps its answers for each PATH it is called under, and planning
compiles each path pattern and asks about each path once.

### Changed

- Run tasks that claim memory side by side while the host has room

### Fixed

- Keep a tools exec answer file for each PATH a checkout is run under

### Performance

- Compile each path pattern once and ask the tree about a path once

## 0.8.0 (2026-11-26)

Rules by entry point and name, case ids by stem

A rule's allow can be limited to the entry points an import names or to the
names it takes, a files suite names its cases by their file stems, and a shim in
a root whose map does not read runs the next tool on PATH.

### Added

- Let a rule's allow limit the entry points an import names
- Let a rule's allow limit the names an import takes
- Name a files suite's cases by their file stems

### Fixed

- Run the next tool on PATH from a shim when the map does not read

## 0.7.0 (2026-11-26)

Served and built tools, accepts, newest pins

- Accept an action's findings in a file bound to its SHA-256
- benches/, __tests__/ and Deno's test.ts are committed test code
- Key a recipe by a unit's closure and check what its build read
- Let a rule forbid the dependencies outside the map
- Provide a tool built fresh in the checkout by a build action
- Reach a program's carried library from a map with carries-library
- Read a lines test's output section, and stop a lines parser at a line
- Resolve a stack's bindings by the aliases a unit declares
- Serve a program the checked tools its carried library declares
- Take webprobe's browsers from the store with the webprobe library
- A shim keeps the caller's cache variables, build flags and module paths
- Check served files by their inode and times, and verify whole copies
- Fail a tool whose map-written pin sources yield no version
- Move every library tool's default and pin to its newest release
- Resolve a map's range pin to the newest version the store holds
- Run every format check fresh unless --remember-format asks
- Share a map's download-only tool entries by their downloads' digests
- A fn after a gated use or under not(all(test, ...)) is no test code
- Build each work project in a cache directory of its own
- Cloud Run deploy no longer refuses its own arguments
- Count each task's exit failure as a finding of its own
- Deploy actions declare their logins' credentials by name
- End a deploy form's processes and release its secrets on an interrupt
- Every kubernetes cluster client receives an exported KUBECONFIG
- Fail a broken ref in a record no commit has added yet
- Filter a widened test task's findings other than failed tests
- gcloud runs receive a key-file login
- Guard the tree of a map below the top of its git work tree
- Hold betterleaks' ignore file when a few files are checked
- Keep a release published when a merge brings its record in unchanged
- Keep a tool's own executables to its root when shims run them
- Keep action secrets from output adapters, and mask what redaction missed
- Keep an owned file's permissions when relmap writes it again
- Keep large whole floats floats, and pair only real surrogates
- Keep the entries the local lock records when store gc collects by age
- kubectl and helm runs receive an exported KUBECONFIG
- Leave a probe's program to the tool a probing tool needs
- Let a repository's first commit through pre-commit
- Own the outputs a generator's variable names, however they are spelled
- Place a failed libtest test where it panicked, with its output
- plan run takes the action's arguments after --, as run does
- Point an acceptance's diagnostics at the line that writes it
- Read a path or subject that is not UTF-8 in coverage
- Read a release reached through both base and promotes as no cycle
- Read every value of a JSON stream, and a failed test build as no tests
- Read JSONC manifests with block comments and trailing commas
- Read no cargo error from what a test binary or its children write
- Read test --changed paths whole and unmerged paths as changed
- Read the history scan's diffs the same under any git configuration
- Read the lockfile forms pnpm 12 writes in node.install's probe
- Refuse a bin run through its own tool, and a lock that does not read
- Refuse an archive link that leaves its store entry through another link
- Report a release record filed above any day directory
- Resolve whole-version range pins, and keep pre-releases out of wildcards
- Run a secret source once for each secret it is asked for by name
- Say why an install's probe still fails after the install
- Scope a nested .gitattributes to its directory, read braces as git does
- Spell and continue pre-release versions part by part
- Split an action's {dirs} into batches as its {files} are
- Stage tool downloads and version listings under a name of each writer
- Store no more of a spilled stream than is read back
- Take a merged head's commits as ancestors in the pre-commit hook
- Take an absolute request path that lies inside the repository

## 0.6.0 (2026-11-24)

Identities bounded by history, KDL formatting

- Bound an old commit identity to the history it made
- Format every KDL document under the schema its class names
- Probe a pnpm install by what its lockfiles say, never by their times
- Read a wrapped scan pattern line as its declaration's own
- Send only the given token's header past a persisted one

## 0.5.0 (2026-11-24)

Identities over history, test binds, work crates

- Judge commit identities in merges, pushes and the whole history
- Bind a test case to a unit, held against what its engine derives
- Run a work-test directory's standalone crates as crates
- Type-check rust.check for another target triple
- Find more test shapes, links and unread test files in committed-tests
- Say what an uncommitted owned write changes; leave them with a flag
- Read worker bindings written as a bindings attribute
- Let a class inherit the classes it is read as
- Refuse a homebrew-tap delivery with no formula in vet map
- Create the GitHub App from a headless host
- Describe selecting work tests by owner through the work resolver
- Refuse a token the local setup-relmap action cannot use
- Document the immutable OIDC subject form for deploy identities
- Count a file its kind's judge cannot place as unchecked
- Take no cfg(not(test)) item for committed test code
- Lint an OpenAPI document when a file it references is asked for
- Read a YAML pin from the document of the file that holds it
- Install the first release of a go.mod go line without a patch
- Refuse an empty artifact download directory
- Request npm provenance only from public repositories
- Name the refused release call; document private Homebrew assets
- Trust the checkout in a container job
- Say saved plans only when the deploy probe saved one

## 0.4.0 (2026-11-23)

Deployments, commit policy, tools outside runs

- Deploy published releases to environments with relmap deploy
- Publish each sealed release at its release commit
- Name each target's settings and object keys; answer published releases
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
- Judge a tool's findings exit by the findings relmap read
- Install the hooks beside a shared core.hooksPath
- Scan merge resolutions, and skip text files over 500 KiB
- Read zone-less and unstamped answers in the cloud deploy probes
- Read the worker probe's messages in full; create namespaces in helm deploys
- Keep the built-in library when sources.kdl names no relmap source
- Check workflow run: scripts with shellcheck on any machine

## 0.3.0 (2026-11-22)

Pattern scans, graph exports, quieter runs

- Name the changelog exports' schemas
- Export the graph and delivery documents
- Send files over a size through git-lfs with an lfs rule
- Scan tracked files and history for declared patterns
- Let a map policy withhold a check that leaves files unchecked
- Evaluate check undeclared-import in vet map
- Accept changelog as a type under the conventional commit style
- Say the scan's excuses for one target and reason in one line
- Stop noting a dir source as unpinned before every verb
- Install relmap from the releases of its own repository

## 0.2.0 (2026-11-20)

Dependency rules, more test runners, faster runs

- Exit 3 from decide when it could not decide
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
- Hold every change record to the date folder of its newest commit
- Pass a test run whose every test action the map disables
- Write every --json document with keys in byte order
- Seed pytest-randomly and size pytest-xdist to the run's slots
- Answer release state per channel in every verb
- List many like skips of one action as one row
- Give the tools verbs one versioned JSON record stream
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
- Start each task as soon as what it waits for is done
- Keep formats and lints of files on the request under --dependents
- Remember clean format verdicts of unchanged inputs; --no-cache runs all
- Type-check TypeScript incrementally, the build information in the store
- Default --max-tools to the processors the run may use
- Read the map, configuration and changelog once per run
- Scan the files asked for with betterleaks as one directory
- Format without waiting for the type checker
- Run only the fixers a check calls for, and re-check only what they wrote
- Bring the profile library fixes together with the run verdicts

## 0.1.1 (2026-11-17)

First pinnable relmap release

- Keep the version of the relmap line in the workspace manifest
- Build from a committed lockfile and a pinned toolchain
- Run relmap check and the fixture suite on every change

## Older releases

- 0.1.0 (2026-11-16): Baseline of the first relmap development line
