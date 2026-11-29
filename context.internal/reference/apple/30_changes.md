# The changes

Each change says what is missing (from `10_verified.md`), a draft of
what relmap would declare, and who owns it. Every one is a **draft**:
nothing here is ruled. The questions a ruling has to settle are in
`90_open-questions.md`.

The line `../environments/00_overview.md` drew holds: relmap says what
a repository needs and runs it on the host it is on; devenv sets up
machines (the MacBook Neo among them); pipelines publish. Nothing here
makes relmap reach another machine.

## M1. An Apple profile: what an app repository holds

**Missing.** Only `Package.swift` marks a component (rows 1, 2). An
app's project, its targets, and the files Xcode reads (plists,
entitlements, privacy manifests, asset and String Catalogs, xcconfigs,
test plans) are unclassed, so `vet map` warns of each and no action can
select them.

**Draft.** A profile `apple` (in `swift/` or beside it) with:

- classes: `xcode-project` (`*.xcodeproj/project.pbxproj`,
  `*.xcworkspace/contents.xcworkspacedata`, `*.xcscheme`),
  `xcodegen-spec` (`project.yml`, `project.json`, marked only where it
  holds `targets`), `tuist-manifest` (`Project.swift`,
  `Workspace.swift`, `Tuist.swift`, `Tuist/**/*.swift`), `apple-plist`
  (`*.plist`), `apple-entitlements` (`*.entitlements`),
  `privacy-manifest` (`PrivacyInfo.xcprivacy`), `asset-catalog`
  (`*.xcassets/**/Contents.json`, and the images beside them as
  binary), `string-catalog` (`*.xcstrings`), `xcconfig`
  (`*.xcconfig`), `interface-file` (`*.storyboard`, `*.xib`),
  `test-plan` (`*.xctestplan`), `fastlane-config` (`fastlane/*file`),
  and `.xcode-version` as a manifest;
- components: an app is a unit the map names, `component
kind=ios-app|watchos-app|app-extension`, because no profile parses
  `project.pbxproj`. An XcodeGen spec is YAML, so a later step can
  infer one component per target and its bundle identifier
  (`PRODUCT_BUNDLE_IDENTIFIER`) as the public identifier; a Tuist
  manifest is Swift and cannot be read without running it;
- ignore sets: `*.xcarchive/`, `*.ipa`, `*.dSYM.zip`, `*.xcresult/`,
  `fastlane/report.xml`, `fastlane/Preview.html`,
  `fastlane/test_output/`, and the generated `*.xcodeproj/` where an
  XcodeGen or Tuist spec stands beside it (question 2);
- `.gitattributes`: String Catalogs and `Contents.json` as text,
  images and `*.car` as binary; what `project.pbxproj` gets is
  question 2.

**Owner.** relmap's libraries. A repository adds its own units.

## M2. Actions bound to a platform

**Missing.** An action cannot say it runs only on macOS (row 5). On
Linux, `xcodebuild` is `tool-missing` and withholds the run with exit
3, which no `--allow-skip` lets through (rows 6, 7). The only way out
today is a label (row 8), and then a Linux run does not mention the
action at all: nobody can tell "the Mac has not looked at this" from
"nothing needed the Mac".

**Draft.**

```kdl
action xcode-test kind=test tool=apple.xcodebuild {
    platform macos
    on units {
        kinds ios-app watchos-app
    }
    …
}
```

- `platform linux|macos…` on an action, as a provider takes it. On a
  host of another platform its tasks are not started and are listed
  with the skip reason `other-platform`, the platform they wait for
  and the units they would have run on.
- `other-platform` is prominent, so a Linux run that leaves the Mac's
  half undone still exits 3, and `--allow-skip other-platform` lists
  it without withholding: the Linux half's verdict, said as such.
- A tool's `provide` nodes that hold on no platform the action runs on
  are not resolved, so no `tool-missing` follows.
- `vet map` refuses an action bound to a platform its tool provides
  nothing on.

**Owner.** relmap.

## M3. Asking whether a change needs the Mac

**Missing.** The cost of the cloud is the decision to start it. relmap
already answers which units a change reaches (row 15), but nothing
turns that into "which macOS-bound tasks does this change plan".

**Draft.** `relmap plan check|test --platform macos [--changed]
--json` plans as a macOS host would and lists only the tasks bound to
macOS: an empty plan is the answer "no Mac needed". The same flag on
the run verbs, on a Mac, runs only those tasks, so the Mac does not
repeat what Linux ran. A pipeline starts a macOS job only when the
plan is not empty.

What the plan cannot know is whether a Mac already vouched for the
same inputs on another commit. Run results are never cached (standing
decision, `../design/10_decisions.md`), so remembering that a
fingerprint was verified is the pipeline's (a commit status keyed by
`relmap fingerprint`), not relmap's. Question 4.

**Owner.** relmap (the flag); the reusable workflow (M4).

## M4. The reusable workflow: a macOS job that runs only when planned

**Missing.** Every job runs on one `runs-on`; only `release-build`
takes several runners (row 16).

**Draft.** Inputs `macos-runs-on` (a GitHub-hosted label such as
`macos-26`, or a self-hosted label) and `macos: auto|always|never`.
The Linux job runs everything and `plan … --platform macos`; the macOS
job starts only when that plan is not empty (`auto`), runs
`relmap check --platform macos` and `relmap test --platform macos`,
and the run's verdict is both jobs'. `release-build-runs-on` already
covers the release build on a Mac.

A repository whose Mac is Xcode Cloud instead takes no macOS job: the
build is an action that starts an Xcode Cloud workflow through the App
Store Connect API and waits for it (M6). Question 3.

**Owner.** relmap's workflow.

## M5. Xcode as a pinned tool, and the simulators and devices

**Missing.** No tool for Xcode, no simulator or device provider
(row 4).

**Draft.** In an `apple` library:

- `tool xcode`: `provide host`, version from `xcodebuild -version`,
  pinned by `.xcode-version` (the file xcodes reads; Xcode Cloud
  takes its Xcode from the workflow instead),
  `hint "xcodes install {version} && xcodes select {version}" when="os
macos"`; `provide env "DEVELOPER_DIR"` for a runner that keeps
  several Xcodes. Its `bin`s are `xcodebuild` and `xcrun`.
- `provider simulator` (`kind capability`, `platform macos`, probe
  `xcrun simctl list runtimes`) and `provider device` (`platform
macos`, probe `xcrun devicectl list devices`). A provider's probe
  takes no placeholder, so a repository needing a given runtime or
  device declares its own probe beside the library's.
- actions, all `platform macos`: `xcodebuild-build` (build for a
  generic simulator destination, signing off), `xcodebuild-test`
  (kind test, the `.xcresult` read as JUnit through `xcresulttool` or
  xcbeautify), `xcodebuild-archive` and `export-ipa` (kind build, the
  signing credentials as files, M9).

**Owner.** relmap's libraries.

## M6. What runs on Linux

This is where the time goes, and most of it needs no new mechanism:
ordinary actions in the `apple` library, all unbound.

- `swift.swift-test`, `swift.swift-format` on every package (today);
- SwiftLint on Swift sources: on Linux it is built from source or
  run from its image, and loads SourceKit from the toolchain the swift
  library installs (`LINUX_SOURCEKIT_LIB_PATH`); its `analyze` rules
  need an `xcodebuild` log and stay on the Mac;
- a plist check (every `apple-plist`, `apple-entitlements` and
  `privacy-manifest` parses as a property list, XML or binary);
- a String Catalog check (valid JSON; every key of the source
  language has a value in each declared language, none `stale`).
  Xcode adds the keys when it builds, so a catalog is only as current
  as the last Mac build;
- an asset catalog check (each `Contents.json` parses and names files
  that exist; the app icon has its 1024 pt image, without alpha);
- a privacy manifest check: the required-reason APIs a target's
  sources call, against the reasons its `PrivacyInfo.xcprivacy`
  declares;
- an XcodeGen spec check: XcodeGen builds and runs on Linux, so the
  project can be generated and checked here, and built on the Mac;
- a metadata check over a `fastlane/metadata/` tree (the length limits
  of name, subtitle, keywords, promotional text, description, release
  notes) and a screenshot check (each file's size is one App Store
  Connect accepts, no alpha, and a watch app has Watch screenshots);
- App Store Connect API actions (`kind=run`, network, the API key as a
  file): bundle identifiers, certificates and profiles; start an Xcode
  Cloud build run (`ciBuildRuns`) and fetch its artifacts; read review
  state. The app record itself can only be created on the App Store
  Connect website, so it is an owner action, as is the first Xcode
  Cloud workflow, which only Xcode can set up (on the Neo).

Not on Linux: compiling the app targets. SwiftUI, UIKit and WatchKit
need the Darwin SDK, which Xcode's licence keeps off non-Apple hardware
(question 5).

**Owner.** relmap's libraries; repositories enable what they use.

## M7. The two version numbers

**Missing.** A build carries a marketing version
(`CFBundleShortVersionString`, up to three integers) and a build
number (`CFBundleVersion`, which must grow for every upload of a
version). relmap cannot read or check either (row 10), and a relmap
prerelease (`1.4.0-rc.1`) is not a marketing version.

**Draft.**

- `version-file PATH plist=KEY` and `xcconfig=KEY` (a `MARKETING_VERSION`
  in an xcconfig or the XcodeGen spec's `settings`, which `yaml=`
  already reads);
- a line's `apple-version #true` (name open): the marketing version is
  the release version without its prerelease, so `rc` releases of
  `1.4.0` are TestFlight builds of `1.4.0`;
- the build number is the deploy action's: it reads the highest build
  number App Store Connect holds for the version and uploads the next.
  relmap does not count (question 6).

**Owner.** relmap (the version file kinds and the line setting); the
deploy library (the build number).

## M8. TestFlight and the App Store as a deployment

**Missing.** No artifact kind for an `.ipa`, no target for App Store
Connect (row 11). The deployment model fits (row 12) except where App
Store Connect is slower than a deploy: processing takes minutes and
review takes days.

**Draft.**

```kdl
target app-store kind=deployment {
    deploy apple.asc-deploy
    setting app-id "1234567890"
    env testflight name="internal" channel=rc
    env review name="app-store" channel=stable {
        promote from=testflight soak="48h"
    }
}
artifact ios-ipa component="apps/ios" kind=ipa {
    name "App-{version}.ipa"
    to app-store
}
```

- artifact kinds `ipa` (and `xcarchive` for the dSYMs it holds), built
  by the release build on a macOS runner;
- `apple.asc-deploy`: `apply` uploads the IPA (from Linux, through App
  Store Connect's Build Upload API, plain HTTPS with the API key's
  token; `20_landscape.md`) and, for the store
  environment, attaches the build to the version and submits it;
  `probe` reads the build App Store Connect serves to the environment;
- the stamp a probe reads: App Store Connect keeps the marketing
  version and build number, not relmap's build identity. The deploy
  writes `relmap-version` and `relmap-build` into the build's
  TestFlight notes (the beta build localization), which the API
  returns (question 7);
- a probe answer for "submitted, not yet live": waiting for review,
  in review, pending developer release. `unknown` would make it an
  error; it needs a state of its own (`pending`), under which the
  environment neither redeploys nor counts as live for a promotion's
  soak;
- phased release (the store's 7-day rollout) as the store
  environment's soak, read from the probe's `since`.

**Owner.** relmap (the artifact kind, the `pending` state); the
`apple` library (the deploy action).

## M9. Signing

Credentials already reach a task as files (row 13): the App Store
Connect API key (`.p8`), a distribution certificate (`.p12`) and its
password, and provisioning profiles, each bound to a 1Password
reference. What the `apple` library needs to say:

- an archive and export action that signs with Xcode's automatic
  signing and the API key (`-allowProvisioningUpdates` with the key's
  path, issuer and id), so no profile is kept by hand;
- or, for a repository that keeps its own, a temporary keychain made
  and deleted by the task (macOS only) holding the `.p12`.

No new mechanism. App Store signing stays on the Mac: an `.ipa`
signed on Linux (zsign, xtool) is a development build at best
(`20_landscape.md`, question 5).

## M10. Release notes

A release record's summary and categories are what App Store "What's
New" and TestFlight "What to Test" want, within 4000 characters and
per locale. The deploy input does not carry them today. Draft: the
input document holds the line's release notes for the version, and
the deploy action writes them; translation stays the repository's.
Question 8.

## M11. The MacBook Neo (devenv, not relmap)

relmap never reaches another machine. What the Neo is for, and who
sets it up:

- devenv: a `hosts/` target for it (`macos.sh` as it is, plus SSH
  over a private network such as Tailscale, and a self-hosted GitHub
  Actions runner labelled for it), so `macos-runs-on` (M4) can name
  it for the light macOS work;
- the device provider (M5) is then asked on the Neo, where the iPhone
  and the Watch are paired; a device test runs there, on a build the
  cloud made;
- installing a cloud build on the phone needs no Mac: an internal
  TestFlight group gets it minutes after processing. The Neo is for
  debugging, logs, Instruments and device UI tests.
