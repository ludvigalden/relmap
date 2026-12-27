# What may be committed as a test

By convention the tests a repository commits are fixtures and
scenarios: cases of a suite, with their data and their expectations.
Test _code_ (unit, integration and end-to-end tests written in the
language of the source) is written as work tests, used while the work
is done and kept out of the tree (`reference/work_tests.md`). The
`committed-tests` task of `relmap check` holds a repository to that,
and a map says how strictly, and where it makes an exception on
purpose.

```kdl
repo demo {
    policy {
        committed-tests changed
    }

    tests allow "pkg/rs/codec/tests/**" reason="wire-format vectors; cheaper than a scenario for each"
    tests allow kind=go reason="the Go packages are vendored with their tests"
    tests allow unit="services/billing" reason="tested by its framework's own runner"
}
```

## What counts as test code

One reading decides, the one that makes a file of a work-test directory a
work test:

> A tracked file is committed test code when its class carries the
> `test` tag, or a test action's `test-names` expression for its class
> finds a test name in it.

So a file relmap would run as a work test is one it refuses as a
committed one, per language, from the same declarations: the test
classes of the libraries (`*_test.go`, `test_*.py`, a Rust file under a
`tests/` or `benches/` directory, a JavaScript or TypeScript file named
`*.test.*`, `*.spec.*` or `*_test.*` or under a `__tests__/` directory,
Deno's bare `test.ts` where the deno library is in effect, …), which
hold test code whatever they contain, and the `test-names` of their
test actions' `work` blocks, which also find tests inside ordinary
sources:

- in Rust, a function under `#[test]` or an attribute whose path ends
  in `test` (`#[tokio::test(…)]`, `#[wasm_bindgen_test]`), under
  `#[test_case(…)]`, `#[rstest]` or `#[bench]`, with the attribute above
  it or on its line; and a function or module its `cfg` gates for tests
  (`#[cfg(test)] mod tests`, `cfg(all(test, …))`, an inner
  `#![cfg(test)]`, a `const`, `unsafe` or `extern` function too), a test
  module counting whatever it holds. A
  `cfg(not(test))` gates the opposite, also around a compound that holds
  `test` (`cfg(not(all(test, unix)))`), and a `cfg_attr(test, …)` only
  changes an item's attributes: neither is test code. A gate followed
  on its line by an item other than a function or module
  (`#[cfg(test)] use …;`) gates that item, not the function after it;
- in JavaScript and TypeScript, a `test(`, `it(` or `describe(` call
  with its modifiers (`test.skip`, `it.only`) and tables
  (`test.each([…])(…)`), and `Deno.test`.

The expressions of every test action the map's libraries declare are
read, whether or not the map runs the action: a repository that
disables its language's test action because it holds no test is
checked all the same.

A tracked symbolic link is read as the file it shows, at the link's
path: a link to a test file, or to a directory holding one, is test
code where the link lies, though the file it names is excused or is
fixture data. A link that leaves the repository, or names nothing the
map holds, is not read.

Not test code, by construction:

- anything under a suite's `root`, or matched by what a suite or one of
  its `relate` blocks says its cases `uses` (cases, their data, their
  goldens);
- anything in an area of `role=fixture`;
- anything the map does not hold: outside every area, under an
  `exclude`, or ignored by git.

A language in use (a library whose classes claim code of the
repository) whose library declares neither a test class nor
`test-names` cannot be looked into, and every check says so:
`committed-tests: unchecked for swift: …`. So can a language whose
library is not in effect (the map does not import it, and none of its
markers is in the tree): a file one of that library's test classes
would claim lies unclassified, and the check names the library and the
files (`committed-tests: unchecked for python: its library is not in
effect, so 2 file(s) its test classes would claim are not read …`).
Importing the library, or excluding the files, settles it. A test
written so that its library's expression misses it is not found; the
expression is the library's, and improving it improves work tests and
this rule together.

## `policy { committed-tests … }`

| Mode      | Refuses                                         | For                                                                                       |
| --------- | ----------------------------------------------- | ----------------------------------------------------------------------------------------- |
| `changed` | the test code the change being checked **adds** | every repository, the default: adopting the rule raises nothing about tests already there |
| `strict`  | committed test code in any tracked file         | a repository that has moved its tests out, or wants the list of what is left              |
| `allow`   | nothing; the summary says the rule is off       | a repository that does not follow the convention                                          |

The line is written once among the committed documents (two that
disagree are `RELMAP-TST020`). A line under `map.local/` may tighten
the rule on its machine (`strict` over the map's `changed`) and may not
loosen it: a looser local line is refused (`RELMAP-TST013`,
`local-override`) and has no effect.

### The change being checked

- In the pre-commit hook: what is staged, read from the index, against
  `HEAD`. The rule is part of the hook's checks duty, so `--no-checks`
  leaves it out.
- In `relmap check` with a base (`--base REF`, else the merge base with
  the branch's upstream, else with the default branch on `origin` the
  changelog's stable channel publishes from; on a branch rebased and
  not yet pushed, the later of the two): what the branch added or
  modified since the merge base of that revision and `HEAD`, what is
  not committed, and the files git does not track yet and does not
  ignore. What an unpushed merge of the default branch into the branch
  brought in is not the branch's: a test the default branch added since
  the two parted counts as earlier, also in a file the branch edits or
  renames since. A test function so brought in that the branch renames
  before it pushes the merge counts as new, not as a renamed one. With
  `--base` given, all that came after that base counts, merged in or
  not.
- In `relmap check` with no base to be had: what is not committed, and
  the summary says so (`uncommitted changes only, no base`), so a clean
  tree is not read as a checked history.

Paths given to `relmap check` bound the rule as they bound the other
tasks. Outside a git work tree nothing is tracked and the rule does
not run; a map that writes the policy line is told so.

### What `changed` refuses

- A new file that is test code: one of a test class, or one in which a
  test name is found. A file of a test class that declares no test (a
  helper beside the tests) follows its file: refused when new, left
  alone when it was there.
- A test name an edited file did not hold before. The file's earlier
  content (at the base, and at the commit of the default branch merged
  in since; `HEAD` in the hook; under its old name for a
  renamed file) is read through one `git cat-file --batch` process for
  the whole run, and the same expression is applied to it; only names
  found now and not before are findings.

Editing a test's body, deleting a test, moving or renaming the file
adds no name and is free. A renamed test _function_ is one name gone
and one come: when as many names went as came, the finding is the
warning `committed-test-renamed` (`RELMAP-POL002`), which fails
nothing, since a rename cannot be told from a swap.

When the earlier content cannot be read (a `--base` that names no
commit, as in a shallow clone), every tracked file holding test code
counts as new and each finding says why.

Tests that were there are never reported one by one under `changed`.
The summary counts them instead (`committed-tests: 40 earlier test
file(s) not reported; …`): the tracked files of a test class, counted
without opening one, and the changed files in which the change added
nothing. `relmap check --strict-tests` reports what `strict` would
refuse for one invocation, as warnings that leave the exit unchanged:
the way to see the whole backlog, tests inside ordinary sources
included.

## `tests allow`

An exception is one line with a reason, in one of three forms:

| Form                                 | Excuses                                                                                                   |
| ------------------------------------ | --------------------------------------------------------------------------------------------------------- |
| `tests allow "GLOB"… reason="…"`     | the files a pattern matches (a plain path covers what lies under it); the narrowest form, to be preferred |
| `tests allow kind=KIND reason="…"`   | a language (the library that declares the file's class: `go`, `rust`, …) or a unit kind (`go-module`)     |
| `tests allow unit="PATH" reason="…"` | the files of the unit rooted at PATH                                                                      |

`reason` is required. Every exception in force is listed by each
`relmap check`, with its form, target and reason
(`committed-tests: allowed path "pkg/**": …`); a `kind=` exception
switches the rule off for a whole language and reads that way. A class
that inherits a library's class is of that library's language.

`vet map` refuses an exception that names two forms or none, or a
`kind` that is no library and no unit kind (`RELMAP-TST021`); one that
matches no file, or names no unit (`RELMAP-TST022`): a stale exception
is removed, not kept; and one under `map.local/` (`RELMAP-TST013`),
which also excuses nothing: an exception nobody else can see is not a
deliberate one.

## Tracked files git ignores

A file forced into the index from a directory git ignores (a work
case, a companion of a work test) is test material on its way into a
commit, wherever it lies. The same task reports every tracked file the
repository's own `.gitignore` files ignore as `tracked-ignored`
(`RELMAP-POL003`), by the policy's mode: under `changed`, the ones the
change adds are errors and the earlier ones are counted; `strict`
refuses them all; `--strict-tests` lists the earlier ones as warnings;
`allow` reports none. Fixture areas and excluded paths keep what they
hold. Where relmap writes the `.gitignore` itself, a tracked file its
rendering would hide is the owned-files finding `RELMAP-FILE011` and is
not reported a second time.

## Where it is reported

`relmap check` lists the rule as the task `committed-tests` (with no
`--only`, and no `--kind` other than `lint`), its errors as findings
of that task carrying the rule's code, and its summary lines as notes
at the end of the run. The pre-commit hook prints the same findings as
diagnostics and refuses the commit on an error. Nothing is run: the
rule reads file text, and what is allowed or was there before stays an
ordinary target of its language's test action.

## What `relmap test` concludes from it

Under `strict` with no `tests allow` exception, both in the committed
map, the tree holds no test for a test action outside a suite to run.
A `relmap test` of the committed tree that executes none ends
`no-committed-tests`, exit 0, instead of `vacuous`: its test tasks
that found no test pass themselves by, and test actions that select
nothing stay skipped as usual. A finding, a skipped test, a suite with
nothing to run or anything else that withholds a verdict keeps it from
that state (usage `reference/run_verdicts.md`). The policy is the
gate's: the `committed-tests` task of `relmap check` is what holds the
tree to it.
