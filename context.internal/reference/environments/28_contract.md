# E6. One JSON contract for the tools verbs — ruled

## Today (verified)

`--json` on the tools verbs writes one object per line with
`"type": "tool"`, in two shapes that share the type:

| Verb                            | Fields today                                                                                 |
| ------------------------------- | -------------------------------------------------------------------------------------------- |
| `tools list`                    | `type`, `name`, `pin`, `pin_source`, `version`, `provenance`, `size`, `used`                 |
| `tools install`, `tools doctor` | resolved: `type`, `name`, `state: "ok"`, `pin`, `version`, `provenance`, `installed`, `size` |
|                                 | not installed yet (doctor): `type`, `name`, `state: "installable"`, `cause`                  |
|                                 | failed: `type`, `name`, `state: <failure code>`, `cause`                                     |

What a consumer has to get elsewhere today:

- **no version of the shape**, where every document verb has a
  `schema` and a `query`, and the ndjson export opens with a header
  record;
- **no root**;
- **notes and failure detail are on stderr only** (`note: NS.TOOL: …`,
  the `  | …` lines of an installer's output), so "why was the host
  refused" cannot be read from the records;
- **no timing**, though the store measures it (`Resolved.seconds`);
- **no store key or executables** as fields; the key is inside the
  `provenance` text;
- `relmap install` is a run verb and already has a contract: task,
  finding and summary records (`run_verdicts.md`). It is not part of
  this change, beyond E1 adding `root`.

## Design

`tools list`, `tools install`, `tools doctor` and `tools path` write
the same stream under `--json`.

First line, a header (as the ndjson export has one):

    {"type":"header","schema":"relmap-tools/1","query":"tools doctor","root":"/home/user/relmap","platform":"linux-x64-gnu","store":"/home/user/.cache/relmap/store/v1","map_local":[]}

Then one record per tool, one shape for every verb:

| Field        | Type            | Meaning                                                                                                                    |
| ------------ | --------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `type`       | `"tool"`        |                                                                                                                            |
| `name`       | string          | `NS.TOOL`                                                                                                                  |
| `used`       | bool            | a whole-repository `check`, `fix`, `test` or `install` uses it                                                             |
| `pin`        | string or null  | the pin as declared                                                                                                        |
| `pin_source` | string or null  | `declared`, `default`, or the file it was read from                                                                        |
| `state`      | string          | `ok`, `installable`, a failure code (`tool-missing`, …), or `recorded` for `tools list`, which resolves nothing            |
| `version`    | string or null  | the resolved version; for `recorded`, the lock's                                                                           |
| `provenance` | string or null  | `host:PATH`, `env:VAR`, `store:KEY`                                                                                        |
| `key`        | string or null  | the store key, for a store entry                                                                                           |
| `bins`       | array           | `{"name","path"}` per executable; empty unless resolved                                                                    |
| `installed`  | bool            | this invocation ran the recipe                                                                                             |
| `size`       | number or null  | bytes of the download                                                                                                      |
| `seconds`    | number or null  | how long resolving took                                                                                                    |
| `cause`      | string or null  | one line, for a state other than `ok` and `recorded`                                                                       |
| `detail`     | string or null  | the end of an installer's output, where there is one                                                                       |
| `notes`      | array of string | what stderr prints as `note:` lines (`not host: …`, `pin 1.94.1 from rust-toolchain.toml`, `waited for another installer`) |
| `hints`      | array of string | E4's hints in effect, when the tool did not resolve from the host                                                          |

Every field is always present. The stderr lines stay as they are; the
records repeat them, they do not replace them.

### What "stable" means

- The contract is this table, written into the usage profile
  (`reference/tools_and_store.md`) when it ships.
- Within `relmap-tools/1`: fields are only added, a field's type and
  meaning never change, and no value of `state` is renamed. A consumer
  ignores fields it does not know.
- Anything else is `relmap-tools/2`, and the header says so first, so a
  consumer can refuse a stream before it misreads one.
- With E1 each record also carries `root`, added by the parent
  (`20_roots.md`); the header's `root` is the same value.
- The header and each record also carry `repository`, the git common
  directory of the root's checkout, added later (`29_env.md`).

The fixture suite holds one golden stream per verb and a check that
every record has exactly the fields of the table.

### Compatibility

The header line and the new fields are additions. Two things change
for a reader of today's output: `tools list` gains `state:
"recorded"` (it had no `state`), and a stream now starts with a
non-tool line. devenv is the only known reader and reads no JSON from
these verbs yet (`cloud.sh` scrapes text), so the change costs nothing
now and would later.

## devenv

Builds the "Tools on PATH" and "Problems during setup" sections of its
generated agent instructions from `tools doctor --json` and the E1 `roots`
record instead of `first_line <tool> --version` and log tails.

## Verification

A golden per verb; the field check; a stream read by a consumer that
knows only `type`, `name`, `state` still works after a field is added.
