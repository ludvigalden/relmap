# E3. Repositories a repository needs — recommended

## Today (verified)

relmap sees nothing outside the repository it is run in. An edge
inferred from a manifest ends at a unit of the same map: `go.mod` is
read for the module names of `require` only, and a path that leaves the
repository normalises to nothing, with no edge and no finding
(`pkg/rs/map-model/src/infer.rs`). Rig's `go.mod` replaces
`github.com/ludvigalden/toolkit-go` with `../../ludvigalden/toolkit-go`.

devenv keeps the knowledge elsewhere: a `needs` column in
`bootstrap/repos.txt` (Rig needs toolkit-go; Devbox needs Rig and
toolkit-go) and a `sed` over each `go.mod` for relative `replace`
paths (`cloud.sh`, `repo_needs`).

Two kinds of need exist, and they differ in what a machine must do:

- **a checkout at a place**: Rig builds only with toolkit-go checked out
  at `../../ludvigalden/toolkit-go`;
- **reachable, nothing checked out**: relmap's `Cargo.toml` takes five
  kdlith crates from `https://github.com/ludvigalden/kdlith` at a
  revision. cargo fetches them; the machine needs access to that
  repository and no checkout.

Rig has no `map/` (`10_verified.md`, row 12). Declaring anything for
Rig starts with a map for Rig.

## Design

### The declaration

A new child of the `repo` root, in any map document:

```kdl
repo rig {
    repository toolkit-go {
        origin git="https://github.com/ludvigalden/toolkit-go"
        checkout "../../ludvigalden/toolkit-go"
        reason "go.mod replaces the module with this path"
    }
}
```

```kdl
repo relmap {
    repository kdlith {
        origin git="https://github.com/ludvigalden/kdlith"
        reason "Cargo.toml takes the kdlith crates from git"
    }
}
```

| Child              | Meaning                                                                                                                                               |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `origin git="URL"` | where the repository comes from; required. The spelling `sources.kdl` already uses for a source                                                       |
| `checkout "PATH"`  | a checkout must sit at this path, relative to the repository root and leaving it (it starts with `..`). Absent: the repository must only be reachable |
| `reason "TEXT"`    | why, in a line; required                                                                                                                              |
| `optional=#true`   | (property) the repository works without it; default `#false`                                                                                          |

The node's name is a map name (kebab-case), unique among the
repository's `repository` nodes. No revision is declared: which commit
is checked out is the manifest's or the developer's business, and a
second pin would drift from the first.

`vet map` reads and checks the node like any other. It never looks at
the sibling path: whether a checkout is present is the machine's state,
and `vet map` runs in CI, where a missing sibling is no finding about
the map.

### `relmap list repositories [--json]`

Per declaration, one line:

    repository toolkit-go origin https://github.com/ludvigalden/toolkit-go checkout ../../ludvigalden/toolkit-go state present at /home/user/toolkit-go
    repository kdlith origin https://github.com/ludvigalden/kdlith checkout - state unchecked

`state` is:

| State       | When                                                                                                          |
| ----------- | ------------------------------------------------------------------------------------------------------------- |
| `present`   | the checkout path resolves to a git work tree whose `origin` remote names the same host, owner and repository |
| `other`     | it resolves to a git work tree with another `origin`, or none; the line names what is there                   |
| `absent`    | nothing is there, or no git work tree                                                                         |
| `unchecked` | no `checkout`: relmap never fetches, so it does not test reachability                                         |

Remotes are compared after dropping the scheme, `git@` form, a
trailing `.git` and letter case, so an SSH and an HTTPS remote of one
repository agree. The path is followed through symlinks, and `at`
shows where it lands.

Exit 1 when a declaration that is not optional is `absent` or `other`;
0 otherwise. This is the first `list` verb with `--json` (the others
take `--root` only); its document has the usual `schema` and `query`
envelope and one object per declaration. With E1 it runs over several
roots.

### The undeclared path, later

A `vet map` warning, `RELMAP-MAP014` (`undeclared-repository`, new),
for a manifest dependency whose path leaves the repository with no
`repository` declaring that `checkout`. It is a fact of the committed
files, so it belongs in `vet map`.

It needs reader work first, which is why it is a later step: the
`go.mod` inference reads the first word of `require` lines and has no
notion of `replace … => PATH`, and the `Cargo.toml` inference takes a
dependency table's keys and never its `path` values.

## devenv

Reads `list repositories --json` over the attached checkouts:
`absent` with a public origin is cloned to the path, `absent` with a
private one is reported as missing, `other` is reported. `repo_needs`
and the `needs` column of `repos.txt` go; `repos.txt` keeps what is not
a repository's fact, namely which repositories an environment treats as
core.

## Verification

- a declaration `present`, `absent`, and `other` (a checkout of
  another origin at the path); `optional=#true` absent exits 0;
- SSH and HTTPS remotes of one repository compare equal;
- a `checkout` that stays inside the repository, or is absolute, fails
  `vet map`;
- a symlinked sibling (the cloud layout) is `present` and `at` names
  the real directory;
- `vet map` gives the same result with and without the sibling.
