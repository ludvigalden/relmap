# Part 2: the client library

The layer other tools stand on. relmap is built on kdlith by pinning
it, linking its crates and running its binary. A tool built on relmap
pins relmap, links a small client library and runs relmap's binary.
This part specifies that library and the contract under it.

It depends on Part 1 for two things: the documents
(`../relmap/22_documents.md`) and relmap having releases to pin
(`../relmap/50_changes.md`, item 4). It needs nothing from Part 3,
and its first users are not delivery tools.

| File                   | Contents                                                             |
| ---------------------- | -------------------------------------------------------------------- |
| `10_contract.md`       | What a tool may rely on: the subprocess, the documents, the versions |
| `20_programs.md`       | How a tool built on relmap is declared, provisioned and run          |
| `90_open-questions.md` | What is still open                                                   |

## Why a library at all

Four repositories already build on relmap, and each does it with a
copied build script of up to 150 lines that:

- locates relmap, by a variable or the path, with an opt-out;
- runs `relmap version` and checks its output is one token;
- runs `relmap version --json`, then `relmap export` with that state;
- checks four files exist;
- hand-wires rebuild triggers for the map, the changelog, the relmap
  binary and three files under `.git`;
- falls back to a manifest version when relmap is absent.

relmap does not tell a consumer how to find it, what it wrote, or
what its answer depends on. Every consumer rediscovers all three. A
fifth repository, MBK, deploys with scripts that take nothing from
relmap at all, and stamps what it deploys with a git hash while its
release line sits at `0.0.0`.

The library is those 150 lines written once, plus typed readers for
the documents.
