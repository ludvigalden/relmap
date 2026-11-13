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

A malformed request (an unknown flag, a path outside the repository,
an action that does not exist) exits 2. Findings are listed whatever
the exit.

## Tests

A test action vouches for the tests it **executed**: passed plus
failed. One that executed none is a tool error (`vacuous`,
`RELMAP-EXE004`) whatever else it reported: tests that were all
skipped, or a warning printed beside `running 0 tests`, do not make it
green. Its findings are still listed. A test action must therefore
read test verdicts; one whose parsers cannot (an `exit` parser alone)
is refused by `vet map` (`RELMAP-RUN023`).
