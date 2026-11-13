# Exit and error codes

## Exit strata

| Code | Stratum  | When                                                                                                                                                                                                                                                                                                                                                                        |
| ---- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0    | clean    | the run found nothing to report, or reported only warnings and info                                                                                                                                                                                                                                                                                                         |
| 1    | findings | any error-level diagnostic (a schema violation, an uncovered commit under the error policy, a drifted version file, a lock that must be re-created), or a load failure: a declaration that cannot be read, a git command that failed                                                                                                                                        |
| 2    | usage    | the command line was wrong: an unknown verb, subcommand or flag, a missing required argument (`relmap export` without `--out`, `relmap lock` with neither `--check` nor a subcommand, `relmap decide` without `--branch`), a target relmap does not export, or an argument naming no usable path (a `--root` that cannot be opened, a line the branch publishes nothing on) |

The run verbs (`check`, `fix`, `test`, `run`) exit 0 or 1 only when
their verdict is complete, and 3 otherwise; `reference/run_verdicts.md`.

`--help` and `--version` exit 0.

## The error-code registry

Every finding carries a stable `RELMAP-<AREA><NNN>` code. A code is
never renumbered or reused; new behaviour gets a new code. The level
below is the one the code takes unless the map's configuration sets
the condition's severity itself; `error` fails the run, `warning` and
`info` never do.

| Code           | Level   | Condition                                                                                                           |
| -------------- | ------- | ------------------------------------------------------------------------------------------------------------------- |
| RELMAP-MAP001  | error   | a workspace override repeats the path and kind of an earlier one                                                    |
| RELMAP-MAP002  | error   | a unit override repeats the path or selector of an earlier one                                                      |
| RELMAP-MAP003  | error   | a unit selector names parts to include, which no single component could contain                                     |
| RELMAP-MAP004  | error   | a selector the map writes matches no component                                                                      |
| RELMAP-MAP005  | error   | a file is matched by no class; `vet map` alone (the unknown-unit policy decides)                                    |
| RELMAP-MAP006  | error   | a file matches several classes equally and no `overrides` orders them                                               |
| RELMAP-MAP007  | error   | a marker file that must hold a key cannot be parsed                                                                 |
| RELMAP-MAP008  | error   | an `apply` names a profile the library does not hold                                                                |
| RELMAP-MAP009  | error   | a unit claims two identifiers in one dimension and the map declares none to settle it                               |
| RELMAP-MAP010  | error   | an identity template names a variable or filter relmap does not know                                                |
| RELMAP-MAP011  | error   | a file an identity rule reads cannot be parsed                                                                      |
| RELMAP-MAP012  | error   | a manifest an inference reads cannot be parsed                                                                      |
| RELMAP-MAP013  | error   | an exclude's `dir` value is no single directory name                                                                |
| RELMAP-LINK001 | error   | a unit reference names no component, or a part path no file                                                         |
| RELMAP-LINK002 | error   | a line names a channel the changelog configuration does not declare                                                 |
| RELMAP-LINK003 | error   | a release record names a line the map does not declare                                                              |
| RELMAP-LINK004 | error   | a release's compatibility entry names a line the map does not declare                                               |
| RELMAP-LINK005 | error   | a release is on a channel the changelog configuration does not declare                                              |
| RELMAP-LINK006 | error   | a release is on a channel its line does not list                                                                    |
| RELMAP-LINK007 | error   | a change names a category the changelog configuration does not declare                                              |
| RELMAP-LINK008 | error   | a change touches a path no component, part, or input claims                                                         |
| RELMAP-LINK009 | error   | a change carries a note for a unit the map does not hold                                                            |
| RELMAP-LINK010 | error   | a release's notes file is for a component outside the release's line                                                |
| RELMAP-LINK011 | error   | a release of a line declaring `compat with=LINE required=#true` has no compatibility entry for LINE                 |
| RELMAP-COV001  | error   | an exemption subject carries the breaking marker, which no exemption may cover                                      |
| RELMAP-COV002  | error   | an exemption subject has no form the matcher accepts                                                                |
| RELMAP-COV003  | error   | an exemption guard names no line and no path, so it never holds                                                     |
| RELMAP-COV004  | error   | a negated exemption carries a guard, which it cannot use                                                            |
| RELMAP-COV005  | error   | an exemption guard names a line the map does not declare                                                            |
| RELMAP-COV006  | error   | a commit adds a change record and stages a path that change touches                                                 |
| RELMAP-COV007  | warning | a referenced commit changes a unit no change referencing it touches                                                 |
| RELMAP-COV008  | error   | an in-scope commit that reaches a release line is accounted for by no change and no exemption                       |
| RELMAP-COV009  | error   | the configured coverage floor names a commit the repository's history does not hold                                 |
| RELMAP-HOOK001 | error   | a staged change or rewrite record names a commit that is not an ancestor of HEAD                                    |
| RELMAP-HOOK002 | error   | a change record is staged together with a path it touches                                                           |
| RELMAP-HOOK003 | error   | a release record is staged while its line has uncovered commits                                                     |
| RELMAP-HOOK004 | error   | a hook file exists that relmap did not write                                                                        |
| RELMAP-HOOK005 | error   | during a merge, rebase, cherry-pick or revert, a file is staged with its conflict markers (the `--checks` duty)     |
| RELMAP-TAG001  | error   | a remote tag's object is not in the repository, so its annotation cannot be read without a fetch relmap never makes |
| RELMAP-TAG002  | error   | a remote tag is lightweight or names no tag object, so it carries no identity annotation                            |
| RELMAP-DEC001  | error   | the commit coverage is assumed at names no commit                                                                   |
| RELMAP-DEC002  | error   | the commit coverage is assumed at is no ancestor of HEAD                                                            |
| RELMAP-DEC003  | error   | the runtime edges between lines order them in a cycle                                                               |
| RELMAP-LEN001  | error   | a text is longer than the changelog configuration allows                                                            |
| RELMAP-PATH001 | error   | a release record sits in a directory named by a bare version instead of `<line>-<version>`                          |
| RELMAP-PATH002 | error   | a release record declares a line or version its path does not name                                                  |
| RELMAP-REL001  | error   | a release is dated before a change it includes                                                                      |
| RELMAP-REL002  | error   | a release is not greater than a release dated earlier in its line and channel                                       |
| RELMAP-REL003  | error   | a prerelease is not greater than the line's stable releases dated earlier                                           |
| RELMAP-RWR001  | error   | two rewrite records map one old commit to different replacements                                                    |
| RELMAP-RWR002  | error   | two fallbacks with different targets cover one declared change                                                      |
| RELMAP-RWR003  | error   | a replace chain returns to a commit it passed, or is too long                                                       |
| RELMAP-RWR004  | error   | a fallback re-points refs to a commit that does not resolve                                                         |
| RELMAP-RWR005  | info    | a replace pair names a commit no change or release ref writes                                                       |
| RELMAP-VER001  | error   | a manifest version disagrees with the changelog's latest release of its line                                        |
| RELMAP-VER002  | error   | a version file cannot be read for its version                                                                       |
| RELMAP-GEN001  | error   | a per-version file differs from what the changelog derives                                                          |
| RELMAP-GEN002  | error   | a per-version file the changelog derives is not written                                                             |
| RELMAP-GEN003  | error   | a per-version file is written that no release derives                                                               |
| RELMAP-GEN004  | error   | a sealed release no longer derives one of its written files, which is never deleted                                 |
| RELMAP-GEN005  | error   | the written per-version files cannot be read                                                                        |
| RELMAP-GEN006  | error   | a release's per-version records cannot be derived                                                                   |
| RELMAP-GEN007  | error   | the committed markdown changelog differs from what the changelog renders                                            |
| RELMAP-GEN008  | error   | the configured markdown changelog is not written                                                                    |
| RELMAP-GEN009  | error   | the configured markdown changelog path leaves the repository                                                        |
| RELMAP-LOCK001 | error   | a committed lock cannot be used as it stands and must be re-created from its sources                                |
| RELMAP-LOCK002 | error   | a month lock would be written where a year lock already covers its year                                             |
| RELMAP-AREA001 | error   | the map declares no area, so no file is read                                                                        |
| RELMAP-AREA002 | warning | an area pattern matches no file or directory                                                                        |
| RELMAP-AREA003 | error   | an area or include value is no path pattern                                                                         |
| RELMAP-AREA004 | error   | a committed map document includes an ignored path                                                                   |
| RELMAP-AREA005 | error   | a classified file or a marker lies outside every area (`map suggest --check`)                                       |
| RELMAP-AREA006 | error   | a tool's `prune` value is no single directory name                                                                  |
| RELMAP-RUN001  | error   | a regular expression a declaration writes does not compile                                                          |
| RELMAP-RUN002  | error   | an expression lacks a named group its place reads, or names one nothing reads                                       |
| RELMAP-RUN003  | error   | a placeholder names nothing its place expands                                                                       |
| RELMAP-RUN004  | error   | a `when` or `unless` tests a condition the action cannot decide                                                     |
| RELMAP-RUN005  | error   | two format actions in effect select one file and not exactly one resolves a config                                  |
| RELMAP-RUN006  | error   | a tool and an action of one namespace share a name                                                                  |
| RELMAP-RUN007  | error   | a `configure` names no action, tool or library the map imports                                                      |
| RELMAP-RUN008  | error   | a `configure` writes a field its target does not have                                                               |
| RELMAP-RUN009  | error   | an action's forms do not fit its kind                                                                               |
| RELMAP-RUN010  | error   | a library's `configure` writes no layer, or a map document's writes one                                             |
| RELMAP-RUN011  | error   | a `pin` is neither a version nor a way to read one                                                                  |
| RELMAP-RUN012  | error   | a parser writes a node or a value its format does not read                                                          |
| RELMAP-RUN013  | error   | an action's `group` names neither `config` nor a kind that fits its members                                         |
| RELMAP-RUN014  | error   | the repository is named like a library it imports                                                                   |
| RELMAP-RUN015  | error   | `fail-on`, a gate of one kind, or a `fix-order` is declared more than once                                          |
| RELMAP-RUN016  | error   | a `require` states no `at-least`, `at-most` or `equals`                                                             |
| RELMAP-RUN017  | error   | a `configure`'s `needs` names no action, or no tool, the map imports                                                |
| RELMAP-RUN018  | error   | a `provide` writes what its method does not read                                                                    |
| RELMAP-RUN020  | error   | a recipe gives its template an `arg` it does not declare, or leaves out one without a default                       |
| RELMAP-RUN021  | error   | a tool's `versions`, `default-version` or range pin cannot be resolved as written                                   |
| RELMAP-RUN022  | error   | an action other than a run action is declared `interactive #true`                                                   |
| RELMAP-RUN023  | error   | a test action's parsers read no test verdict (only `exit`, or none with test rules, junit or an adapter)            |

The run verbs and `relmap tools` add these, each the code of the
cause or skip it names:

| Code           | Level   | Meaning                                                                                                             |
| -------------- | ------- | ------------------------------------------------------------------------------------------------------------------- |
| RELMAP-EXE025  | error   | a task's output is not all there: longer than `--output-limit`, or a stream whose spill file could not be written |
| RELMAP-EXE023  | error   | a task needs the network (`network #true`) and the run is `--offline`: the skip `network-denied`                    |
| RELMAP-EXE024  | error   | `relmap run` of an interactive action under `--json`, or where standard input or output is no terminal (exit 2)     |
| RELMAP-TOOL014 | error   | installing a tool needs its licence accepted and the map has no `accept-licence` for it                             |
| RELMAP-TOOL015 | error   | a fetched file's signature does not verify                                                                          |
| RELMAP-TOOL016 | error   | the program that checks a declared signature (`minisign`, `gpg`) is not on PATH; nothing is installed               |
| RELMAP-TOOL017 | error   | no version a tool lists satisfies its pin (or has its download, with `require-asset`), or the versions do not list  |

Load failures no registered code covers print one `relmap: <reason>`
line (for example `relmap: git cat-file --batch failed: …`) and exit

1. Diagnostics raised by the schema readers themselves carry the
   reader's own codes (`KDLITH-*`).
