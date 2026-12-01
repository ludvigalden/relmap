# What relmap does today for an Apple app repository

Read in this branch's code and documentation (main at `51fc2b7f`,
relmap 0.9.0), or observed with the installed `relmap 0.8.1` in a
scratch repository on a Linux host. Nothing was installed into a
store, and no Apple toolchain was at hand.

| #   | Claim                                                                                                                                                                                                                                                                               | How                                                                                                          | Result   |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ | -------- |
| 1   | The swift profile marks a component only by `Package.swift` (`swift-package`), classes `*.swift` and the package manifests, and ignores `.build/`, `DerivedData/` and `xcuserdata/`                                                                                                 | `pkg/kdl/profiles/swift/profile.kdl`                                                                         | verified |
| 2   | Nothing classes or marks an Xcode project (`*.xcodeproj`, `*.xcworkspace`), an XcodeGen or Tuist spec, an asset catalog, a String Catalog, a plist, an entitlements file, a privacy manifest or an `.xcconfig`                                                                      | `grep` over `pkg/kdl/profiles` for each extension                                                            | verified |
| 3   | The swift library declares `swift` (a signed Linux recipe per distribution, the swift.org package on macOS, pinned by `.swift-version`) and `xcodes` (macOS recipe); actions `swift-test` (on), `swift-format` (off), `swift-run`, `xcodes-run`                                     | `pkg/kdl/profiles/swift/tools.kdl`                                                                           | verified |
| 4   | No library declares `xcodebuild`, `xcrun`/`simctl`/`devicectl`, SwiftLint, XcodeGen, Tuist, xcbeautify, fastlane, an App Store Connect client or a code-signing tool                                                                                                                | `grep` over `pkg/kdl/profiles`                                                                               | verified |
| 5   | An action has no platform of its own: its fields carry no `os` or `platform`, and its `when` conditions name none. Only a tool's `provide … when=` and `hint … when=`, and a test provider's `platform`, see the host's OS                                                          | `pkg/kdl/schemas/map/run.kdl` (the `action` node's fields); `run_declarations.md` (the conditions of `when`) | verified |
| 6   | A macOS-only host tool run on Linux is a `tool-missing` skip: the run is `vacuous (tool-missing)`, exit 3                                                                                                                                                                           | a scratch map: `tool xcodebuild { provide host }`, `action … kind=test`; `relmap test`                       | verified |
| 7   | `--allow-skip` takes only `network-denied` and `credentials-missing`; a `tool-missing` skip always withholds                                                                                                                                                                        | `relmap test --allow-skip tool-missing`: clap lists the two values; `run_verdicts.md` (Allowed skips)        | verified |
| 8   | An action with a label runs only when a run names it with `--with LABEL`, so a label keeps an action out of the runs that do not ask for it                                                                                                                                         | `verbs.md` (the run verbs' flags); `run_declarations.md`                                                     | verified |
| 9   | A test provider takes `platform linux\|macos`; on another platform its batches are not started (`precondition-unsupported`, `RELMAP-EXE055`) and the selected cases withhold the run                                                                                                | `test_suites.md` (`provider`), `suite_runs.md`                                                               | verified |
| 10  | A `version-file` is read as `toml=`, `json=` or `yaml=` only; `plist=` fails `vet map` (`KDLITH-BND005`)                                                                                                                                                                            | `pkg/kdl/schemas/map/lines.kdl`; a scratch `version-file "App/Info.plist" plist=…`; `relmap vet map`         | verified |
| 11  | The artifact kinds are `tarball`, `formula`, `npm-tarball`, `static`, `worker-bundle`, `source-tag`, `binary`, `oci-image`; the target kinds `github-release`, `homebrew-tap`, `npm-registry`, `go-module-proxy`, `cloudflare-worker`, `oci-registry`, `object-store`, `deployment` | `pkg/kdl/schemas/map/artifacts.kdl`                                                                          | verified |
| 12  | A `kind=deployment` target takes environments bound to channels, `promote from=ENV soak=… approval=environment\|none`, and a `kind=deploy` action with `probe`, `apply`, optional `plan` and `drift`; a probe answers `live`, `absent` or `unknown`                                 | `deployments.md`                                                                                             | verified |
| 13  | A secret can reach a task as a file (`secret NAME { as file }`: mode 0600, on `/dev/shm` where it exists, removed when the task ends), bound to a 1Password reference                                                                                                               | `credentials.md`                                                                                             | verified |
| 14  | A release line may hold several components on one version and one tag                                                                                                                                                                                                               | `release_lines.md`                                                                                           | verified |
| 15  | `reach`, `affected` and `fingerprint` say which units a change reaches; `test --changed` selects the cases the changed paths reach                                                                                                                                                  | `verbs.md`                                                                                                   | verified |
| 16  | The reusable workflow runs every job on one `runs-on`; only `release-build` takes a matrix of runners (`release-build-runs-on`), and relmap's own release builds its macOS archives on `macos-15`                                                                                   | `.github/workflows/relmap.yml`, `.github/workflows/README.md`, `.github/workflows/release.yml`               | verified |
| 17  | devenv's `macos.sh` sets up a Mac whose home is on an external volume and installs the Command Line Tools; it installs no Xcode, simulator runtime or CI runner                                                                                                                     | `devenv/bootstrap/macos.sh`                                                                                  | verified |

## What follows from it

- A repository whose only Swift is a package already checks and tests
  on Linux: `swift test` and `swift format` run from the store's
  toolchain. That is the logic layer of an app, factored into
  packages.
- Everything that needs Xcode (rows 4 to 7) can be declared today only
  as an action with a label, run with `--with` on a Mac (row 8). A run
  on Linux then says nothing of it: the action is neither pending nor
  skipped, it is absent. Declared without a label, it withholds every
  Linux run (rows 6, 7).
- Simulators and devices fit the provider model as it is (row 9); a
  provider is asked on the host that runs relmap, so a device paired
  with another machine is not one.
- TestFlight and the App Store fit the deployment model (row 12) more
  closely than any release target: an upload is not a release
  artifact anyone downloads, the live build is something a probe can
  ask App Store Connect for, and TestFlight to the App Store is a
  promotion. What does not fit is in `30_changes.md`.
- Nothing writes or checks the two version numbers an Apple build
  carries (rows 10, 11).
