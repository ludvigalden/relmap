# Exit and error codes

## Exit strata

| Code | Stratum  | When                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ---- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0    | clean    | the run found nothing to report, or reported only warnings and info                                                                                                                                                                                                                                                                                                                                                                                             |
| 1    | findings | any error-level diagnostic (a schema violation, an uncovered commit under the error policy, a drifted version file, a lock that must be re-created), or a load failure: a declaration that cannot be read, a git command that failed                                                                                                                                                                                                                            |
| 2    | usage    | the command line was wrong: an unknown verb, subcommand or flag, a missing required argument (`relmap export` without `--out`, `relmap lock` with neither `--check` nor a subcommand, `relmap decide` without `--branch`), a target relmap does not export, or an argument naming no usable path (a `--root` that cannot be opened, a line the branch publishes nothing on)                                                                                     |
| 3    | withheld | the result cannot vouch for what was asked (`check`, `fix`, `test`, `install`, `run`, `plan`, `tools`, `decide`, and the verbs that read commits in a shallow checkout): a tool error, a prominent skip, a cut-short or interrupted task, a request nothing selects, a file of a `check` nothing checked under `policy { unchecked withhold }`, a `scan` whose window of history cannot be read, a tool that cannot be had, or a `decide` that could not decide |

The run verbs (`check`, `fix`, `test`, `install`, `run`) exit 0 or 1
only when their verdict is complete, and 3 otherwise;
`reference/run_verdicts.md`. They and `relmap plan` exit 2 when the
request is malformed (cause `usage`: an action with no form the verb
runs among them) or the map cannot be planned from (cause
`map-invalid`: it does not read or vet, two formatters select one file,
actions are ordered in a circle). `relmap tools` exits 3 when a tool cannot be had, and
`tools outdated` 1 when a lock is behind; `relmap tools exec` exits
with the code of the tool it runs, and 3, never 1 or 2, for every
failure of relmap's own; `relmap store verify` exits
1 when an entry is no longer what was installed.

`relmap decide` exits 1 when it decided and a decision is `error`, and
3 when it could not decide at all and printed no decision: the map or
the changelog does not load, the remote's tags cannot be read, the
coverage walk, the derivation or the delivery order stops, or a
version file a decision cites is stale. A malformed command line is
still 2.

`relmap export` exits 1 and writes no file when the delivery document
it is asked for cannot be written: the map or the changelog fails
`vet`, a version file is missing or stale, or the lines cannot be put
in delivery order (`reference/exports.md`).

`relmap refs check` and `relmap list refs` exit 3 instead of 1 when
the only refs that do not resolve are behind the cut of a shallow
checkout; `coverage`, `decide`, `explain`, `changes draft`, `changes
place` and `lock suggest` exit 3 instead of 0 when the cut keeps them
from seeing what they judge; for `decide` that includes a release
commit at the cut, where the cut, not the history, makes the record
look touched. Each ends with the line that says so
(`reference/verbs.md`, "Shallow checkouts").

`--help` and `--version` exit 0.

## The error-code registry

Every finding carries a stable `RELMAP-<AREA><NNN>` code. A code is
never renumbered or reused; new behaviour gets a new code. The level
below is the one the code takes unless the map's configuration sets
the condition's severity itself; `error` fails the run, `warning` and
`info` never do.

| Code           | Level   | Condition                                                                                                                                                                                                                          |
| -------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-MAP001  | error   | a workspace override repeats the path and kind of an earlier one                                                                                                                                                                   |
| RELMAP-MAP002  | error   | a unit override repeats the path or selector of an earlier one                                                                                                                                                                     |
| RELMAP-MAP003  | error   | a unit selector names parts to include, which no single component could contain                                                                                                                                                    |
| RELMAP-MAP004  | error   | a selector the map writes matches no component                                                                                                                                                                                     |
| RELMAP-MAP005  | warning | a file is matched by no class; `vet map` alone (the unknown-unit policy decides)                                                                                                                                                   |
| RELMAP-MAP006  | error   | a file matches several classes equally and no `overrides` orders them                                                                                                                                                              |
| RELMAP-MAP007  | error   | a marker file that must hold a key cannot be parsed                                                                                                                                                                                |
| RELMAP-MAP008  | error   | an `apply` names a profile the library does not hold                                                                                                                                                                               |
| RELMAP-MAP009  | error   | a unit claims two identifiers in one dimension and the map declares none to settle it                                                                                                                                              |
| RELMAP-MAP010  | error   | an identity template names a variable or filter relmap does not know                                                                                                                                                               |
| RELMAP-MAP011  | error   | a file an identity rule reads cannot be parsed                                                                                                                                                                                     |
| RELMAP-MAP012  | error   | a manifest an inference reads cannot be parsed                                                                                                                                                                                     |
| RELMAP-MAP013  | error   | an exclude's `dir` value is no single directory name                                                                                                                                                                               |
| RELMAP-MAP014  | warning | a manifest takes a dependency from a path that leaves the repository, and no `repository` declares a checkout there; `vet map` alone                                                                                               |
| RELMAP-MAP015  | error   | a `repository` has a `checkout` that is absolute or stays inside the repository, or an `origin` that names no host and repository                                                                                                  |
| RELMAP-MAP016  | error   | a `target` takes a setting its kind does not, names no `registry` (oci-registry) or no bucket `url` (object-store), or has a `key` that names an unknown placeholder or no `{file}`                                                |
| RELMAP-LINK001 | error   | a unit reference names no component, or a part path no file                                                                                                                                                                        |
| RELMAP-LINK002 | error   | a line names a channel the changelog configuration does not declare                                                                                                                                                                |
| RELMAP-LINK003 | error   | a release record names a line the map does not declare                                                                                                                                                                             |
| RELMAP-LINK004 | error   | a release's compatibility entry names a line the map does not declare                                                                                                                                                              |
| RELMAP-LINK005 | error   | a release is on a channel the changelog configuration does not declare                                                                                                                                                             |
| RELMAP-LINK006 | error   | a release is on a channel its line does not list                                                                                                                                                                                   |
| RELMAP-LINK007 | error   | a change names a category the changelog configuration does not declare                                                                                                                                                             |
| RELMAP-LINK008 | error   | a change touches a path no component, part, or input claims                                                                                                                                                                        |
| RELMAP-LINK009 | error   | a change carries a note for a unit the map does not hold                                                                                                                                                                           |
| RELMAP-LINK010 | error   | a release's notes file is for a component outside the release's line                                                                                                                                                               |
| RELMAP-LINK011 | error   | a release of a line declaring `compat with=LINE required=#true` has no compatibility entry for LINE                                                                                                                                |
| RELMAP-COV001  | error   | an exemption subject carries the breaking marker, which no exemption may cover                                                                                                                                                     |
| RELMAP-COV002  | error   | an exemption subject has no form the matcher accepts                                                                                                                                                                               |
| RELMAP-COV003  | error   | an exemption guard names no line and no path, so it never holds                                                                                                                                                                    |
| RELMAP-COV004  | error   | a negated exemption carries a guard, which it cannot use                                                                                                                                                                           |
| RELMAP-COV005  | error   | an exemption guard names a line the map does not declare                                                                                                                                                                           |
| RELMAP-COV006  | error   | a commit adds a change record and stages a path that change touches                                                                                                                                                                |
| RELMAP-COV007  | warning | a referenced commit changes a unit no change referencing it touches                                                                                                                                                                |
| RELMAP-COV008  | error   | an in-scope commit that reaches a release line is accounted for by no change and no exemption                                                                                                                                      |
| RELMAP-COV009  | error   | the configured coverage floor names a commit the repository's history does not hold                                                                                                                                                |
| RELMAP-COV010  | error   | `coverage --base` or `changes draft --base` names no commit, or one that shares no history with HEAD                                                                                                                               |
| RELMAP-COV011  | error   | an `exempt-commit` names a commit the repository's history does not hold                                                                                                                                                           |
| RELMAP-COV012  | warning | an `exempt-commit` names an in-scope commit a change references as well, so it excuses nothing                                                                                                                                     |
| RELMAP-COV013  | info    | an `exempt-commit` applies: the commit and the reason, on every run that judges it                                                                                                                                                 |
| RELMAP-HOOK001 | error   | a staged change or rewrite record names a commit that is not an ancestor of HEAD                                                                                                                                                   |
| RELMAP-HOOK002 | error   | a change record is staged together with a path it touches                                                                                                                                                                          |
| RELMAP-HOOK003 | error   | a release record is staged while its line has uncovered commits                                                                                                                                                                    |
| RELMAP-HOOK004 | error   | a hook file exists that relmap did not write                                                                                                                                                                                       |
| RELMAP-HOOK005 | error   | during a merge, rebase, cherry-pick or revert, a file is staged with its conflict markers (the checks duty)                                                                                                                        |
| RELMAP-HOOK007 | error   | a path under `map.local/` is staged                                                                                                                                                                                                |
| RELMAP-WORK003 | error   | a work test mirrors a directory the repository does not have (refuses `test --work`, exit 2)                                                                                                                                       |
| RELMAP-WORK007 | error   | a work block or a repository `work` node cannot be carried out as written: two nodes in a layer, a resolver `run` without `{ref}`, a block on an action that is not a test, a bad place rule or edit; a retired `work "ROOT"` node |
| RELMAP-WORK008 | error   | a work-test directory is the repository root or a directory above it: `work-dir-escapes` (refuses `test --work`, exit 2)                                                                                                           |
| RELMAP-WORK009 | error   | a work-test directory inside the repository is not ignored by git: `work-dir-not-ignored` (refuses `test --work`, exit 2)                                                                                                          |
| RELMAP-WORK010 | error   | git tracks, or has staged, a file of a work-test directory: `work-dir-tracked` (refuses `test --work`, exit 2)                                                                                                                     |
| RELMAP-WORK011 | error   | two work files of one run mirror one repository path: `work-mirror-collides` (refuses `test --work`, exit 2)                                                                                                                       |
| RELMAP-TAG001  | error   | a remote tag's object is not in the repository, so its annotation cannot be read without a fetch relmap never makes                                                                                                                |
| RELMAP-TAG002  | error   | a remote tag is lightweight or names no tag object, so it carries no identity annotation                                                                                                                                           |
| RELMAP-DEC001  | error   | the commit coverage is assumed at names no commit                                                                                                                                                                                  |
| RELMAP-DEC002  | error   | the commit coverage is assumed at is no ancestor of HEAD                                                                                                                                                                           |
| RELMAP-DEC003  | error   | the runtime edges between lines order them in a cycle                                                                                                                                                                              |
| RELMAP-RULE001 | error   | a dependency rule is broken: a path from a unit `from` selects reaches a unit it forbids, avoiding every `via` unit                                                                                                                |
| RELMAP-RULE002 | error   | units depend on one another in a cycle over the edge kinds `check cycles` lists                                                                                                                                                    |
| RELMAP-RULE003 | warning | `check undeclared-import` has nothing to read: no file belongs to a kind that infers imports, or a file cannot be read                                                                                                             |
| RELMAP-RULE004 | error   | a source file imports a unit of another component that no manifest of the file's component depends on (`check undeclared-import`)                                                                                                  |
| RELMAP-LOAD001 | error   | a declaration family, one of its documents or the changelog index cannot be read from disk                                                                                                                                         |
| RELMAP-LOAD002 | error   | a declaration family's directory holds no `.kdl` document                                                                                                                                                                          |
| RELMAP-LOAD003 | error   | the repository's areas cannot be walked                                                                                                                                                                                            |
| RELMAP-LOAD004 | error   | `changelog/config.kdl` reads but settles no configuration                                                                                                                                                                          |
| RELMAP-OUT001  | error   | a document relmap writes holds a value its one JSON encoding cannot carry (a number that is not an integer)                                                                                                                        |
| RELMAP-LEN001  | error   | a text is longer than the changelog configuration allows                                                                                                                                                                           |
| RELMAP-PATH001 | error   | a release record sits in a directory named by a bare version instead of `<line>-<version>`                                                                                                                                         |
| RELMAP-PATH002 | error   | a release record declares a line or version its path does not name                                                                                                                                                                 |
| RELMAP-PATH003 | error   | a change or rewrite record is not filed at `<family>/YYYY/MM/DD/<slug>.kdl`                                                                                                                                                        |
| RELMAP-PATH004 | error   | a record's date directories do not name a calendar day                                                                                                                                                                             |
| RELMAP-PATH005 | error   | a change record's date directory is not the UTC day of the newest commit it names                                                                                                                                                  |
| RELMAP-REL001  | error   | a release is dated before a change it includes                                                                                                                                                                                     |
| RELMAP-REL002  | error   | a release is not greater than a release dated earlier in its line and channel                                                                                                                                                      |
| RELMAP-REL003  | error   | a prerelease is not greater than the line's stable releases dated earlier                                                                                                                                                          |
| RELMAP-REL004  | error   | a release's compat range is not in the accepted npm comparator form                                                                                                                                                                |
| RELMAP-RWR001  | error   | two rewrite records map one old commit to different replacements                                                                                                                                                                   |
| RELMAP-RWR002  | error   | two fallbacks with different targets cover one declared change                                                                                                                                                                     |
| RELMAP-RWR003  | error   | a replace chain returns to a commit it passed, or is too long                                                                                                                                                                      |
| RELMAP-RWR004  | error   | a fallback re-points refs to a commit that does not resolve                                                                                                                                                                        |
| RELMAP-RWR005  | info    | a replace pair names a commit no change or release ref writes                                                                                                                                                                      |
| RELMAP-VER001  | error   | a manifest version disagrees with the changelog's latest release of its line                                                                                                                                                       |
| RELMAP-VER002  | error   | a version file cannot be read for its version                                                                                                                                                                                      |
| RELMAP-GEN001  | error   | a per-version file differs from what the changelog derives                                                                                                                                                                         |
| RELMAP-GEN002  | error   | a per-version file the changelog derives is not written                                                                                                                                                                            |
| RELMAP-GEN003  | error   | a per-version file is written that no release derives                                                                                                                                                                              |
| RELMAP-GEN004  | error   | a sealed release no longer derives one of its written files, which is never deleted                                                                                                                                                |
| RELMAP-GEN005  | error   | the written per-version files cannot be read                                                                                                                                                                                       |
| RELMAP-GEN006  | error   | a release's per-version records cannot be derived                                                                                                                                                                                  |
| RELMAP-GEN007  | error   | the committed markdown changelog differs from what the changelog renders                                                                                                                                                           |
| RELMAP-GEN008  | error   | the configured markdown changelog is not written                                                                                                                                                                                   |
| RELMAP-GEN009  | error   | the configured markdown changelog path leaves the repository                                                                                                                                                                       |
| RELMAP-LOCK001 | error   | a committed lock cannot be used as it stands and must be re-created from its sources                                                                                                                                               |
| RELMAP-LOCK002 | error   | a month lock would be written where a year lock already covers its year                                                                                                                                                            |
| RELMAP-AREA001 | error   | the map declares no area, so no file is read                                                                                                                                                                                       |
| RELMAP-AREA002 | warning | an area pattern matches no file or directory                                                                                                                                                                                       |
| RELMAP-AREA003 | error   | an area or include value is no path pattern                                                                                                                                                                                        |
| RELMAP-AREA004 | error   | a committed map document includes an ignored path                                                                                                                                                                                  |
| RELMAP-AREA005 | error   | a classified file or a marker lies outside every area (`map suggest --check`)                                                                                                                                                      |
| RELMAP-AREA006 | error   | a tool's `prune` value is no single directory name                                                                                                                                                                                 |
| RELMAP-RUN001  | error   | a regular expression a declaration writes does not compile                                                                                                                                                                         |
| RELMAP-RUN002  | error   | an expression lacks a named group its place reads, or names one nothing reads                                                                                                                                                      |
| RELMAP-RUN003  | error   | a placeholder names nothing its place expands                                                                                                                                                                                      |
| RELMAP-RUN004  | error   | a `when` or `unless` tests a condition the action cannot decide                                                                                                                                                                    |
| RELMAP-RUN005  | error   | two actions in effect that serve one concern claim one file, and no `choose` or `prefer` decides; the message names each one's signals and the `choose` that settles it                                                            |
| RELMAP-RUN006  | error   | a tool and an action, or a tool and an owned file, of one namespace share a name                                                                                                                                                   |
| RELMAP-RUN007  | error   | a `configure` names no action, tool, owned file or library the map imports                                                                                                                                                         |
| RELMAP-RUN008  | error   | a `configure` writes a field its target does not have                                                                                                                                                                              |
| RELMAP-RUN009  | error   | an action's forms do not fit its kind                                                                                                                                                                                              |
| RELMAP-RUN010  | error   | a library's `configure` writes no layer, or a map document's writes one                                                                                                                                                            |
| RELMAP-RUN011  | error   | a `pin` is neither a version nor a way to read one                                                                                                                                                                                 |
| RELMAP-RUN012  | error   | a parser writes a node or a value its format does not read                                                                                                                                                                         |
| RELMAP-RUN013  | error   | an action's `group` names neither `config` nor a kind that fits its members                                                                                                                                                        |
| RELMAP-RUN014  | error   | the repository is named like a library it imports                                                                                                                                                                                  |
| RELMAP-RUN015  | error   | `fail-on`, a gate of one kind, or a `fix-order` is declared more than once                                                                                                                                                         |
| RELMAP-RUN016  | error   | a `require` states no `at-least`, `at-most` or `equals`                                                                                                                                                                            |
| RELMAP-RUN017  | error   | a `configure`'s `needs` names no action, or no tool, the map imports                                                                                                                                                               |
| RELMAP-RUN018  | error   | a `provide` writes what its method does not read                                                                                                                                                                                   |
| RELMAP-RUN019  | error   | `needs` and gates order the tasks of a plan in a circle (the plan cannot run, exit 2)                                                                                                                                              |
| RELMAP-RUN020  | error   | a recipe gives its template an `arg` it does not declare, or leaves out one without a default                                                                                                                                      |
| RELMAP-RUN021  | error   | a tool's `versions`, `default-version` or range pin cannot be resolved as written                                                                                                                                                  |
| RELMAP-RUN022  | error   | an action other than a run action is declared `interactive #true`                                                                                                                                                                  |
| RELMAP-RUN023  | error   | a test action's parsers read no test verdict (only `exit`, or none with test rules, junit or an adapter)                                                                                                                           |
| RELMAP-RUN024  | error   | a recipe `inputs` pattern selects no file of the repository                                                                                                                                                                        |
| RELMAP-RUN025  | warning | an action on files or directories has a form that hands its tool none of them (no `{files}`, `{dirs}` or `{members}`) and declares no `narrow`: it runs over its whole group, and a narrower request widens it                     |
| RELMAP-RUN030  | error   | a placeholder or a shell expansion would put a secret's value into a command line; at run time, a task whose argument carries a value is not started (`secret-in-argv`)                                                            |
| RELMAP-RUN031  | error   | a secret, a secret source or a binding cannot be carried out as written                                                                                                                                                            |
| RELMAP-RUN032  | error   | a dotenv file a binding reads lies in the repository and git does not ignore it                                                                                                                                                    |
| RELMAP-RUN033  | warning | an action check or test would run requires a secret and carries no label                                                                                                                                                           |
| RELMAP-RUN040  | error   | a `choose` names an action not in effect, one that does not serve the concern, a concern nothing serves, or `none` beside actions                                                                                                  |
| RELMAP-RUN041  | info    | a configuration a claim reads cannot be read (a `.ts` module, a parse error): its action claims every file it selects there                                                                                                        |
| RELMAP-RUN042  | info    | a class an action of a concern selects of which no action claims a file for that concern                                                                                                                                           |
| RELMAP-RUN043  | error   | a `claim` lacks what its form reads, or writes what it does not                                                                                                                                                                    |
| RELMAP-RUN044  | warning | `vet map --probe`: what a tool's claim probe lists differs from what its declared claims keep                                                                                                                                      |
| RELMAP-RUN045  | error   | a concern can serve no file: on units, workspaces or the repository without `covers`, or `covers` on files                                                                                                                         |

A request the run verbs cannot honour is refused before anything runs,
exit 2 unless the row says otherwise:

| Code          | Level | Condition                                                                                                                                                  |
| ------------- | ----- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-REQ001 | error | a requested path leaves the repository                                                                                                                     |
| RELMAP-REQ002 | error | nothing exists at a requested path                                                                                                                         |
| RELMAP-REQ003 | error | a requested path lies in no declared area, and no action's `inputs` reach it                                                                               |
| RELMAP-REQ004 | error | `--only`, `relmap run` or `relmap plan run` names no declared action                                                                                       |
| RELMAP-REQ005 | error | the verb does not run the kind asked for (`--kind`), or the kind of the action asked for, or `--kind` leaves out the kind of an action named with `--only` |
| RELMAP-REQ006 | error | the action asked for declares no form the verb runs (the plan cannot run: exit 2)                                                                          |
| RELMAP-REQ007 | error | `relmap run` names a tool that more than one `run` action runs; the message names them                                                                     |
| RELMAP-REQ019 | error | `tools path` or `tools exec` names an executable several tools provide: `ambiguous-executable`; the message names them (`tools exec`: exit 3)              |
| RELMAP-REQ030 | error | `--work` is given no argument: `work-needs-argument`                                                                                                       |
| RELMAP-REQ031 | error | the resolver refused a work reference; its diagnostic is passed on: `work-unresolved`                                                                      |
| RELMAP-REQ032 | error | a work reference is given and the map declares no resolver: `work-resolver-undeclared`                                                                     |
| RELMAP-REQ033 | error | an absolute path given to `--work` is no existing directory: `work-dir-missing`                                                                            |
| RELMAP-REQ034 | error | `--work` is given together with paths: `work-takes-no-path`                                                                                                |

A task's cause, and a skip that withholds the verdict, are reported
with these codes; the token after the colon is the cause or skip
reason the records carry. Each withholds the verdict (exit 3) unless
the row says otherwise:

| Code           | Level   | Condition                                                                                                         |
| -------------- | ------- | ----------------------------------------------------------------------------------------------------------------- |
| RELMAP-EXE001  | error   | a tool ended with an exit code its form lists neither as `ok` nor as `findings`: `unexpected-exit`                |
| RELMAP-EXE002  | error   | a tool's exit says findings and its parsers read none: `nonzero-no-findings`                                      |
| RELMAP-EXE003  | error   | a tool printed what its declared parser cannot read: `unparseable-output`                                         |
| RELMAP-EXE004  | error   | a test action executed no test: `vacuous`                                                                         |
| RELMAP-EXE005  | error   | a parser read another number of test verdicts than the tool says it ran: `test-count-mismatch`                    |
| RELMAP-EXE006  | error   | a parser declared `incomplete` read a finding: the tool could not analyse what it was given                       |
| RELMAP-EXE007  | error   | a task was killed at its time limit: `timeout`                                                                    |
| RELMAP-EXE008  | error   | a tool was ended by a signal: `killed`                                                                            |
| RELMAP-EXE009  | error   | a task's program could not be started: `spawn-failed`                                                             |
| RELMAP-EXE010  | error   | a task run wider than the request failed, and nothing it found lies inside the request: `outside-request`         |
| RELMAP-EXE011  | error   | a fixer wrote outside what it was given: `fix-escape`                                                             |
| RELMAP-EXE012  | error   | a generator wrote outside its declared outputs: `generate-escape`                                                 |
| RELMAP-EXE013  | error   | a writing form (a fixer, a generator, an install) ended in failure: `writer-failed`                               |
| RELMAP-EXE014  | error   | a fixer broke a member that had passed its gate; the member was put back: `fix-reverted`                          |
| RELMAP-EXE015  | error   | an `outcome error` rule of the form matched: `outcome-error`                                                      |
| RELMAP-EXE016  | error   | a parser cannot be used as declared, or its adapter wrote nothing: `parser-invalid`                               |
| RELMAP-EXE017  | error   | an argument names a value nothing provides for the task: `unresolved-placeholder`                                 |
| RELMAP-EXE018  | error   | the run was interrupted: `interrupted`                                                                            |
| RELMAP-EXE019  | error   | the verb planned no task: `no-tasks`                                                                              |
| RELMAP-EXE020  | error   | an action a task needs failed, was skipped or could not be verified: the skip `prerequisite-failed`               |
| RELMAP-EXE021  | error   | what a task needs is not installed (an install action's probe does not hold): the skip `needs-install`            |
| RELMAP-EXE022  | error   | a requested path exists and no action selects it: `no-targets` (listed, not failed, by the hook)                  |
| RELMAP-EXE023  | error   | a task needs the network (`network #true`) and the run is `--offline`: the skip `network-denied`                  |
| RELMAP-EXE024  | error   | `relmap run` of an interactive action under `--json`, or where standard input or output is no terminal (exit 2)   |
| RELMAP-EXE025  | error   | a task's output is not all there: longer than `--output-limit`, or a stream whose spill file could not be written |
| RELMAP-EXE026  | error   | under `policy { unchecked withhold }`, a file of a `check` request no action in effect selects: `unchecked`       |
| RELMAP-EXE030  | error   | a secret a task requires is yielded by no source and its tool keeps no login: the skip `credentials-missing`      |
| RELMAP-EXE031  | warning | a secret source's release failed: what it minted may still be valid                                               |
| RELMAP-WORK004 | error   | a work test would be placed over a file that exists: `work-placed-exists`                                         |
| RELMAP-WORK005 | error   | a work test does not compile, failing its group: `work-not-compiled`                                              |
| RELMAP-WORK006 | error   | a work test could not be placed (the work copy, a rendered file or an edit failed): `work-placement-failed`       |
| RELMAP-EXE080  | error   | the resolver says a work reference's store is not on this device; nothing runs: `work-unavailable`                |
| RELMAP-EXE081  | error   | the resolver's answer is not one relmap reads; nothing runs: `work-resolve-protocol`                              |
| RELMAP-EXE082  | error   | a file of a work-test directory was run by nothing; its `work` record says why: `work-skipped`                    |

A tool that cannot be had is the skip named in its row (`tool-missing`
where the row names none) for the tasks that need it, and fails
`relmap tools install` with exit 3:

| Code             | Level   | Condition                                                                                                                                                            |
| ---------------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-TOOL001   | error   | no `provide` of a tool has it: the skip `tool-missing`                                                                                                               |
| RELMAP-TOOL002   | error   | a tool exists at a version its pin does not allow: the skip `tool-pin-mismatch`                                                                                      |
| RELMAP-TOOL003   | error   | a `require` of a tool or of an action is unmet: the skip `tool-unusable`                                                                                             |
| RELMAP-TOOL004   | error   | getting a tool needs the network and the run is `--offline`, with nothing recorded to fall back on                                                                   |
| RELMAP-TOOL005   | error   | a tool resolves to something other than the local lock records for it, and the run is `--frozen`                                                                     |
| RELMAP-TOOL006   | error   | a fetched file does not have the digest expected of it                                                                                                               |
| RELMAP-TOOL007   | error   | a store entry failed its integrity check again after it was rebuilt once                                                                                             |
| RELMAP-TOOL008   | error   | a recipe step failed, or what it built does not run (or a `bin glob` matches no single file)                                                                         |
| RELMAP-TOOL009   | error   | a tool's declaration cannot be carried out as written                                                                                                                |
| RELMAP-TOOL010   | error   | the tool store cannot be opened or kept                                                                                                                              |
| RELMAP-TOOL011   | error   | `map.local/tools.lock.kdl` does not read                                                                                                                             |
| RELMAP-TOOL012   | warning | `map.local/tools.lock.kdl` cannot be written; what was resolved is used, and not recorded                                                                            |
| RELMAP-TOOL013   | error   | tools need each other (`needs`, a recipe's `requires`) in a circle                                                                                                   |
| RELMAP-TOOL014   | error   | installing a tool needs its licence accepted and the map has no `accept-licence` for it                                                                              |
| RELMAP-TOOL015   | error   | a fetched file's signature does not verify                                                                                                                           |
| RELMAP-TOOL016   | error   | the program that checks a declared signature (`minisign`, `gpg`) is not to be had; nothing is installed                                                              |
| RELMAP-TOOL017   | error   | no version a tool lists satisfies its pin (or has its download, with `require-asset`), or the versions do not list                                                   |
| RELMAP-FILE001   | error   | an owned file in effect is not what the map declares (values for structured formats, bytes for others)                                                               |
| RELMAP-FILE002   | error   | an owned file in effect is missing                                                                                                                                   |
| RELMAP-FILE003   | error   | a file operation does not apply: a pointer crosses a value that is not an object, an array operation meets another kind, or the operation does not fit the format    |
| RELMAP-FILE004   | error   | a file in effect exists and differs, and the map has not adopted it: adopt it, disable it, or pass --force                                                           |
| RELMAP-FILE005   | warning | a file written per unit or workspace lies where that unit no longer exists (`relmap files --prune` removes it)                                                       |
| RELMAP-FILE006   | error   | a file's content, a merge fragment, or the file on disk does not read in its format                                                                                  |
| RELMAP-FILE007   | error   | a placeholder names nothing its file expands                                                                                                                         |
| RELMAP-FILE008   | error   | a file's `when` is no condition                                                                                                                                      |
| RELMAP-FILE009   | error   | `for`, `adopt` or a command line names no file, tool or action the map imports                                                                                       |
| RELMAP-FILE010   | error   | the tracked set (an area, a `track`) names a path in `map.local/`, which the generated `.gitignore` always ignores                                                   |
| RELMAP-FILE011   | error   | git tracks a file the generated `.gitignore` would ignore (`vet map`, `files --check`)                                                                               |
| RELMAP-FILE012   | error   | a map `ignore` hides a whole area                                                                                                                                    |
| RELMAP-FILE013   | error   | two path alternatives of one file exist together                                                                                                                     |
| RELMAP-FILE014   | error   | `map.local/` changes a committed file (a `configure`, or a `style`)                                                                                                  |
| RELMAP-FILE015   | error   | `{tool.NS.T.version}` names a tool without one exact committed pin                                                                                                   |
| RELMAP-FILE016   | error   | a condition of a git declaration (`track`, an ignore set) reads the classified tree (`units`, `workspaces`)                                                          |
| RELMAP-FILE017   | error   | a class sets a git attribute `.gitattributes` cannot carry for it: it claims files by content, or the name is no class attribute                                     |
| RELMAP-FILE018   | error   | relmap would write a file git shows modified and unstaged (`--force` writes it)                                                                                      |
| RELMAP-FILE019   | warning | a tracked file holds CRLF in the index under a normalising rule of the generated `.gitattributes` (`vet map`)                                                        |
| RELMAP-FILE020   | error   | an owned file's path is not a regular file (a link, a device, a pipe) or lies below a link: relmap writes, replaces and removes only regular files in the repository |
| RELMAP-FILE021   | error   | a `unit` block of a `configure` names no unit or workspace of the kinds the file is written for, or configures a file written once (no `each`)                       |
| RELMAP-FILE022   | error   | an `lfs` rule's `over` is no size: bytes, or a whole number with `k`, `M` or `G`                                                                                     |
| RELMAP-FILE023   | error   | git has a file an `lfs` rule sends through git-lfs as a plain blob (`relmap files`, then `git add --renormalize PATH`)                                               |
| RELMAP-COMMIT001 | error   | a commit subject does not follow the declared style, is empty, or ends in whitespace                                                                                 |
| RELMAP-COMMIT002 | error   | a commit subject is longer than `max-subject`                                                                                                                        |
| RELMAP-COMMIT003 | error   | a commit message has a body and the policy says `body #false`                                                                                                        |
| RELMAP-COMMIT004 | error   | a commit message ends in trailers and the policy says `trailers #false`                                                                                              |
| RELMAP-COMMIT005 | error   | the pre-commit hook: the commit would be authored as an identity the local `commits` block does not name                                                             |
| RELMAP-COMMIT006 | error   | a `commits` block in the wrong layer: an `author` in `map/`, the rules in `map.local/`, or two committed blocks                                                      |

| Code          | Level | Condition (`vet map`; a run verb refuses to start, exit 2)                                                                                  |
| ------------- | ----- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-TST001 | error | a suite binds an action nothing declares                                                                                                    |
| RELMAP-TST002 | error | a suite binds an action that is not of kind `test`                                                                                          |
| RELMAP-TST003 | error | a suite binds an action that is not `on repo`                                                                                               |
| RELMAP-TST004 | error | two suites bind one action                                                                                                                  |
| RELMAP-TST005 | error | a suite selects cases or groups and its action's run form names neither `{cases}` nor `{cases.file}`                                        |
| RELMAP-TST006 | error | a suite declaration relmap cannot use as written                                                                                            |
| RELMAP-TST007 | error | a suite whose engine runs only the whole suite declares a label, an exclusion, per-case providers or a shared state: `partition-impossible` |
| RELMAP-TST008 | error | a provider nothing declares is named                                                                                                        |
| RELMAP-TST009 | error | providers need one another in a circle                                                                                                      |
| RELMAP-TST010 | error | a provider declaration relmap cannot use as written                                                                                         |
| RELMAP-TST011 | error | an engine discovery names no inputs                                                                                                         |
| RELMAP-TST012 | error | a suite or a `relate` names a tag no facet declares                                                                                         |
| RELMAP-TST013 | error | `map.local/` configures or switches a suite-bound action, or declares `untested`                                                            |
| RELMAP-TST014 | error | a suite or a provider is declared under `map.local/`                                                                                        |
| RELMAP-TST015 | error | a declared relation or root names no file, directory or input                                                                               |
| RELMAP-TST030 | error | a discovery command names a placeholder other than `{repo}`, `{relmap}`, `{scratch}` and a needed action's capture: `discover-placeholder`  |

| Code          | Level | Condition (`vet map`; the line is not in effect, and a run verb goes on without it)                                                            |
| ------------- | ----- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-TST013 | error | `map.local/` declares `tests allow`, or a `committed-tests` looser than the committed map's                                                    |
| RELMAP-TST020 | error | a `policy` line of testing (`hook-tests`, `committed-tests`) is written with two values among the committed documents, or among the local ones |
| RELMAP-TST021 | error | a `tests allow` line names two forms or none, or a `kind` that is no library and no unit kind                                                  |
| RELMAP-TST022 | error | a `tests allow` line matches no file of the map, or names no unit                                                                              |

| Code          | Level   | Condition (the `committed-tests` task of `relmap check`, and the pre-commit hook's checks duty)                                                                                                                     |
| ------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-POL001 | error   | a tracked file holds test code the `committed-tests` policy refuses: added by the change being checked (`changed`), or anywhere (`strict`); a warning under `check --strict-tests` for what the policy leaves alone |
| RELMAP-POL002 | warning | as many test names left an edited file as came to it: taken for renamed tests                                                                                                                                       |
| RELMAP-POL003 | error   | git tracks a file the repository's own `.gitignore` files ignore; by the policy's mode, as `RELMAP-POL001`                                                                                                          |

| Code          | Level | Condition (the `scan` task of `relmap check`; `vet map` for `POL007`)                                                                                                         |
| ------------- | ----- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-POL004 | error | a pattern of the scan matches a tracked file's line, a tracked path, or a commit's message, added line or touched path of the window, and no disable or acceptance excuses it |
| RELMAP-POL005 | info  | the disables or acceptances of the scan in force for one target and reason, with that reason; said on every run                                                               |
| RELMAP-POL006 | error | an acceptance excuses nothing: the file is not the content it was pinned to, the commit is outside the window, or the pattern matches nothing there                           |
| RELMAP-POL007 | error | a declaration of the scan cannot be used as written: an unknown set or pattern for its layer, a pattern named `deny` or twice, a misshapen acceptance or window               |

| Code          | Level | Condition (the `comments` task of `relmap check`; `vet map` for `POL010`)                                                              |
| ------------- | ----- | -------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-POL008 | error | a block of comments is over a limit of its kind: more characters or more lines than the map's `comments` block allows                  |
| RELMAP-POL009 | info  | a comment kind disabled, everywhere or for some paths, with its reason; said on every run                                              |
| RELMAP-POL010 | error | a declaration of the comment check cannot be used as written: in `map.local/`, written twice, an unknown kind, a new extension unnamed |

The test layer's discovery (`list cases`, `vet map`, and for a suite its engine lists `discover` and `test`; `reference/test_suites.md` of the authoring profile):

| Code          | Level   | Condition                                                                                                                                                                    |
| ------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-TST016 | error   | a suite's exclusions cover every case it holds (`vet map`)                                                                                                                   |
| RELMAP-TST040 | error   | an action's `memory` is no size, or says more than a size and `advisory`                                                                                                     |
| RELMAP-REQ008 | error   | a request names a suite the map does not declare (exit 2)                                                                                                                    |
| RELMAP-EXE040 | error   | a discovery could not be carried out: an enumerator's file cannot be read; an engine's command, or an action it takes a capture from, failed; or the command ran out of time |
| RELMAP-EXE041 | error   | a suite holds no case                                                                                                                                                        |
| RELMAP-EXE042 | error   | two cases of one suite share an id                                                                                                                                           |
| RELMAP-EXE043 | error   | a suite's static enumerator and its engine list different ids, or two runs of one discovery list different records: `discovery-disagreement`                                 |
| RELMAP-EXE044 | error   | a case id is not one an engine can be handed, or what an engine printed or wrote breaks the case protocol: `protocol-violation`                                              |
| RELMAP-EXE045 | error   | a `cases` pattern of a `relate`, a label or an exclusion matches no case                                                                                                     |
| RELMAP-EXE046 | error   | a dependency an engine reports lies outside the suite's scope                                                                                                                |
| RELMAP-EXE047 | error   | a case depends on a path that is not there                                                                                                                                   |
| RELMAP-EXE048 | error   | an engine reports a tag, a provider or a state scope nothing declares                                                                                                        |
| RELMAP-EXE049 | error   | an engine reports a case defined under no root of its suite                                                                                                                  |
| RELMAP-EXE050 | error   | a file that may hold cases could not be loaded                                                                                                                               |
| RELMAP-EXE090 | warning | a `relate` declares a relation an engine that reports every dependency does not report: `relation-drift` (a finding of `discover`; said by `test`)                           |
| RELMAP-EXE091 | info    | a `relate` declares a relation its engine reports itself: `relation-redundant`                                                                                               |

Selecting cases (`reference/suite_runs.md`; each refuses the request, exit 2):

| Code          | Level | Condition                                                                           |
| ------------- | ----- | ----------------------------------------------------------------------------------- |
| RELMAP-REQ009 | error | `--case` or `--exclude` names no case                                               |
| RELMAP-REQ010 | error | `--tag` names a tag no facet declares                                               |
| RELMAP-REQ011 | error | no source is given and a candidate suite does not run whole unasked                 |
| RELMAP-REQ012 | error | `--suite` names a suite that runs whole only with `--whole "REASON"`                |
| RELMAP-REQ013 | error | the change source does not read: no base, or a listing that is missing or malformed |
| RELMAP-REQ014 | error | `--exclude` gives no reason                                                         |
| RELMAP-REQ015 | error | `--confirms` names a run that cannot be answered: `confirms-unusable`               |
| RELMAP-REQ016 | error | `--solo`, and a selected suite's engine takes no single case: `solo-unsupported`    |
| RELMAP-REQ017 | error | a work case has the id of a committed case of its suite or of another work case     |
| RELMAP-REQ018 | error | `--work` is given a case, suite, tag, covers, exclude or change flag                |

What a selection leaves open (each withholds the verdict, exit 3):

| Code          | Level | Condition                                                                             |
| ------------- | ----- | ------------------------------------------------------------------------------------- |
| RELMAP-EXE051 | error | the selection could not decide something of a candidate suite: `selection-unresolved` |
| RELMAP-EXE052 | error | a changed path nothing accounts for: `seed-unattributed`                              |
| RELMAP-EXE053 | error | a change source with no changed path: `nothing-selected`                              |

Running suites (`reference/suite_runs.md`; each withholds the verdict, exit 3):

| Code          | Level | Condition                                                                                                                                         |
| ------------- | ----- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-EXE054 | error | a provider a batch depends on is not ready: `provider-unavailable`                                                                                |
| RELMAP-EXE055 | error | this host cannot give what a batch needs at all: `precondition-unsupported`                                                                       |
| RELMAP-EXE056 | error | a task claims more memory than is available: `resource-unavailable`                                                                               |
| RELMAP-EXE057 | error | a lock a batch claims is held by another run: `resource-busy`                                                                                     |
| RELMAP-EXE058 | error | selected cases of a suite did not run because a skip removed their batch: `batch-skipped`                                                         |
| RELMAP-EXE059 | error | the engine cannot be handed the split its cases need (a label, an exclusion, a provider or a state takes part of a group): `partition-impossible` |
| RELMAP-EXE060 | error | an engine ended with a failing exit and no record: `selection-rejected`                                                                           |
| RELMAP-EXE061 | error | a case handed to the engine has no record: `case-missing`                                                                                         |
| RELMAP-EXE062 | error | the engine reported a case it was not handed: `case-unexpected`                                                                                   |
| RELMAP-EXE063 | error | the engine reported one case more than once: `case-duplicate`                                                                                     |
| RELMAP-EXE064 | error | the engine reported a case it could not judge: `case-errored`                                                                                     |
| RELMAP-EXE065 | error | the engine skipped a case it was handed: `case-skipped`                                                                                           |
| RELMAP-EXE066 | error | a case passed with no check executed, in a suite that requires one: `case-vacuous`                                                                |
| RELMAP-EXE067 | error | a standing check of a batch errored or did not run: `check-not-run`                                                                               |
| RELMAP-EXE068 | error | the setup or a reset of the engine's environment failed: `provider-failed`                                                                        |
| RELMAP-EXE069 | error | the teardown of the engine's environment failed, or an environment's `clean` check failed after a batch: `teardown-failed`                        |
| RELMAP-EXE070 | error | a precondition held before a batch and not after it: `precondition-lost`                                                                          |
| RELMAP-EXE071 | error | the run changed the work tree: `tree-modified`                                                                                                    |

Load failures no registered code covers print one `relmap: <reason>`
line (for example `relmap: git cat-file --batch failed: …`) and
exit 1. Diagnostics raised by the schema readers themselves carry
the reader's own codes (`KDLITH-*`).
