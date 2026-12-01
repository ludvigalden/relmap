# relmap for iOS and watchOS apps developed from Linux

Status: **built, revision 2.** On 2026-11-29 the owner directed that
every gap be covered in the most general way, without designing for
the App Store. M1 to M10 are built, generalised where the draft named
App Store specifics; M11 is devenv's. `80_built.md` says what was
built, where it differs from the draft, and what was not exercised.
The design files keep the reasoning and describe relmap as it was
before; `context/` is the reference for what relmap does now. It
says what an App Store app's lifecycle needs, where each step can run,
and the changes that let a repository declare it. It builds on `../environments/` (hints,
host tools) and leaves `../proposal/` as it is.

| File                   | What it holds                                                         |
| ---------------------- | --------------------------------------------------------------------- |
| `10_verified.md`       | what relmap does today, checked in the code or by running it          |
| `20_landscape.md`      | the tooling outside relmap: Linux, cloud Macs, App Store Connect, Neo |
| `30_changes.md`        | M1 to M11: the changes, each a draft                                  |
| `80_built.md`          | what was built, where it differs from the draft, what was not run     |
| `90_open-questions.md` | the questions a ruling has to settle, each with a recommendation      |

## Why

The owner will develop iOS apps, and watchOS apps beside them, on Linux
machines and in cloud sessions. A Mac is needed for some steps, and
cloud Macs cost per minute or per day, so the aim is to do everything
that can be done on Linux there, and to start a Mac only when a change
needs one. The owner also has a MacBook Neo, signed in to the
developer account with an iPhone 16 and an Apple Watch paired, which
is too slow to build on but serves everything else.

Each app repository brings its own project, targets and settings.
relmap's part is that such a repository can declare, check, test and
release itself as any other: its structure in `map/`, its checks and
tests as actions, its versions as a line, its releases as deliveries.

## Where each step runs

The cheapest place that can do it, from `20_landscape.md`:

| Step                                        | Where                                                     | Why there                                                                           |
| ------------------------------------------- | --------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| edit, lint, format                          | Linux                                                     | sourcekit-lsp, `swift format`, SwiftLint all run there                              |
| test the logic                              | Linux                                                     | code in Swift packages that import no Apple UI framework                            |
| check plists, catalogs, manifests, metadata | Linux                                                     | they are property lists, JSON and text                                              |
| generate the project                        | Linux (check), Mac (use)                                  | XcodeGen runs on Linux; Xcode reads its output                                      |
| compile the app targets                     | Mac                                                       | SwiftUI, UIKit and WatchKit need the SDK, which the licence keeps on Apple hardware |
| previews, one simulator, devices            | the Neo                                                   | it has Xcode, the devices, and enough memory for one simulator                      |
| simulator tests in CI                       | Xcode Cloud (25 h a month included), then GitHub macOS    | per-minute, started only when a change reaches macOS-bound tests                    |
| archive, sign, export                       | Xcode Cloud, or a GitHub macOS runner                     | Apple Distribution signing with automatic provisioning                              |
| upload to TestFlight                        | Linux                                                     | App Store Connect's Build Upload API (Xcode Cloud uploads by itself)                |
| install on the iPhone and the Watch         | TestFlight; the Neo for debugging                         | an internal tester gets a build minutes after processing                            |
| metadata, screenshots, review, release      | Linux (upload, submit); a simulator (capture screenshots) | every step but creating the app record is in the API                                |

Two things only the owner can do, once per app: create the app record
on the App Store Connect website, and set up the first Xcode Cloud
workflow in Xcode. Both are owner actions.

## What relmap does today

Swift packages check and test on Linux with a pinned, signed toolchain.
Nothing else of an app is in relmap's vocabulary: no Xcode project,
no `xcodebuild`, no simulator or device, no Apple version numbers, no
`.ipa`, no App Store Connect. An Xcode action declared today withholds
every Linux run (`10_verified.md`, rows 6 and 7).

## The changes

| Change | What                                                                                          | Owner             |
| ------ | --------------------------------------------------------------------------------------------- | ----------------- |
| M1     | an Apple profile: projects, specs, plists, catalogs, app units                                | libraries         |
| M2     | `platform` on an action, and the `other-platform` skip                                        | relmap            |
| M3     | `plan --platform macos`: does this change need a Mac                                          | relmap            |
| M4     | a macOS job in the reusable workflow, started only when planned                               | relmap's workflow |
| M5     | Xcode as a pinned tool; simulator and device providers; xcodebuild actions                    | libraries         |
| M6     | the Linux checks: SwiftLint, plists, catalogs, privacy manifests, metadata, App Store Connect | libraries         |
| M7     | the marketing version and the build number                                                    | relmap, libraries |
| M8     | TestFlight and the App Store as a deployment; `ipa`; a `pending` probe state                  | relmap, libraries |
| M9     | signing with the credentials relmap already passes as files                                   | libraries         |
| M10    | release notes in the deploy input                                                             | relmap            |
| M11    | the Neo as a host and a runner                                                                | devenv            |

M2 to M4 are the core: they are what lets a Linux run say "done here,
the Mac's part is pending" and a pipeline start a Mac only when that
part is not empty. The rest is library data, M7, M8 and M10 aside.

## Order

1. M2 and M3, with M5's `xcode` tool and one `xcodebuild-test`
   action, proven against a sample app on a GitHub macOS runner.
2. M1 and M6: an app repository checks cleanly on Linux.
3. M4: the workflow's macOS job.
4. M7, M8, M9, M10: the release path, TestFlight first.
5. M11 in devenv, when the Neo is set up.

The first app repository is the consumer each step is checked against.
