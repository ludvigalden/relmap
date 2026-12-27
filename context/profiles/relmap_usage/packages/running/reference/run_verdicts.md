# Run verdicts

What `relmap check`, `fix`, `test` and `run` conclude from the tasks
they ran. Every run ends with one summary: the findings by severity,
the tests by status, a **state**, a **cause** naming the first reason
the state is not `complete`, and the exit code.

| State                | Exit  | When                                                                                        |
| -------------------- | ----- | ------------------------------------------------------------------------------------------- |
| `complete`           | 0 / 1 | everything planned ran and vouches for the request; 1 when something fails at the threshold |
| `partial`            | 3     | the run was interrupted, or a task was killed at its time limit                             |
| `withheld`           | 3     | a tool error, a prominent skip or a withheld member means the result cannot vouch for it    |
| `vacuous`            | 3     | nothing ran, or no test action asked for executed a test                                    |
| `disabled`           | 0     | a `test` run planned nothing because the map disables every test action it asks for         |
| `no-committed-tests` | 0     | a `test` run executed no test where the committed map holds the tree to no test code        |

A malformed request (an unknown flag, a path outside the repository or
missing, an action that does not exist, a kind the verb does not run)
exits 2, its summary record `vacuous` with the cause `usage`, however
it is malformed. A map the run cannot start from (one that does not
read or vet, or whose declarations conflict when the run is planned:
two formatters over one file, actions ordered in a circle) also exits
2, with the cause `map-invalid`. A request that is well formed and selects nothing is not
malformed: it is `vacuous` (`no-targets`), exit 3. Findings are listed
whatever the exit.

Files of a `check` or `fix` request that no action in effect selects
were checked by nothing. A file that an action on files or directories
selects, but whose group of a kind holds it under no target, was not
checked by that action either: a `.rs` file under no crate, for which
the plan skips `rust.rustfmt` as `no-targets: 1 file(s) lie under no
rust-crate`. Both are unchecked. By default they do not change the
state; the summary counts them (`unchecked`) and a note names the
first few, the second sort with each action and kind. A
map that writes `policy { unchecked withhold }` has them withhold the
verdict of `relmap check`: the run is `withheld` with the cause
`unchecked`, exit 3, never `complete`, and each such file is named
with `RELMAP-EXE026`. The policy is for `check` alone: `fix`, `plan`
and the pre-commit hook keep the count and the note.

## Tasks and their causes

Each task ends `clean`, `findings`, `changed` (a writing form changed
files), `error` (the tool failed: neither a finding nor a pass),
`skipped` or `unverified`. A task that is not clean names one cause:

- an exit code its form lists neither as `ok` nor as `findings` is
  `unexpected-exit`; a `findings` exit with nothing parsed is
  `nonzero-no-findings`, except under the `exit` parser, whose finding
  is the failure itself with the output's tail as its detail; output
  the parser cannot read is `unparseable-output`;
- `timeout`, `killed`, `spawn-failed`, `interrupted`,
  `output-truncated`; `vacuous` and `test-count-mismatch` (below);
  `incomplete`, where a parser declared `incomplete` read a finding
  (the findings are kept);
- `fix-escape` and `fix-reverted` (see Fixing), `generate-escape`,
  `writer-failed` (a writing form failed); `outcome-error`, where an `outcome error` rule matched;
  `parser-invalid`; `unresolved-placeholder`.

Each is a tool error: it never counts as a finding, never blocks
another action, and withholds the verdict. `reference/exit_and_error_codes.md`
gives each its `RELMAP-EXE*` code. A finding's path is made relative
to the repository from the task's working directory; a finding outside
the repository keeps its message and loses its path.

## Widened tasks

A task that runs on more than the request asks for (one file of a
crate, with a tool that runs per crate; any file of a group whose
form hands its tool none of its members, no `{files}`, `{dirs}` or
`{members}`, so that the tool covers whatever it finds from the
directory it runs in, when the request does not hold that directory)
is `widened`: only its
findings inside the request are kept, and a finding located on what
contains the request (its package, its unit) is kept too. The filter
applies to findings, never to the task's status: a widened task whose
tool failed, or whose every finding lies outside the request while
its exit says failure, is `unverified` (`outside-request`), and the
run is `withheld`, not clean. Where every finding it read lies below
the threshold (Findings and the threshold, below), the threshold
judges the exit, and the task is `clean` for the request. A test action's failures are the
exception: a failing test is kept wherever its file lies, since a
request for a source file runs the tests that exercise it, and those
lie elsewhere. An action declared `narrow skip` is not
widened: it is skipped (`cannot-narrow`) unless the request covers its
group.

## Skips

Every action in effect that produced no task, and every task that did
not run, is listed with a reason: `no-targets`, `disabled`,
`subsumed`, `superseded` (tool choice gave every file the task would
serve to another action; the evidence names it and its signals),
`config-missing`, `cannot-narrow`, `blocked-by`, `opt-in`
(declared `default=off`, or carrying a label not asked for with
`--with`), `unscoped`
(a `scoped` action no label holds back, on a request that names no
path; asked for by its label or by name there, the request is refused,
`RELMAP-REQ038`), `no-committed-tests` (a test task that executed no
test where the map holds the tree to no test code; see below), a
reason an
`outcome skip` rule declares, or one of the prominent reasons:
`prerequisite-failed`, `needs-install` (an install action the task
needs, such as a package install or a vendored tree, whose probe does
not hold, typically after a checkout or rebase changed what it installs
from: the detail names the `relmap install --only NS.ACTION [PATH]`
that installs it, and the verb's `--install` installs it first in
place of the skip), `tool-missing`,
`tool-unusable`, `tool-pin-mismatch`, `network-denied`,
`credentials-missing` (a secret the task requires is yielded by no
source and its tool keeps no login: `RELMAP-EXE030` names the secret,
each source tried and the tool's login hint) and `other-platform` (the
action is bound to platforms this host is not one of:
`RELMAP-EXE093`) and `no-base` (an action on commits, or the `commits`
task, with no base: no `--base`, no upstream, and no default branch on
`origin`, or with a range git cannot list; the detail says which). Under `--platform`, an action bound to no platform is
the listed skip `unbound`. A prominent
skip withholds the verdict (exit 3), except a `prerequisite-failed`
whose prerequisite's findings fail the run by themselves (Gates, below);
the others are listed and do not.
An action planned only because another one needs it, or as a gate, is
listed only for a prominent skip: the install of a package manager that
locks nothing here, or a type check of a unit without a configuration,
is not needed there.

## Tests

A test action vouches for the tests it **executed**: passed plus
failed. One that executed none is a tool error (`vacuous`,
`RELMAP-EXE004`) whatever else it reported: tests that were all
skipped, or a warning printed beside `running 0 tests`, do not make it
green. Its findings are still listed. A test action must therefore
read test verdicts; one whose parsers cannot (an `exit` parser alone)
is refused by `vet map` (`RELMAP-RUN023`). A parser that declares the
tool's total and reads neither a verdict nor that total makes the
output unreadable (`unparseable-output`), unless the exit says findings
and the task's other parsers read an error: the tool stopped before
any test ran (a test build that failed, a lock `--locked` refused),
and the task is `vacuous` with those findings listed.

A test action may pass itself by where its engine says there is
nothing to run (an `outcome skip`, such as pytest's exit 5, "no tests
collected"): its task is skipped with the declared reason, which
withholds nothing. A run in which every test task asked for passed
itself by so, or was skipped for any other reason that is no failure,
executed no test and vouches for none: it is `vacuous`, exit 3, with
the first such task's reason as its cause, whatever else (a build, an
install) ran beside them. One test task that executed a test makes the
run complete as usual, the skips listed beside it.

A `relmap test` run in which every test action the request asks for
is taken out of effect by the map's own `disable`, and nothing else
was planned, ran or withholds, is `disabled`, exit 0, with no cause:
the repository says it runs no tests, and the run reports that rather
than a tool error. The disabled actions are listed as skips. A run
that is empty for any other reason stays `vacuous`, exit 3: a map with
no test action at all, a request path or `--only` no test action in
effect selects, an action declared `default=off` that nobody enabled,
or a test task that passed itself by. Work runs (`--work`) and the
other run verbs have no `disabled` state.

Where the committed map holds the whole tree to no committed test code
(`policy { committed-tests strict }`) and makes no `tests allow`
exception, the tree has no test for a test action outside a suite to
run, and `relmap check` refuses any that comes in (authoring
`reference/committed_tests.md`). There a `relmap test` run of the
committed tree that finds none is what the policy says, not a tool
error:

- A test task, not a suite's batch, whose parsers read the tool's
  verdicts and found no test at all, and which reports no finding,
  passes itself by: it is skipped as `no-committed-tests`. A test it
  skipped, a finding (a test build that failed), or a parser that reads
  no verdict keeps it `vacuous`, as anywhere.
- A run that asked for test actions and executed no test is
  `no-committed-tests`, exit 0, with no cause, when every test task
  passed itself by so and every other test action was skipped as
  `no-targets`, `config-missing`, `opt-in`, `unscoped`, `subsumed`,
  `superseded` or by the map's own `disable`, and nothing else
  withholds it: no tool error, prominent skip or timeout, no request
  path nothing selects, no suite case selected or left unrun, and no
  finding. A test that ran makes the run `complete` as usual.

The policy line of a `map.local/` document does not count here, nor
does it for a work run (`--work`), whose work tests are what it asked
for: both stay `vacuous` where nothing ran. Neither do an action
declared `default=off` and named but not enabled, or a reason an
`outcome skip` rule declares (`--allow-skip` lets a prominent skip
through as one).

A failed test the output gives no place (no file) is one test of one
task: the same test name failing in two units is two failures, in the
test counts and in the findings alike.

## Work tests

`relmap test --work` reports a `work` record after each task that
placed work tests, one per work test: its `path` (the work file),
`mirror` (the repository path it mirrors), `placed`, `method`
(`overlay`, `template`, `copy`, `project`), `task`, `status` and `tests`, and a
`detail`. The human view lists them under their task. A work test is
`passed` or `failed` by the tests attributed to it (by the file a
record names, else by the names it declares); one with no executed
test attributed is `vacuous`, and makes its task the tool error
`vacuous`; one that does not compile is `error`, its task
`work-not-compiled`, and the others of its group `vacuous`. A work
project (a standalone crate, run as a whole where it lies) has one row,
named by its file (`Cargo.toml`): every test its task ran is its own,
and one that does not build is `error`, its task `work-not-compiled`.
A task
whose placement failed is `work-placed-exists` or
`work-placement-failed`. Every finding and test record names the work
file, not where it was placed.

A work run also writes a `work-dir` record for each work-test directory
it was given, before its tasks (`dir`, `boundary`, `ref`, `label`,
`requested`), and its `work` records carry a `reason`, `null` for a
work test a task ran. A file of a work-test directory that nothing ran
has a `work` record with no task, status `skipped` and its `reason`
(`label`, `disabled`, `not-selected-by-only`, `config-missing`,
`no-work-block`, `not-a-test`, `link-leaves-directory`); any such
record withholds the verdict with the cause `work-skipped`, exit 3. A
run whose directories hold no work test plans no task and is vacuous.
A reference the resolver lists as unavailable withholds the run with
the cause `work-unavailable`, and an answer relmap does not read with
`work-resolve-protocol`; in both nothing runs, and the summary is
`vacuous`, exit 3.

The summary record of a work run carries two members no other summary
has: `"scope":"work"` and `"work":{"dirs":N,"tests":N,"boundary":…}`
(`checked`, `unchecked`, `outside-repository`, or `null` without a
directory). So does the summary of a work run that was refused. The
summary line of the human view ends `; scope: work`, and `;
work-boundary: unchecked` after it when git could not be asked about a
directory inside the repository (authoring
`reference/work_tests.md`).

## Findings and the threshold

Findings are de-duplicated across tasks on their path, range, rule and
message; every count is computed from that one list. When two tools
report one finding at different severities, the higher severity is
kept (and it is fixable when either says so).

Any finding fails a complete run (exit 1) unless `--fail-on SEVERITY`,
or the map's `fail-on`, raises the threshold.

The threshold also judges a tool's findings exit (its exit code, or an
`outcome findings` rule), wherever relmap reads each finding's severity
from what the tool printed: a task whose exit says it found something,
and whose every finding its parsers read lies below the threshold,
fails nothing. Its findings are listed, the task is `findings`, the run
is `complete` and exits 0, and a note names the task (the first, and
how many more). A finding read outside the request counts too: one at
the threshold keeps the exit's verdict.

A tool's own verdict stands wherever relmap cannot read the findings
behind it. A findings exit under the `exit` parser, whose finding is
the failure itself whatever severity the map gives it, fails the run
however the threshold lies: the run stays `complete`, exits 1, and a
note names the task. A findings exit the parsers read nothing of
(`nonzero-no-findings`), output they cannot read
(`unparseable-output`), and an exit that is neither `ok` nor
`findings` (`unexpected-exit`, a tool that could not run) or a signal
(`killed`) are tool errors: the run is `withheld`, exit 3, never
passed by the threshold. A prerequisite's findings exit still means
that what it was to produce cannot be relied on, whatever its findings
(Gates, below).

## Order

A task starts as soon as everything it waits for has ended and the
limits allow it (`--max-tools`, `slots`, `exclusive` keys, memory):
what it `needs`, the gates over it (unless every one of them is
`speculative`), the writers before it (writers run one at a time, in
plan order, and a fixer only once every task that reads the tree has
ended), and, for a task that reads the tree, the generators that write
before it. A batch claimed exclusive (`claim exclusive`,
`reference/suite_runs.md`) starts only once no other task runs, and no
task starts beside it, or ahead of it from behind it in plan order,
until it has ended. Nothing else holds it back: a task waits for no
unrelated one, whatever the phase `plan` shows for it. A prerequisite runs only
once a task that needs it is about to run, the gates over that task
having let it through. Records are reported in plan order, however the
tasks ran.

Among the tasks that could start, the longest expected starts first: a
batch the latest finished green run of the same work in a store of the
same state measured, or one of a suite such a run ran
(`reference/suite_runs.md`, The longest batches first) is tried before
a shorter one and before every task with no such run, and a gate or
build such a batch waits for ranks with it; the rest, and ties, keep
plan order. Only the order changes: which tasks run, their
limits and what each waits for, the writers' plan order and what an
exclusive batch holds back are as above, judged by plan order.

## Gates

A member a gate withholds (a unit that does not compile is not linted)
was not verified by the actions the gate blocked. That is no loss when
the finding that blocked it fails the run by itself at the threshold:
the run is `complete` and exits 1. When it does not (a gate with
`level=warn` and `--fail-on error`, or a blocking finding outside the
request), the verdict is `withheld` with the cause `blocked-by`, exit 3.

The same holds for a task skipped because something it `needs` failed
(`prerequisite-failed`): when the prerequisite failed with findings
that fail the run by themselves at the threshold (a build that does
not compile, for the self-check that runs what it builds), the skip
withholds nothing and the run is `complete`, exit 1. A prerequisite
that failed as a tool, or whose findings lie below the threshold,
leaves the skip prominent: `withheld`, exit 3.

A gating action is planned for the members the requested actions
cover: asking only for a repository-level action attached to no unit
plans no gate.

## Fixing

`relmap fix` first runs the check forms over the request, as `check`
would. A fixer whose action's check tasks over its group all ended
clean has nothing to fix and is not run (a note names it); a fixer
whose check found something, or whose action has no check form, runs.
The writing forms run one at a time over any file they share, in each
library's `fix-order`, after their gates; a gate or prerequisite the
first check already ran is taken as it ended there, not run again; a
member that does not compile is handed to no fixer, and generated
outputs are no fixer's to write. Each fixer is planned over the tree as
the fixers before it left it: once one of them wrote, the map is read
again and the fix planned again, so a file an earlier fixer removed is
no member of a later one, and a file it created is a member of every
later fixer that selects it. A fixer whose check found nothing to fix
still runs, after a fixer the check called for, over the files the
fixers before it wrote, and only those. Then the check forms run again over
the same request, planned over the tree as the fixers left it (a file
a fixer removed is no member of a check, and a file it created is
checked as any other), and that check is the verdict: where no fixer wrote
anything the first check is the verdict as it stands, and otherwise a
format check over files none of whose files, configuration or claimed
ignore files a fixer wrote is taken over from the first check, while
every other check (type checks, lints, checks of units, workspaces and
the repository, which read more than their members) runs again. A fixer that breaks a member
which had passed its gate has the member put back (`fix-reverted`); the
gate runs again over the members the fixer changed and left in place.
Owned files relmap writes before a run plans are in the tree the run
plans over.
Under a request narrower than a fixer's group, the fixer runs on the
group and every file outside the request it changed is put back and
reported, unless `--widen` keeps them.

A fixer may change what it was given and nothing else. Every file it
could have touched is hashed before and after: its members, the files
beside them, and every file in a directory it made there, however deep
(up to 10,000; a directory a tool declares with `prune` is its build
output and is not looked at). A write outside what it was given is put
back (a file it made is removed, with the directories it made) and the
task fails with `fix-escape`. A write it made beside the repository,
outside it, is reported the same way and cannot be put back. A fixer
the run's interrupt ended has what it wrote put back, as a fix guard
would, and says so.

## Remembered format verdicts

Every task runs fresh by default: no verdict of an earlier run is
taken. With `--remember-format`, a format check over files
(`kind=format`, on files or directories) that ends clean under `check`,
or the first check of `fix`, is remembered for the checkout, and the
next run with `--remember-format` whose task is the same over the same
inputs is clean without running it, noted `clean on these inputs
before: not run again`. A run without the flag neither takes nor keeps
such a verdict. Its inputs are this build of relmap,
the task (action, group, members, arguments, variables, environment,
and the request), each tool it runs as resolved here, and the content
of every file it was given or could format, of its configuration and
of the files its claims read, and of every file directly in each
directory from those files up to the root, where formatters look for
their configuration. Only a clean verdict is remembered: a check that
found anything, failed, or was skipped runs every time, as does every
other kind. `--no-cache` runs every format check even beside
`--remember-format`. The verdicts are kept
in the tool store per checkout and go with it (`store gc`).

## Reading passes leave the tree as it was

`check`, `test` and the re-check of `fix` only read the tree. In a git
work tree, relmap records the paths git shows modified or untracked
(ignored paths aside), each with a hash of its content, before such a
pass, and reads them again when it ends: the whole of a `check` or a
`test` run, and the re-check of a `fix` once its fixers have written,
so what a fixer wrote stands and only what the re-check changed is
held against it. A path that entered or left the set, or whose content
changed, is reported by a task record `tracked-tree` with the cause
`tree-modified` (`RELMAP-EXE071`), and the run is withheld: a check
that rewrites what it checks (a linter obeying a `fix = true` of its
own configuration, a build that updates a lockfile) has not checked
what is there. The record names the tasks that ran over each changed
path (`written while NS.ACTION@GROUP ran over it`); tasks run side by
side, so these are suspects, and `--max-tools 1` runs them one at a
time. What changed is reported, not put back. Paths under `map.local/`
are relmap's own and are left out; outside a git work tree there is
nothing to compare and no record. A test run over suites is held to
the same guard from before its discovery (`reference/suite_runs.md`);
`test --work` places its work tests in the tree and takes them out
again, and is held to it only where it hands cases to a suite.

## Killed and cut-short tasks

Every task has a time limit: the action's `timeout`, else 5 minutes
for `format`, 10 for `generate`, 15 for `typecheck` and `lint`, 30 for
`test`, `build` and `install`, and an hour for `run`; a task killed
at it says the limit and where it came from. At the limit the task's process group is
asked to end, given its action's `grace` (5 seconds unless it declares one), then killed. A task killed at it (`timeout`), or ended
by the run's interrupt (`interrupted`), keeps what it had said by then:
its task record and each of those findings carry `"partial": true`
(the key is written only when true), the human view notes it, and the
run is `partial`, exit 3.

A task's output is read back for interpretation up to
`--output-limit KIB` per stream (256 MiB by default); what goes beyond
the 16 MiB kept in memory passes through a file in the run's scratch
directory. Output longer than the limit, or a stream whose spill file
could not be written, is not all there: the task fails with
`output-truncated` (`RELMAP-EXE025`), keeps what was read, marked
partial, and a note says how much was read or dropped. It is never
judged on part of what it said.

## Scratch

Each run makes one private directory under
`$TMPDIR/relmap-scratch-<uid>/` (else `/tmp`, else
`~/.cache/relmap/scratch`) and removes it at the end; the roots of runs
that died are swept by the next. The shared `relmap-scratch-<uid>`
directory must be a real directory (not a link) owned by the user; one
that is not is left alone, nothing is made or swept through it, and the
next location is used, with a note.

## Allowed skips

`--allow-skip REASON` lists a prominent skip of that reason without
letting it withhold the verdict. It accepts `network-denied` (an
`--offline` run that leaves out the tasks needing the network, by
choice), `credentials-missing` (a run that knowingly leaves out the
tasks whose credentials this machine does not have) and
`other-platform` (a run that leaves the actions bound to another
platform to a host of it). A skip that leaves what was asked unverifiable, such as
`tool-missing`, `tool-unusable`, `tool-pin-mismatch`, `needs-install`
or `prerequisite-failed`, is never allowed: naming one is a usage
error, and such a skip always withholds the verdict.

## Interactive tasks

An interactive `run` action owns the terminal while it runs, and still
has its time limit: at the limit its process group is asked to end,
given the grace period, and killed, and the run is `partial`. The run
waits for what the session left running in its group once the session
itself ended, within the same limit.
