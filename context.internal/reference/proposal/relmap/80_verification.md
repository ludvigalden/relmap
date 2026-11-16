# Verification

The workspace's policy applies unchanged: no unit tests, and no
committed test code. The standing gate is the fixture suite. Nothing
in this part needs a new kind of test.

## The documents

- The suite blesses `graph.json` and `delivery.json` for the tern
  fixture, which already declares targets with environments on two
  channels.
- Determinism is a case: export twice, to two directories, and
  compare bytes.
- The same blessed files are what the client library's cases read
  (`../client/`), so a change to a document changes a file a consumer
  depends on, in the same commit.

## Controls

relmap's suite already has the convention: a control layers one
violation over a clean fixture and must fail for that reason alone,
with the exact codes asserted. Controls for this part, each paired
with the clean case it breaks:

| Control                                                       | Must show                                         |
| ------------------------------------------------------------- | ------------------------------------------------- |
| declarations that fail `vet`                                  | no delivery document is written                   |
| stale version files                                           | no delivery document is written                   |
| a delivery order with a cycle                                 | no delivery document; the cycle is named          |
| a withdrawn newest release                                    | the document names the previous one and lists it  |
| a promotion that adds no change                               | the two versions carry the same build             |
| a dependency a `rule` forbids                                 | `vet map` fails with the rule's code              |
| a deciding crate that depends on an executing crate           | relmap's own rule fails                           |
| a library action with embedded shell of more than one command | `vet map` warns                                   |
| an old verb spelling                                          | it runs, and names its replacement                |
| a mutating action interrupted                                 | it is waited for, not killed at the default grace |

## One definition of release state

A fixture changelog built so that the three old rules disagree — a
record dated later with a lower version on another channel, an
ephemeral record that includes a change — and one expected answer
from `latest`, `pending`, `version`, `decide` and `export`.

## Work tests

A work test is a temporary test for one change, kept outside the
repository. It is how a change is shown to work while it is being
made. It is not a tier of the standing gate.
