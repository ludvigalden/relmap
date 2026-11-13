# Run verdicts

What `relmap check`, `fix`, `test` and `run` conclude from the tasks
they ran. Every run ends with one summary: the findings by severity,
the tests by status, a **state**, a **cause** naming the first reason
the state is not `complete`, and the exit code.

| State      | Exit  | When                                                                                         |
| ---------- | ----- | -------------------------------------------------------------------------------------------- |
| `complete` | 0 / 1 | everything planned ran and vouches for the request; 1 when something fails at the threshold |
| `partial`  | 3     | the run was interrupted, or a task was killed at its time limit                              |
| `withheld` | 3     | a tool error, a prominent skip or a withheld member means the result cannot vouch for it    |
| `vacuous`  | 3     | nothing ran                                                                                  |

A malformed request (an unknown flag, a path outside the repository or
missing, an action that does not exist, a kind the verb does not run)
exits 2, its summary `vacuous` with the cause `usage`, however it is
malformed. A request that is well formed and selects nothing is not
malformed: it is `vacuous` (`no-targets`), exit 3. Findings are listed
whatever the exit.

## Tests

A test action vouches for the tests it **executed**: passed plus
failed. One that executed none is a tool error (`vacuous`,
`RELMAP-EXE004`) whatever else it reported: tests that were all
skipped, or a warning printed beside `running 0 tests`, do not make it
green. Its findings are still listed. A test action must therefore
read test verdicts; one whose parsers cannot (an `exit` parser alone)
is refused by `vet map` (`RELMAP-RUN023`).

A failed test the output gives no place (no file) is one test of one
task: the same test name failing in two units is two failures, in the
test counts and in the findings alike.

## Findings and the threshold

Findings are de-duplicated across tasks on their path, range, rule and
message; every count is computed from that one list. When two tools
report one finding at different severities, the higher severity is
kept (and it is fixable when either says so).

Any finding fails a complete run (exit 1) unless `--fail-on SEVERITY`,
or the map's `fail-on`, raises the threshold. The threshold applies to
findings, never to a tool's own verdict: a task whose exit code (or an
`outcome` rule) says it found something fails the run even when every
finding it reported lies below the threshold; the run stays
`complete`, exits 1, and a note names the task.

## Gates

A member a gate withholds (a unit that does not compile is not linted)
was not verified by the actions the gate blocked. That is no loss when
the finding that blocked it fails the run by itself at the threshold:
the run is `complete` and exits 1. When it does not (a gate with
`level=warn` and `--fail-on error`, or a blocking finding outside the
request), the verdict is `withheld` with the cause `blocked-by`, exit 3.

A gating action is planned for the members the requested actions
cover: asking only for a repository-level action attached to no unit
plans no gate.

## Fixing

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

## Killed and cut-short tasks

Every task has a time limit. A task killed at it (`timeout`), or ended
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
letting it withhold the verdict. It accepts `network-denied` alone (an
`--offline` run that leaves out the tasks needing the network, by
choice). A skip that leaves what was asked unverifiable, such as
`tool-missing`, `tool-unusable`, `tool-pin-mismatch`, `needs-install`
or `prerequisite-failed`, is never allowed: naming one is a usage
error, and such a skip always withholds the verdict.

## Interactive tasks

An interactive `run` action owns the terminal while it runs, and still
has its time limit: at the limit its process group is asked to end,
given the grace period, and killed, and the run is `partial`. The run
waits for what the session left running in its group once the session
itself ended, within the same limit.
