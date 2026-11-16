# Open questions

## Awaiting the owner

| Ruling | Recommended                                                               | Alternative, and what it costs                                                             |
| ------ | ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| K1     | The client crate lives in relmap's repository and is released on its line | A repository of its own: a cleaner layer on paper, and two version numbers to keep in step |
| K2     | One library, in Rust, and a JSON Schema per document for other languages  | A TypeScript package as well: convenient for MBK, and a second reader to keep current      |

## Still open

1. **A build without relmap.** Every current build script falls back
   to the manifest's version when relmap is absent, and ctxmod blanks
   the variable for lint builds. Is "build without relmap" something
   the library offers as a named mode, or something it refuses, so
   that a binary never ships with a version relmap did not present?
2. **Caching.** One export per build is cheap once relmap loads once.
   Should the library also skip the export when none of the paths
   relmap named has changed, or is that the build system's job?
3. **Findings from tools.** A tool's output reaches relmap's report
   through a declared parser. Should the library offer a writer for
   one finding format, so a tool built on it does not choose its own?
4. **The changelog exports.** They predate the schema identity of
   `../relmap/22_documents.md` and say `"schema": 1`. Do they move to
   named schemas in the same release as the new documents, breaking
   the four build scripts once, at the moment the library replaces
   them?
