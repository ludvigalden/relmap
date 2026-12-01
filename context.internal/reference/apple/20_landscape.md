# The tooling outside relmap

What exists for building iOS and watchOS apps from Linux, as of
2026-11-29. Marks: **[V]** read on the linked page that day, **[3P]**
read on a third party's page, **[M]** not verified (memory or
inference). Prices in USD unless marked.

## Linux

| What                  | State                                                                                                                                                                                                                          | Mark, source                                                                                   |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------- |
| Swift                 | 6.4.3 on Linux (6.4 released 2026-09-15); Xcode 27.1 bundles 6.4; Swift Build is SwiftPM's default build system from 6.4                                                                                                       | [V] https://www.swift.org/install/linux/; [V] Xcode 27.1 release notes; [3P] InfoQ             |
| swift-format          | in the toolchain since Swift 6 (`swift format`)                                                                                                                                                                                | [V] swift-format README; Linux [3P] forum                                                      |
| Swift Testing, XCTest | both on Linux, for code that imports no Apple UI or system framework                                                                                                                                                           | [V] github.com/apple/swift-testing; XCTest [M]                                                 |
| SwiftLint             | Linux through its image (`ghcr.io/realm/swiftlint`) or a source build; loads SourceKit from `/usr/lib/libsourcekitdInProc.so` or `LINUX_SOURCEKIT_LIB_PATH`; `analyze` needs an `xcodebuild` log                               | [V] SwiftLint README                                                                           |
| XcodeGen              | builds and runs on Linux since 2.19.0; Swift Package Index builds it on Linux with Swift 6.3 and 6.4                                                                                                                           | [3P] swiftpackageindex.com; generating on Linux [M]                                            |
| Tuist                 | runs on Linux since 2026-02-16, but `tuist generate` and `tuist xcodebuild` are macOS only                                                                                                                                     | [V] https://tuist.dev/blog/2026/02/16/linux                                                    |
| Buildable folders     | Xcode 16's folder groups keep files out of `project.pbxproj`, so adding a file no longer edits the project                                                                                                                     | [V/3P] tuist.dev blog, Apple forums                                                            |
| Property lists        | `Info.plist`, `.entitlements`, `PrivacyInfo.xcprivacy` are property lists; the privacy manifest's keys are `NSPrivacyTracking`, `NSPrivacyTrackingDomains`, `NSPrivacyCollectedDataTypes`, `NSPrivacyAccessedAPITypes`         | [V] developer.apple.com, privacy manifest files                                                |
| String Catalogs       | `.xcstrings` is JSON; Xcode adds keys when it builds                                                                                                                                                                           | [M]                                                                                            |
| Asset catalogs        | compiled by `actool`, macOS only                                                                                                                                                                                               | [M]                                                                                            |
| SwiftUI previews      | no Linux option: OpenSwiftUI did not build on Linux in Aug 2026; editor extensions only imitate the look                                                                                                                       | [3P] OpenSwiftUI                                                                               |
| Upload                | App Store Connect's Build Upload API (`buildUploads`, `buildUploadFiles`, a `BUILD_UPLOAD_STATE_UPDATED` webhook), live since API 4.1 (Oct 2025): HTTPS with the API key's ES256 token, no Mac                                 | [V] developer.apple.com, build uploads; WWDC25 session 324; help page "Upload builds"          |
| Transporter           | Linux build for RHEL 64-bit, API key or JWT; forum reports of unreliable Linux uploads                                                                                                                                         | [V] Transporter User Guide 4.3; Apple forums 799220, 729957                                    |
| fastlane              | `pilot` on Linux needs Transporter and an `AppStoreInfo.plist` a Mac makes; the API-key actions (metadata, screenshots, certificates, profiles) work on Linux; `match`'s keychain is macOS                                     | [V] docs.fastlane.tools pilot; the rest [M]                                                    |
| `asc` CLI             | rorkai/App-Store-Connect-CLI, Go, Linux binaries, upload to review submission (v2.6.0, 2026-07)                                                                                                                                | [3P] its README                                                                                |
| Signing               | zsign re-signs an `.ipa` on Linux with a `.p12` and a profile; rcodesign signs Mach-O and notarizes, but iOS signing is an open issue                                                                                          | [V] github.com/zhlynn/zsign; [V] apple-platform-rs issues 30, 177                              |
| xtool                 | builds a SwiftPM iOS app on Linux, signs it and installs it on a USB device; 2.0 beta builds `.xcodeproj` through Swift Build. No watchOS, no App Store upload, asset catalogs unsupported (as of 2025), no simulator on Linux | [V] github.com/xtool-org/xtool releases (2.0.0-beta.2, 2026-11-25); [V] forums.swift.org 79803 |
| Xcode licence         | "AUTHORIZED ONLY FOR EXECUTION ON AN APPLE-BRANDED PRODUCT RUNNING MACOS"; §2.5 and §2.7 forbid using the SDKs or running Xcode on non-Apple hardware. Every Darwin SDK on Linux (xtool, swift-sdk-darwin, Theos) breaches it  | [V] https://www.apple.com/legal/sla/docs/xcode.pdf (06/08/2026)                                |

No report was found of an `.ipa` built on Linux passing App Review.

## Macs in the cloud

| Service                     | Price                                                                               | Billed                  | Notes                                                                                                                                                                                          | Source                                                     |
| --------------------------- | ----------------------------------------------------------------------------------- | ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Xcode Cloud                 | 25 compute hours a month included with the developer membership; 100 h $49.99/month | compute time            | the first workflow is set up in Xcode; then the App Store Connect API creates workflows (`ciWorkflows`), starts runs (`ciBuildRuns`) and lists archives, logs and test results (`ciArtifacts`) | [V] developer.apple.com/xcode-cloud; API reference         |
| GitHub Actions              | macOS $0.062/min, M2 Pro `-xlarge` $0.102/min (Linux $0.006)                        | per job, by the minute  | `macos-26`: Xcode 26.0.1 to 26.6, simulators 26.2 to 26.5; `xcode-27`: Xcode 27.0 to 27.2                                                                                                      | [V] docs.github.com, runner pricing; actions/runner-images |
| Self-hosted (the Neo)       | free (the planned self-hosted fee was postponed)                                    | none                    | arm64 macOS runners are in public preview                                                                                                                                                      | [V] github.blog changelog 2025-12-16; docs.github.com      |
| Codemagic                   | 500 M2 minutes a month free; $0.095/min after                                       | by the minute           | SSH and VNC into a build machine                                                                                                                                                               | [V] codemagic.io/pricing; docs                             |
| CircleCI                    | M4 Pro, 200 credits/min                                                             | by the minute           | rerun a job with SSH                                                                                                                                                                           | [3P] price; [V] SSH docs                                   |
| Depot, Namespace, WarpBuild | $0.04 to $0.16/min                                                                  | by the second or minute | GitHub Actions runner labels                                                                                                                                                                   | [3P], Namespace [V]                                        |
| AWS EC2 Mac                 | mac-m4 about $1.23/h                                                                | **24 h minimum**        | a whole Mac over SSH or VNC                                                                                                                                                                    | [V] aws.amazon.com/ec2/instance-types/mac; [3P] price      |
| Scaleway                    | M4 16 GB €0.22/h                                                                    | **24 h minimum**        | a whole Mac                                                                                                                                                                                    | [3P]                                                       |
| MacStadium                  | from $149/month                                                                     | monthly                 | a whole Mac                                                                                                                                                                                    | [3P]                                                       |
| Cirrus Runners, Tart        | no new customers; Tart relicensed permissively                                      | —                       | Tart runs macOS VMs on a Mac of one's own                                                                                                                                                      | [3P]                                                       |

Device farms (Firebase Test Lab $5 per device-hour, AWS Device Farm
$0.17 per device-minute, BrowserStack) take an `.ipa` and an XCUITest
bundle that a Mac built ([V] their documentation).

## App Store Connect and the developer program

- **API.** An ES256 token from a team key (an Admin creates it; the
  `.p8` downloads once; individual keys cannot provision). It covers
  bundle identifiers, capabilities, certificates, devices, profiles,
  TestFlight groups, testers and beta review, metadata, localizations,
  screenshots, review submissions, phased and manual release, Xcode
  Cloud, webhooks and build uploads. It cannot create an app record:
  that is done on the website ([V] developer.apple.com, App Store
  Connect API).
- **Enrollment.** $99 a year. An individual sells under their legal
  name; an organization needs a legal entity, a D-U-N-S number and a
  website and mail on its domain ([V] developer.apple.com/programs/enroll).
- **Certificates and devices.** Apple Development and Apple
  Distribution certificates; development and ad hoc profiles list
  registered devices, up to 100 per family a year, the Watch beside
  the iPhone ([V] developer.apple.com support and help; the Watch [M]).
- **TestFlight.** 100 internal testers, 10,000 external; the first
  external build goes through Beta App Review; builds expire after 90
  days ([V] help, TestFlight overview).
- **watchOS.** A watch app is one target since Xcode 14, embedded in
  the iOS app's archive and uploaded in its `.ipa`; a watch-only app
  has an iOS stub. Watch screenshots are required ([V] creating
  independent watchOS apps; packaging [M]).
- **Minimums.** Since 2026-04-28 an upload must be built with Xcode 26
  and the 26 SDKs; Xcode 27.1 (iOS 27.1 SDK) needs macOS 26.6. Apple
  usually raises the minimum each April ([V] upcoming requirements;
  the pattern [M]).

## The MacBook Neo

- A18 Pro (2 performance and 4 efficiency cores), **8 GB of memory,
  not upgradable**, fanless, so it throttles under a sustained load;
  Geekbench between an M1 and an M2 MacBook Air ([V] apple.com specs;
  [3P] MacRumors, Hackaday).
- Xcode runs on it; 8 GB is tight beside one simulator and leaves no
  room for an iOS and a watchOS simulator together ([3P] Digital
  Trends, Apple discussions; the assessment [M]). It is a machine for
  previews, one simulator, devices and an occasional archive, not for
  builds in parallel.
- From Linux: SSH (Remote Login) over Tailscale, with `xcodebuild`,
  `xcrun simctl` and `devicectl` over SSH; signing in an SSH session
  unlocks a keychain first; Screen Sharing for previews ([M]).
- Devices: `devicectl list devices`, `device install app`, `device
process launch` ([V] developer.apple.com, interacting with devices).
  Xcode reaches the Watch through the paired iPhone ([V] Xcode help);
  installing on the Watch with `devicectl` directly is a reported
  workaround, and the tunnel is unreliable ([3P] Apple forums).
  Wireless debugging over Tailscale, rather than one network, is
  unverified.
