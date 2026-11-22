# Pattern scans: what a repository refuses to publish

The `scan` task of `relmap check` reads what a repository would publish
and fails on each line a pattern in effect matches: every tracked
file's lines and every tracked path, and the messages, added lines and
touched paths of the commits of a window of history, a merge's
resolution among them. A map declares the
patterns, by name, in one `scan` block or several; one with no `scan`
block has no scan.

```kdl
repo demo {
    import "$relmap/profiles/core/patterns.kdl"

    scan {
        use core.work-ref
        pattern ticket #"\bTKT-\d+\b"#
        deny "internal-codename"

        disable work-ref.work-id "docs/format/**" reason="the format's sample ids are words of ten consonants"
        accept ticket file="docs/history.md" sha256="<64 hex>" reason="the history names the ticket that started it"
        accept ticket commit="<40 hex>" reason="named before the rule"

        history from="<40 hex>"
    }
}
```

## Patterns

Three ways to put a pattern in effect, all of one kind:

| Line                   | Puts in effect                                                                                             |
| ---------------------- | ---------------------------------------------------------------------------------------------------------- |
| `pattern NAME "REGEX"` | an authored pattern, named `NAME`                                                                          |
| `use NS.NAME`          | every pattern of a `pattern-set` a library or the map declares, each named `SET.NAME` (`work-ref.work-id`) |
| `deny "TOKEN"`         | a literal token, matched in any case where it stands as a whole word; every token is named `deny`          |

A pattern is matched against one line at a time, anywhere in the line:
comments, strings and code alike. Its finding (`RELMAP-POL004`,
`scan-match`) names where (`PATH:LINE`, `tracked path PATH`,
`commit SHA message line N`, `commit SHA adds PATH:LINE`,
`commit SHA path PATH`), the pattern's name, and what it matched.

A map document's own `deny` and `pattern` lines are no match: the line
that refuses a token does not refuse itself.

## The built-in set: `core.work-ref`

`$relmap/profiles/core/patterns.kdl` declares one set, in effect only
where a map's `scan` block uses it. It refuses references into a
work-tracking store, in the shapes such a store writes them:

| Pattern                | Matches                                                                                                    |
| ---------------------- | ---------------------------------------------------------------------------------------------------------- |
| `work-ref.work-scheme` | a `work:` reference, not after a word character or a colon (so `crate::work::name` is none)                |
| `work-ref.work-id`     | an item id: ten letters of `bcdfghjkmnpqrstvwxz` as a whole word, in any case                              |
| `work-ref.store-id`    | a store id: sixteen of those letters as a whole word, in any case                                          |
| `work-ref.work-entry`  | a dated entry name carrying an id: `DD-HHMM-` and ten of those letters, then `-`, `.` or the end of a word |
| `work-ref.work-state`  | an item's state file: `meta/` and two of those letters, then `/`, an id and `.yaml`                        |

## Disabling a pattern

`disable PATTERN reason="…"` turns a pattern off everywhere;
`disable PATTERN "GLOB"… reason="…"` turns it off for the files the
patterns match, in the tree and in the commits that touch them. A
disable is for a false positive: a pattern that matches what is no
reference here.

## Accepting a match

An acceptance excuses one pattern's matches in one place, with a
reason:

- `accept PATTERN file="PATH" sha256="HEX" reason="…"`: the file's
  lines and its path, pinned to its content, the SHA-256 of its bytes.
  An edit makes the acceptance stale, and the file fails again. The
  commits of the window that added a line the file still holds are
  covered too.
- `accept PATTERN commit="SHA" reason="…"`: the commit's message, its
  added lines and the paths it touches.

An acceptance that excuses nothing is an error (`RELMAP-POL006`,
`scan-stale`): a file whose bytes are not the pinned ones, a commit
outside the window, a pattern that matches nothing there. There are no
glob acceptances: a glob is a `disable`.

Every disable and acceptance in force is said on every run, with its
reason (`RELMAP-POL005`, `scan-excused`, at the level `info`): an
excuse nobody reads is not a deliberate one. Excuses of one form that
name the same files, or the same file or commit, for the same reason
are said in one line, their patterns in the order the map writes them,
at the first one's place: a set's patterns turned off for one corpus
read as one excuse.

## The window of history

The commits whose messages, added lines and touched paths are read:

| Line                 | Window                                            |
| -------------------- | ------------------------------------------------- |
| `history from="SHA"` | from the floor commit, itself included, to `HEAD` |
| `history last=N`     | the last N commits `HEAD` reaches                 |
| none                 | the last 100 commits `HEAD` reaches               |

The task's row says the window it read and the commits it spans
(`100 commit(s) of the window (last 100 (the default)): 3e08fa648065..624e6bd4044a`).

A merge's message is read, and so is its resolution: the lines it adds
that none of its parents has, as git's combined diff (`git show --cc`)
shows them, such as a conflict resolved with a line neither side
wrote. What it keeps from a parent is read in that parent's commits,
not again in the merge, so an acceptance of the commit that added a
line covers it wherever a merge carries it. A finding in a resolution
reads `commit SHA adds PATH:LINE`, as one in any other commit does,
and the row counts the merges (`3 merge(s): message and resolution`).

A window that cannot be read as declared withholds the verdict (exit
3, `incomplete`), never passes: a floor the repository does not hold or
`HEAD` does not reach, a shallow checkout whose cut lies inside the
window, a directory that is no git work tree.

## Layers: what `map.local/` may say

A pattern belongs to the layer it is declared or used in: a committed
map document, or one under `map.local/`. A private token is declared
under `map.local/`, never committed, and a finding of a local pattern
shows its name alone, never what it matched.

A `disable` or `accept` names the patterns of its own layer alone: a
local line cannot excuse what the committed map refuses, and an excuse
of a private pattern stays as private as the pattern. The window is
declared in a committed document, once.

## What `vet map` refuses

`RELMAP-POL007` (`scan-declaration`), each at its declaration:

- `use` of a set no document the map reads declares;
- a pattern named `deny`, or two patterns of one layer with one name;
- a `disable` or `accept` naming no pattern of its layer;
- an `accept` of a file without `sha256=`, or naming a file and a
  commit;
- `history` with both `from=` and `last=`, neither, twice, or under
  `map.local/`.

A pattern that is no regular expression is `RELMAP-RUN001`. A `disable`
or `accept` without `reason=` does not read.

## What the scan does not read

- what git does not track: `map.local/`, ignored and untracked files;
- the content of binary files (a NUL in their first 8000 bytes), whose
  paths are still read; the row counts them;
- the lines of a text file over 500 KiB (512,000 bytes; a file of
  exactly that size is read), whose path is still read: the run names
  each one on standard error and counts them in its row, so it says
  what it did not read:
  `note: scan: PATH is over 500 KiB: its path is read, its lines are not`;
- what a merge keeps from its parents, which their commits carry.

The scan writes nothing and fixes nothing: `relmap fix` does not run
it. `--only scan` runs it alone.
