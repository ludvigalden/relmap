# Declarations, not programs

**Directed.** relmap's declarations say what is true. Logic is
computed by relmap or by a tool. A declaration language that grows
conditions, loops and expressions becomes a programming language
without a debugger, and it gets there one reasonable exception at a
time.

## Where relmap stands today

Measured at `24e7897`:

| Measure                                                  | Value                                |
| -------------------------------------------------------- | ------------------------------------ |
| Schema lines, all families                               | 7,385                                |
| Node types in the schemas                                | about 220                            |
| Schema lines for run declarations alone                  | 2,002                                |
| Lines of authoring reference                             | about 4,700                          |
| Regular expressions in the built-in libraries            | about 400                            |
| Shell one-liners embedded in KDL strings (`"sh" "-c" …`) | 25, the longest about 270 characters |
| Condition forms in the run schema                        | `when` and `unless`, joined by `and` |

There are no loops, no variables and no functions. relmap is not a
programming language. The pressure is visible in two places.

- **Embedded shell.** A secret source computes a token's expiry with
  shell arithmetic and two spellings of `date`. A documentation check
  nests a Go template inside shell inside a KDL string. A whitespace
  fixer is a `for` loop with `grep` and `sed`. Each is a program with
  no file, no name, no test and three layers of quoting.
- **Conditions.** `when` and `unless` choose a provider or a
  configuration by facts about the host and the tree. They are static
  today.

Revision 3 of this proposal would have added a third: a vocabulary of
assertions over observed JSON. It is withdrawn.

## Three tests

**Ruled.** A node is admitted to a schema, or kept in one, only if it
passes all three.

1. **It states a fact, not a procedure.** The order of declarations
   does not change their meaning, and two layers merge mechanically.
   If reading it correctly requires knowing what ran before, it is a
   procedure.
2. **It holds no second language** beyond a command line and a
   pattern. A regular expression that names what to read is a
   pattern. Shell that decides something is a program, and belongs in
   a file or a tool the declaration names.
3. **Its conditions are over static facts.** A condition may select
   on what the map, the tree or the host is. It may not test what a
   command printed. Deciding on a tool's output is what parsers
   classify and relmap computes, not what a declaration branches on.

A proposal for a new node says how it passes each test. One that
fails is redirected to the right home: relmap computes it, or a tool
does.

## What follows for the existing language

- **The 25 shell one-liners become named scripts or tools.** Where
  one is glue around a tool's missing flag, it is a script shipped
  with the library and named by the declaration. Where it is a small
  tool in its own right (the whitespace fixer), it is one.
- **`vet map` warns on embedded shell** in a library: a `sh -c` or
  `bash -c` argument that is more than a single command. It is a
  warning, because a repository's own map may still need the hatch;
  the built-in libraries are held to zero.
- **`when` and `unless` stay static.** The schema's own documentation
  says what they test. No form that reads a command's output is added
  to them.
- **Size is watched, not capped.** The run schema is larger than the
  other families combined. Each addition is weighed against the three
  tests, and a release notes how many node types it added and
  removed.

## What this means for building on relmap

A tool that needs logic relmap's declarations cannot express is the
normal case, not a failure. It is written as a program, in a real
language, against relmap's documents (`../client/`). The declaration
then says only that the program exists and when it runs.
