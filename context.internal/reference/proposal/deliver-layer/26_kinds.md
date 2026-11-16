# Delivery behaviour as data

Revision 2 put each platform's behaviour in a compiled adapter. That
was wrong for this fleet on two counts. A platform's command line
changes its output on the platform's schedule, and a compiled
integration answers with a release; one owner cannot keep several of
those current. And it was unlike relmap, whose every other
integration is a declaration a repository can override in its own
map the same afternoon.

So a platform's behaviour is data. **Directed**, and worked out
below.

## What a kind declares

A platform's profile declares kinds — of target, artifact, binding
and resource — the way profiles declare component kinds today. A kind
carries its attributes and, new here, its delivery behaviour, written
in the vocabulary run libraries already use: a form to run, a reader
for what it prints, the secrets it needs.

Every fragment below is illustrative and uses `nimbus`, a platform
that does not exist, so that no line reads as a claim about a real
command line.

```kdl
profile nimbus layer=ecosystem {
    target-kind service {
        attribute name required=#true
        attribute route

        // What is live, and what is staged.
        observe tool=nimbus.cli {
            secret NIMBUS_READ_TOKEN
            run "nimbus" "services" "show" "{target.name}" "--json"
            read format=json {
                live-build "active.labels.build"
                live-version "active.labels.version"
                staged "uploads[*].labels.build"
            }
        }

        step upload phase=prepare effect=mutate {
            secret NIMBUS_WRITE_TOKEN
            unless staged
            run "nimbus" "services" "upload" "{target.name}" "{artifact.dir}" "--label" "build={delivery.build}" "--label" "version={delivery.version}"
            rehearse "nimbus" "services" "upload" "{target.name}" "{artifact.dir}" "--dry-run"
            capture upload-id "id"
        }
        step activate phase=shift effect=mutate {
            secret NIMBUS_WRITE_TOKEN
            run "nimbus" "services" "activate" "{target.name}" "{capture.upload.upload-id}"
        }
    }

    binding-kind database edge=data resolves=resource {
        observe tool=nimbus.cli {
            secret NIMBUS_READ_TOKEN
            run "nimbus" "db" "migrations" "{resource.name}" "--json"
            read format=json {
                records "applied"
                key "name"
            }
        }
        expect migrations-applied {
            set equals="{delivery.before-code.files}"
            accept-withdrawn #true
        }
    }
}
```

Nothing in it is new machinery in kind: `run` forms, `secret`,
`capture`, JSON paths with `records` and `where`, and placeholders
are what actions and parsers already have. What is new is the place
they are written and the placeholders a delivery adds (`{target.*}`,
`{environment.*}`, `{delivery.*}`, `{resource.*}`, `{artifact.dir}`).

## Overriding

A repository changes any of it without restating the rest, with the
`configure` relmap already has and the layering it already follows —
`core`, `ecosystem`, `structure`, the map, then `map.local/`:

```kdl
// in a repository's map: this platform's activation, done gradually
configure nimbus.service {
    step activate {
        run "nimbus" "services" "activate" "{target.name}" "{capture.upload.upload-id}" "--gradual"
    }
}
```

That is the answer to "integrations rot". They do, in data as in
code. The difference is what a repository can do about it: when a
platform renames a field, the repository overrides one reader in its
own map that day, and the library catches up when it catches up.

## Expectations: a closed vocabulary

A readiness check compares what the map declares with what a command
observed. Most are one of four shapes, and those four are the whole
vocabulary:

| Expectation                                 | Holds when                                                                |
| ------------------------------------------- | ------------------------------------------------------------------------- |
| `present`                                   | every declared binding of the kind has an observed record                 |
| `only-declared`                             | no observed record lacks a declaration                                    |
| `field "PATH" equals= / matches= / exists=` | a field of the observed record has the value, which may hold placeholders |
| `set "PATH" equals=`                        | an observed list equals a declared one                                    |

**Ruled**: the vocabulary does not grow loops, arithmetic,
conditionals or joins across two listings. A check that needs one is
a program. This is the line that keeps a declarative layer from
turning into a bad programming language, and it is drawn before the
first check is written rather than after the tenth exception.

On paper, Skerry's six kinds of check fit: applied migrations are a
set equality; a queue's producers, consumer and dead-letter queue are
`present`, `only-declared`, a set and two fields; the email and
domain checks are fields over listings. That is a claim to test, not
a fact. The test is Skerry's own 29 readiness cases: a check has
become data when its data form reproduces their verdicts
(`80_verification.md`).

## Programs: where data stops

Where a kind's vocabulary does not reach, a declaration names a
program instead of a reader. The four places are the four things a
kind declares:

| Hook      | The program                                                      | Example from the fleet                                         |
| --------- | ---------------------------------------------------------------- | -------------------------------------------------------------- |
| `observe` | prints the observation relmap would otherwise read with a reader | a platform with no machine-readable output                     |
| `expect`  | prints finding records                                           | MBK's check that every media URL in a build exists in a bucket |
| `step`    | does the step                                                    | a deploy that needs a pre-computed asset manifest              |
| generator | writes files from the graph document                             | the contract generators                                        |

```kdl
// in a repository's map: a check that is this repository's alone
expect media-populated on=nimbus.service tool=node.node {
    secret NIMBUS_READ_TOKEN
    run "node" "scripts/check-media.ts"
}
```

A program is an ordinary declared tool, provisioned like any other.
relmap hands it the delivery document, narrowed to the deliveries in
scope and carrying their observations (`22_manifest.md`), as a file
named in its environment, and reads back relmap's own finding
records — the contract `parser … format=adapter` already defines.
The client library is what makes writing one short.

A program has an effect class like any step, receives only the
secrets its declaration names, and is bound by the gate's rules: a
check program that fails is a finding.

## Rendering and generation

The two repositories' generators are the part least obviously data:
a typed environment file, a local emulation stack, a deploy
configuration with resource identifiers from the account.

**Recommended direction**: each binding kind declares the fragment
it contributes to each output, and relmap's owned-files machinery,
which already writes JSON and TOML from layered declarations and
checks their drift, composes them. Deploy configuration is the same
composition done in a `render` step, where observed identifiers are
available.

**Fallback**: the generators stay repository programs over the graph
document, slimmed by the topology parsing they no longer need.

Which holds is found by trying the first on one real output before
committing to it (`90_open-questions.md`, question 2). Pure
generation must stay offline either way: it runs on every
`relmap check`.

## Keeping library data honest

relmap already has the discipline, and delivery kinds join it:

- a library says which version of a tool it was verified against,
  and a repository pins the tool;
- a library's forms are exercised in the suite against recorded
  output of the real tool, replayed by the stub
  (`tests/fixtures/run/libs`);
- a reader that meets output it cannot read fails closed
  (`24_engine.md`): a renamed field is a finding, never a silent
  "nothing is live".

## The fixture platform

`nimbus` is not only for examples. It is a library in the fixture
corpus with invented kinds and a stub for a command line, and every
case that tests the engine uses it and nothing else. The engine's
cases therefore cannot pass if the engine has learned a real
platform's vocabulary, which is how the generality principle is
enforced rather than stated.
