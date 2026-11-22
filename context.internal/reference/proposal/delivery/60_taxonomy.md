# Repository kinds

The first draft listed eight kinds of repository and what a shared
layer would have to do for each. With relmap stopping at a document,
the question per kind is smaller: can the document say what this
repository needs said, and who does the rest.

| #   | Kind                                     | Fleet example      | What the delivery document says                                     | Who does the rest                             |
| --- | ---------------------------------------- | ------------------ | ------------------------------------------------------------------- | --------------------------------------------- |
| 1   | Single delivered service                 | MBK, nearly        | one delivery per environment                                        | a script; MBK's three already exist           |
| 2   | Multi-service platform, two environments | Skerry             | many deliveries, ordered, on a prerelease and a stable channel      | the repository's release tool                 |
| 3   | Policy-heavy platform, production only   | Stadga             | many deliveries, ordered, on one channel                            | the repository's release tool, which executes |
| 4   | Library fleet                            | kdlith, ctxmod     | nothing: no delivery is declared                                    | nobody                                        |
| 5   | Static front with edge functions         | MBK's web front    | the artifact of one component shipped by another's target           | the same script                               |
| 6   | Data- and schema-heavy                   | none               | files that precede the code, from `migrations` inputs               | the platform's migration command              |
| 7   | Mixed-language monorepo                  | webprobe, uiforge  | nothing: these publish, and `decide` already answers for registries | a pipeline                                    |
| 8   | Infrastructure-defined                   | Skerry's Terraform | nothing: a stack is a `topology` input, not a delivery              | Terraform                                     |

Notes:

- **Kind 1 must stay cheap.** A single service declares one line, one
  target and one environment. MBK is the test: its scripts stamp what
  they deploy with a git hash because nothing gave them a version.
  Reading one from the delivery document is a few lines of script.
- **Kind 4 is a negative requirement.** A repository whose map
  declares no delivery exports a document with an empty list, and
  nothing about relmap changes for it.
- **Kind 7 lost its motivating case.** The first draft derived
  per-ecosystem version schemes from Stadga; that code is a
  dependency rule (`51_case-stadga.md`).
- **Kind 8 is Terraform's.** Skerry gates its two Terraform
  environments but does not deliver them. Applying a stack is
  Terraform's job, run by hand or as a named action; relmap sees the
  stack as an input whose change reaches the components wired through
  it.

## What the delivery document must never assume

The checks a reviewer applies to any change to it:

- that a line has two channels, or one;
- that a repository has one platform, or one account;
- that a delivery's version label equals what another environment
  shows for the same build;
- that anything will read it at all.
