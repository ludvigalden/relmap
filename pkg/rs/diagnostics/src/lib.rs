//! relmap's diagnostic codes and the renderer that writes them in
//! kdlith's shape, and the one JSON encoding relmap writes. A code is
//! never renumbered or reused.

pub mod json;
pub mod time;

/// How much a diagnostic weighs: an error fails the run, a warning is
/// reported and never does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Level {
    Error,
    Warning,
    /// A note that never fails a run.
    Info,
}

impl Level {
    /// The level as a rendered diagnostic spells it.
    pub fn spelled(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Info => "info",
        }
    }
}

/// One registered code.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Code {
    code: &'static str,
    label: &'static str,
    level: Level,
    shape: &'static str,
}

impl Code {
    /// The code, as `RELMAP-<AREA><NNN>`.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The condition's stable kebab-case name.
    pub fn label(&self) -> &'static str {
        self.label
    }

    /// The level a diagnostic of this code takes unless the map sets
    /// the condition's severity itself.
    pub fn level(&self) -> Level {
        self.level
    }

    /// What a message of this code says, with `<placeholders>` for the
    /// values it names.
    pub fn shape(&self) -> &'static str {
        self.shape
    }
}

macro_rules! codes {
    ($($(#[$doc:meta])* $name:ident = $code:literal, $label:literal, $level:ident, $shape:literal;)*) => {
        $(
            $(#[$doc])*
            pub static $name: Code = Code {
                code: $code,
                label: $label,
                level: Level::$level,
                shape: $shape,
            };
        )*

        /// Every registered code, in code order.
        pub static CODES: &[&Code] = &[$(&$name),*];
    };
}

codes! {
    /// A workspace override repeats the path and kind of an earlier one.
    REPEATED_WORKSPACE = "RELMAP-MAP001", "repeated-workspace-override", Error,
        "workspace \"<path>\" kind=<kind> is overridden more than once; merge the overrides into one node";
    /// A unit override repeats the path or selector of an earlier one.
    REPEATED_UNIT = "RELMAP-MAP002", "repeated-unit-override", Error,
        "unit \"<path>\" is overridden more than once; merge the overrides into one node";
    /// A unit selector names parts to include, which no single component
    /// could contain.
    SELECTOR_INCLUDES = "RELMAP-MAP003", "selector-includes", Error,
        "unit \"<selector>\" is a selector and cannot include parts; declare includes on one component path";
    /// A selector the map writes matches no component.
    EMPTY_SELECTOR = "RELMAP-MAP004", "empty-selector", Error,
        "selector <form> \"<pattern>\" matches no component";
    /// A file is matched by no class; the map's unknown-unit policy
    /// decides its level.
    UNCLASSIFIED_PATH = "RELMAP-MAP005", "unclassified-path", Warning,
        "<path> is matched by no class; declare one, or exclude the path";
    /// A file matches several classes equally, and no `overrides` orders
    /// them.
    AMBIGUOUS_CLASS = "RELMAP-MAP006", "ambiguous-class", Error,
        "<path> matches classes <class> and <class> equally; declare which overrides the other";
    /// A marker file that must hold a key cannot be parsed.
    UNREADABLE_MARKER = "RELMAP-MAP007", "unreadable-marker", Error,
        "marker <path> cannot be read for its key: <reason>";
    /// An `apply` names a profile the library does not hold.
    UNKNOWN_PROFILE = "RELMAP-MAP008", "unknown-profile", Error,
        "apply names profile <profile>, which the profile library does not hold";
    /// A unit claims two identifiers in one dimension and the map
    /// declares none to settle it.
    IDENTITY_CONFLICT = "RELMAP-MAP009", "identity-conflict", Error,
        "<path> reads ids <id> and <id> in dimension <dimension> (kinds <kind> and <kind>); declare its id in a unit override";
    /// An identity template names a variable or filter relmap does not
    /// know.
    BAD_TEMPLATE = "RELMAP-MAP010", "bad-identity-template", Error,
        "identity template \"<template>\": <reason>";
    /// A file an identity rule reads cannot be parsed.
    UNREADABLE_IDENTITY_SOURCE = "RELMAP-MAP011", "unreadable-identity-source", Error,
        "<path> cannot be read for its identity: <reason>";
    /// A manifest an inference reads cannot be parsed.
    UNREADABLE_MANIFEST = "RELMAP-MAP012", "unreadable-manifest", Error,
        "<path> cannot be read for its <dependencies|bindings>: <reason>";
    /// An exclude's `dir` value is no single directory name, so it
    /// would match no directory.
    EXCLUDE_DIR_NOT_A_NAME = "RELMAP-MAP013", "exclude-dir-not-a-name", Error,
        "exclude dir \"<value>\" is no directory name; dir matches one name at any depth, so name one directory, or write path \"<value>\" for a path from the root";
    /// A manifest names a dependency by a path that leaves the
    /// repository, and no `repository` declares a checkout at the path
    /// or above it.
    UNDECLARED_REPOSITORY = "RELMAP-MAP014", "undeclared-repository", Warning,
        "<manifest> takes a dependency from <path>, which leaves the repository, and no repository declares a checkout there; declare repository NAME { origin git=\"URL\"; checkout \"PATH\"; reason \"…\" } with that path, or the directory above it that holds the checkout";
    /// A `repository` declares what the schema cannot refuse: a
    /// checkout that is absolute or stays inside the repository, or an
    /// origin that names no host and repository.
    REPOSITORY_DECLARATION = "RELMAP-MAP015", "repository-declaration", Error,
        "repository <name> has <checkout|origin> \"<value>\", which <reason>";
    /// A `target` declares what the schema cannot refuse: a setting its
    /// kind does not take, a missing registry or bucket URL, or an
    /// object key template that names an unknown placeholder or no file.
    TARGET_DECLARATION = "RELMAP-MAP016", "target-declaration", Error,
        "target <name> kind=<kind> <reason>";
    /// A deployment target cannot be deployed as declared: no deploy
    /// action, one that names no `kind=deploy` action, a promotion from
    /// no environment or in a cycle, or more than one artifact.
    DEPLOYMENT_DECLARATION = "RELMAP-MAP017", "deployment-declaration", Error,
        "target <name> <reason>";
    /// An OCI image is delivered to a deployment target and to no
    /// registry: nothing names the image a deploy pulls.
    IMAGE_UNREGISTERED = "RELMAP-MAP018", "image-unregistered", Error,
        "artifact <name> is an oci-image delivered to deployment target <target> and to no oci-registry target: nothing names the image to pull";
    /// A promotion from an environment on another channel of an
    /// artifact that embeds its version: the builds never equal.
    PROMOTION_NEVER_EQUAL = "RELMAP-MAP019", "promotion-never-equal", Warning,
        "target <name> env <env> promotes from <env> on channel <channel>, but artifact <name> embeds its version: the two builds never equal, so <env> never deploys";
    /// A file artifact delivered to a deployment target is published
    /// nowhere a deploy can fetch it from.
    DEPLOY_FILES_UNPUBLISHED = "RELMAP-MAP020", "deploy-files-unpublished", Warning,
        "artifact <name> is delivered to deployment target <target> and to no github-release or object-store target: deploy apply needs --files";
    /// A preset deployment target's default deploy action is declared
    /// by no imported library.
    DEPLOY_ACTION_UNIMPORTED = "RELMAP-MAP021", "deploy-action-unimported", Warning,
        "target <name> kind=<kind> deploys through <action> by default, which no imported library declares";
    /// A delivery to a homebrew-tap target names no formula, so a
    /// release cannot write it into the tap.
    HOMEBREW_FORMULA_MISSING = "RELMAP-MAP022", "homebrew-formula-missing", Error,
        "artifact <name> is delivered to homebrew-tap target <target> with no formula; write to <target> formula=\"NAME\"";
    /// A unit's alias is a name another unit is also known by.
    ALIAS_TAKEN = "RELMAP-MAP023", "alias-taken", Error,
        "<path> declares alias <alias>, which <path> is also known by; a binding naming it would bind both";
    /// A rule's allow lists `names` with no pattern.
    NAMES_EMPTY = "RELMAP-MAP024", "names-empty", Error,
        "rule <name>: its allow lists names with no pattern, so it allows no import; list the names an import may take";
    /// A rule's allow lists `subpath` with no pattern.
    SUBPATH_EMPTY = "RELMAP-MAP025", "subpath-empty", Error,
        "rule <name>: its allow lists subpath with no pattern, so it allows no import; list the subpaths an import may name";
    /// A Terraform or OpenTofu file relmap reads for edges does not
    /// parse as HCL: no edge is read from it.
    UNPARSABLE_HCL = "RELMAP-MAP026", "unparsable-hcl", Warning,
        "<file> does not parse as HCL, so no edge is read from it: <why>";
    /// A module block's source is not a literal string, which Terraform
    /// and OpenTofu refuse: it makes no edge.
    MODULE_SOURCE_NOT_LITERAL = "RELMAP-MAP027", "module-source-not-literal", Warning,
        "module <name> in <file> takes its source from an expression, which terraform init refuses; write the source as a literal string";
    /// A `package` artifact names no file, or is delivered to a target
    /// that takes no package file.
    PACKAGE_DECLARATION = "RELMAP-MAP028", "package-declaration", Error,
        "artifact <name> is a package <reason>";
    /// An input names a marker file, which then marks no unit.
    INPUT_COVERS_MARKER = "RELMAP-MAP029", "input-covers-marker", Warning,
        "input <name> names <file>, a marker file of <kinds>: an input's file marks no unit";
    /// A line's fingerprint names no kind=run action the map declares.
    FINGERPRINT_DECLARATION = "RELMAP-MAP030", "fingerprint-declaration", Error,
        "line <line> has fingerprint <action>, which <reason>";
    /// An artifact's contents or build do not fit its kind: a library
    /// or include outside a tarball, an include that is no file, a build
    /// outside a file artifact, or a file artifact that is incomplete.
    ARTIFACT_DECLARATION = "RELMAP-MAP031", "artifact-declaration", Error,
        "artifact <name> <reason>";
    /// A unit reference names no component, or a part path no file.
    UNKNOWN_UNIT = "RELMAP-LINK001", "unknown-unit", Error,
        "<what> names unit \"<path>\", which the map does not hold";
    /// A line names a channel the changelog configuration does not
    /// declare.
    UNKNOWN_CHANNEL = "RELMAP-LINK002", "unknown-channel", Error,
        "line <line> names channel <channel>, which changelog/config.kdl does not declare (declared: <channel>...)";
    /// A release record names a line the map does not declare.
    UNKNOWN_RELEASE_LINE = "RELMAP-LINK003", "unknown-release-line", Error,
        "release <line> <version> names line <line>, which the map does not declare";
    /// A release's compatibility entry names a line the map does not
    /// declare.
    UNKNOWN_COMPAT_LINE = "RELMAP-LINK004", "unknown-compat-line", Error,
        "release <line> <version> declares compat with line <line>, which the map does not declare";
    /// A release is on a channel the changelog configuration does not
    /// declare.
    UNKNOWN_RELEASE_CHANNEL = "RELMAP-LINK005", "unknown-release-channel", Error,
        "release <line> <version> is on channel <channel>, which changelog/config.kdl does not declare (declared: <channel>...)";
    /// A release is on a channel its line does not list.
    CHANNEL_NOT_ON_LINE = "RELMAP-LINK006", "channel-not-on-line", Error,
        "release <line> <version> is on channel <channel>, which line <line> does not list (listed: <channel>...)";
    /// A change names a category the changelog configuration does not
    /// declare.
    UNKNOWN_CATEGORY = "RELMAP-LINK007", "unknown-category", Error,
        "change <slug> names category <category>, which changelog/config.kdl does not declare (declared: <category>...)";
    /// A change touches a path no component, part, or input claims.
    UNCLAIMED_TOUCH = "RELMAP-LINK008", "unclaimed-touch", Error,
        "change <slug> touches <path>, which no component, part, or input of the map claims";
    /// A change carries a note for a unit the map does not hold.
    UNKNOWN_NOTE_UNIT = "RELMAP-LINK009", "unknown-note-unit", Error,
        "change <slug> has a note for unit \"<path>\", which the map does not hold";
    /// A release's notes file is for a component outside the release's
    /// line.
    NOTES_OUTSIDE_LINE = "RELMAP-LINK010", "notes-outside-line", Error,
        "release <line> <version> has notes for \"<path>\", which is not a component of line <line>";
    /// A release of a line that requires a compat range for another
    /// line declares none for it.
    MISSING_REQUIRED_COMPAT = "RELMAP-LINK011", "missing-required-compat", Error,
        "release <line> <version> declares no compat range for line <line>, which line <line> requires";
    /// A change's `touches` names nothing, so the change reaches nothing
    /// and no version can be computed from it.
    TOUCHES_NOTHING = "RELMAP-LINK012", "touches-nothing", Error,
        "change <slug> touches nothing: its touches names no path";
    /// An exemption subject carries the breaking marker, which no
    /// exemption may cover.
    EXEMPTION_BREAKING = "RELMAP-COV001", "exemption-breaking-marker", Error,
        "exemption <name> subject \"<subject>\" carries the breaking marker, which is never exempt";
    /// An exemption subject has no form the matcher accepts.
    EXEMPTION_SUBJECT = "RELMAP-COV002", "malformed-exemption-subject", Error,
        "exemption <name> subject \"<subject>\": <reason>";
    /// An exemption guard names no line and no path, so it never holds.
    EMPTY_GUARD = "RELMAP-COV003", "empty-exemption-guard", Error,
        "exemption <name> has an unless guard that names no line and no path";
    /// A negated exemption carries a guard, which it cannot use.
    NEGATED_GUARD = "RELMAP-COV004", "negated-exemption-guard", Error,
        "exemption <name> is negated and guarded; a negated exemption takes no unless guard";
    /// An exemption guard names a line the map does not declare.
    UNKNOWN_GUARD_LINE = "RELMAP-COV005", "unknown-guard-line", Error,
        "exemption <name> guards line <line>, which the map does not declare";
    /// A commit adds a change record and stages a path that change
    /// touches.
    SAME_COMMIT_CODE = "RELMAP-COV006", "same-commit-code", Error,
        "commit <commit> adds change <slug> and stages <path>, which the change touches; commit the code first";
    /// A referenced commit changes a unit no change referencing it
    /// touches.
    TOUCHES_INCONSISTENT = "RELMAP-COV007", "touches-inconsistent", Warning,
        "commit <commit> changes <unit>, but no change referencing it touches <unit>";
    /// An in-scope commit that reaches a release line is accounted for
    /// by no change and no exemption.
    UNCOVERED_COMMIT = "RELMAP-COV008", "uncovered-commit", Error,
        "commit <commit> (<subject>) reaches <line>... but no change references it and no exemption covers it";
    /// The configured coverage floor names a commit the repository's
    /// history does not hold.
    UNKNOWN_SINCE_COMMIT = "RELMAP-COV009", "unknown-since-commit", Error,
        "coverage {{ since \"<commit>\" }} names commit <commit>, which the repository's history does not hold";
    /// `coverage --base` names no commit, or one that shares no history
    /// with HEAD.
    UNKNOWN_BASE = "RELMAP-COV010", "unknown-base", Error,
        "--base <ref> <names no commit of the repository|shares no history with HEAD>; coverage cannot be bounded at it";
    /// A commit exempted by hash is not one the repository's history
    /// holds.
    UNKNOWN_EXEMPT_COMMIT = "RELMAP-COV011", "unknown-exempt-commit", Error,
        "exempt-commit \"<commit>\" names commit <commit>, which the repository's history does not hold";
    /// A commit exempted by hash is in scope and a change references it
    /// too, so the exemption excuses nothing.
    EXEMPT_COMMIT_REDUNDANT = "RELMAP-COV012", "exempt-commit-redundant", Warning,
        "exempt-commit \"<commit>\" excuses nothing: change <slug>... references the commit";
    /// A commit exempted by hash, said with its reason whenever the
    /// exemption applies.
    EXEMPT_COMMIT_APPLIED = "RELMAP-COV013", "exempt-commit", Info,
        "commit <commit> (<subject>) is exempt by hash: <reason>";
    /// A staged change or rewrite record names a commit that is not an
    /// ancestor of HEAD.
    STAGED_REF_NOT_ANCESTOR = "RELMAP-HOOK001", "staged-ref-not-ancestor", Error,
        "staged <path> names commit <commit>, which does not resolve to an ancestor of HEAD: <reason>";
    /// A change record is staged together with a path it touches.
    STAGED_SAME_COMMIT_CODE = "RELMAP-HOOK002", "staged-same-commit-code", Error,
        "change <slug> is staged together with <path>, which it touches; commit the code first";
    /// A release record is staged while its line has uncovered commits.
    STAGED_RELEASE_UNCOVERED = "RELMAP-HOOK003", "staged-release-uncovered", Error,
        "staged release <path> of line <line> cannot be committed: commit <commit> of that line is uncovered";
    /// A file is staged with the conflict markers of the merge, rebase,
    /// cherry-pick or revert in progress.
    STAGED_CONFLICT_MARKERS = "RELMAP-HOOK005", "staged-conflict-markers", Error,
        "<path> is staged with the conflict markers of the <operation> in progress; resolve them and stage it again";
    /// A hook file exists that relmap did not write.
    FOREIGN_HOOK = "RELMAP-HOOK004", "foreign-hook", Error,
        "hook <path> was not written by relmap; remove it, or call relmap hook run <hook> from it";
    /// A path under `map.local/` is staged.
    STAGED_LOCAL_PATH = "RELMAP-HOOK007", "staged-local-path", Error,
        "<path> lies under map.local/, which belongs to one machine and is never committed; unstage it (git restore --staged <path>)";
    /// `hook install` under a `core.hooksPath` of the global or system
    /// git configuration: that directory has no hook of a name relmap
    /// installs, so git runs none of that name in the repository.
    HOOK_NOT_REACHED = "RELMAP-HOOK008", "hook-not-reached", Warning,
        "core.hooksPath <dir> has no <hook>: git runs no <hook> hook in this repository, so relmap's <path> never runs";
    /// A remote tag's object is not in the repository, so its
    /// annotation cannot be read without a fetch relmap never makes.
    TAG_OBJECT_MISSING = "RELMAP-TAG001", "tag-object-missing", Error,
        "the repository does not hold the object of tag <tag> (<object>); run git fetch --tags <remote> first: relmap reads tags and never fetches";
    /// A remote tag is lightweight or names no tag object, so it carries
    /// no identity annotation.
    TAG_NOT_ANNOTATED = "RELMAP-TAG002", "tag-not-annotated", Error,
        "tag <tag> of remote <remote> carries no identity to compare";
    /// The commit coverage is assumed at names no commit.
    UNKNOWN_WATERMARK = "RELMAP-DEC001", "unknown-watermark", Error,
        "--assume-covered <name> names no commit of the repository; coverage cannot be assumed at it";
    /// The commit coverage is assumed at is no ancestor of HEAD.
    WATERMARK_NOT_ANCESTOR = "RELMAP-DEC002", "watermark-not-ancestor", Error,
        "--assume-covered <name> names commit <commit>, which is no ancestor of HEAD; coverage cannot be assumed at it";
    /// The runtime edges between lines order them in a cycle.
    DELIVERY_CYCLE = "RELMAP-DEC003", "delivery-cycle", Error,
        "the lines cannot be delivered in order: <cycle>";
    /// `publish` runs on a working tree that differs from HEAD.
    PUBLISH_UNCLEAN = "RELMAP-PUB001", "publish-unclean", Error,
        "the working tree differs from HEAD (<paths>): commit or remove it, then publish";
    /// `publish` runs elsewhere than at the tip of the remote's branch,
    /// or in a shallow checkout.
    PUBLISH_NOT_AT_REMOTE = "RELMAP-PUB002", "publish-not-at-remote", Error,
        "HEAD is <commit>, but <remote> <branch> is at <tip>: publish what the branch holds, from its tip";
    /// A decision of what the branch releases is an error.
    PUBLISH_DECIDE_ERROR = "RELMAP-PUB003", "publish-decide-error", Error,
        "decide finds an error in <release>: <error>";
    /// A gate step (`install`, `check`, `test`) did not pass.
    PUBLISH_GATE_FAILED = "RELMAP-PUB004", "publish-gate-failed", Error,
        "relmap <verb> did not pass: the commit is not gated, and nothing was minted";
    /// A release ships files, which the release workflow builds.
    PUBLISH_SHIPS_FILES = "RELMAP-PUB005", "publish-ships-files", Error,
        "<release> ships <n> file(s): the release workflow publishes it";
    /// A tag could not be minted, pushed or found on the remote after.
    PUBLISH_TAG_FAILED = "RELMAP-PUB006", "publish-tag-failed", Error,
        "<remote> refused the tag <tag>";
    /// A release written with a built digest does not build to it
    /// again at its build commit.
    PUBLISH_BUILT_MISMATCH = "RELMAP-PUB007", "publish-built-mismatch", Error,
        "<release> was written with built digest <digest>, but its fingerprint prints <digest> at <commit>: the build does not reproduce";
    /// A deploy probe answered nothing relmap can read.
    PROBE_UNREADABLE = "RELMAP-DEP001", "probe-unreadable", Error,
        "<deployment>: the probe <reason>";
    /// The live build is a release newer than the target version.
    LIVE_AHEAD = "RELMAP-DEP002", "live-ahead", Error,
        "<deployment>: <version> is live, newer than the target <version>; yank it or roll back with --to";
    /// The live build is no release of the line.
    LIVE_UNKNOWN = "RELMAP-DEP003", "live-unknown", Error,
        "<deployment>: the live build <build> is no release of line <line>";
    /// A file handed to `deploy apply` differs from the tag's digest.
    FILE_DIGEST_DIFFERS = "RELMAP-DEP004", "file-digest-differs", Error,
        "<deployment>: file <file> has sha256 <digest>, but tag <tag> lists <digest>";
    /// The release's tag lacks a digest the deployment needs.
    TAG_INCOMPLETE = "RELMAP-DEP005", "tag-incomplete", Error,
        "<deployment>: tag <tag> lists no <sha256|oci> digest of <file>";
    /// What is live changed between the plan and the apply.
    LIVE_CHANGED = "RELMAP-DEP006", "live-changed", Error,
        "<deployment>: <build> is live now, but the plan saw <build>; plan again";
    /// After apply, the probe does not see the target build live.
    NOT_LIVE_AFTER_APPLY = "RELMAP-DEP007", "not-live-after-apply", Error,
        "<deployment>: after apply the probe answers <state>, not <version> live";
    /// `--to` names no release the environment can deploy.
    UNDEPLOYABLE_VERSION = "RELMAP-DEP008", "undeployable-version", Error,
        "--to <version> names no published, unyanked release of line <line> on channel <channel>";
    /// A plan or probe document was made at another commit than HEAD.
    DOCUMENT_ELSEWHERE = "RELMAP-DEP009", "document-elsewhere", Error,
        "<file> was made at <commit>, not at HEAD <commit>";
    /// A prepared plan is missing or prepared for another build.
    PREPARED_MISMATCH = "RELMAP-DEP010", "prepared-mismatch", Error,
        "<deployment>: the prepared plan <path> <reason>";
    /// The probe reports that the live deployment drifted.
    DEPLOY_DRIFT = "RELMAP-DEP011", "deploy-drift", Warning,
        "<deployment>: the live <version> drifted from what was applied";
    /// A deployment target's deploy action resolves to no action.
    DEPLOY_ACTION_MISSING = "RELMAP-DEP012", "deploy-action-missing", Error,
        "target <name> deploys through <action>, which the map does not declare";
    /// What apply would deploy is not what the plan it was handed
    /// judged, so not what was approved.
    TARGET_CHANGED = "RELMAP-DEP013", "target-changed", Error,
        "<deployment>: the plan deploys <version>, but <version> is the target now; plan again";
    /// A probe answered `unknown`.
    PROBE_UNKNOWN = "RELMAP-DEP014", "probe-unknown", Error,
        "<deployment>: the probe cannot say what is live: <detail>";
    /// A promotion with a soak whose source answered no `since`.
    SINCE_UNKNOWN = "RELMAP-DEP015", "since-unknown", Error,
        "<deployment>: <source> is live with no since, so its soak of <soak> cannot be judged";
    /// Every release of the deployment's line on its channel is yanked.
    NO_RELEASE = "RELMAP-DEP016", "no-release", Error,
        "<deployment>: every release of line <line> on <channel> is yanked";
    /// The release's tag names another commit than its release commit.
    TAG_MOVED = "RELMAP-DEP017", "tag-moved", Error,
        "<deployment>: tag <tag> names another commit than the release commit of <release>";
    /// The release's tag carries another identity than its version file.
    PUBLISHED_VERSION_CHANGED = "RELMAP-DEP018", "published-version-changed", Error,
        "<deployment>: tag <tag> carries another identity than the version file of <version>: the published release changed";
    /// No commit of HEAD's history touched the release record.
    RELEASE_COMMIT_UNKNOWN = "RELMAP-DEP019", "release-commit-unknown", Error,
        "<deployment>: no commit of HEAD's history touched <release>, so tag <tag> cannot be checked against its release commit; in a shallow checkout run git fetch --unshallow";
    /// The branch on the remote moved past the commit a plan was made
    /// at: a newer run plans again.
    PLAN_SUPERSEDED = "RELMAP-DEP020", "plan-superseded", Error,
        "<plan> was made at <commit>, and <branch> on <remote> is at <commit>: a newer run plans again; nothing was applied";
    /// A release decide would publish has records vet changelog fails.
    RELEASE_RECORDS_FAIL = "RELMAP-DEP021", "release-records-fail", Error,
        "release <line> <version> is not published: its records fail vet changelog at <commit> (<finding>)";
    /// A dependency path the map's rule forbids exists.
    RULE_VIOLATION = "RELMAP-RULE001", "rule-violation", Error,
        "rule <name>: <consumer> reaches <dependency> along <path>, which the rule forbids (<reason>)";
    /// Units depend on one another in a circle over the checked edge
    /// kinds.
    DEPENDENCY_CYCLE = "RELMAP-RULE002", "dependency-cycle", Error,
        "dependency cycle over <kind>...: <unit> -<kind>-> ... -<kind>-> <unit>";
    /// The map enables a built-in check that has nothing to read, or a
    /// file it cannot read.
    CHECK_NOT_EVALUATED = "RELMAP-RULE003", "check-not-evaluated", Warning,
        "check <check> is not evaluated: <reason>";
    /// A source file imports a unit of another component that no
    /// manifest of the file's components depends on.
    UNDECLARED_IMPORT = "RELMAP-RULE004", "undeclared-import", Error,
        "check undeclared-import: <file> imports <name> from <unit>, and no manifest of <component> depends on it";
    /// A declaration family, one of its documents, or the changelog
    /// index cannot be read from disk.
    UNREADABLE_DECLARATIONS = "RELMAP-LOAD001", "unreadable-declarations", Error,
        "cannot read <what>: <reason>";
    /// A declaration family's directory holds no document.
    EMPTY_FAMILY = "RELMAP-LOAD002", "empty-family", Error,
        "<family>/ holds no .kdl documents";
    /// The repository's areas cannot be walked.
    UNWALKABLE_TREE = "RELMAP-LOAD003", "unwalkable-tree", Error,
        "cannot walk the repository: <reason>";
    /// The changelog configuration reads but settles no configuration.
    UNSETTLED_CONFIG = "RELMAP-LOAD004", "unsettled-config", Error,
        "changelog/config.kdl <does not settle: <mismatch>|settles no configuration>";
    /// A document relmap writes holds a value its one JSON encoding
    /// cannot carry.
    UNENCODABLE_DOCUMENT = "RELMAP-OUT001", "unencodable-document", Error,
        "cannot encode <what>: <reason>";
    /// A text is longer than the changelog configuration allows.
    TEXT_OVER_LIMIT = "RELMAP-LEN001", "text-over-limit", Error,
        "the <field> of <what> is <n> graphemes, over the limit of <max>";
    /// A release record sits in a directory named by a bare version
    /// instead of `<line>-<version>`.
    BARE_VERSION_RELEASE = "RELMAP-PATH001", "bare-version-release-dir", Error,
        "a release directory is named by a bare version; name it <line>-<version>";
    /// A release record declares a line or version its path does not
    /// name.
    RELEASE_PATH_MISMATCH = "RELMAP-PATH002", "release-path-mismatch", Error,
        "release record declares <line> <version>, but its path names <line> <version>";
    /// A change or rewrite record is not filed under a date directory.
    RECORD_NOT_DATED = "RELMAP-PATH003", "record-not-dated", Error,
        "<change|release|rewrite> record <path> is not at changelog/<family>/YYYY/MM/DD/<slug>.kdl";
    /// A record's date directories do not name a calendar day.
    NO_SUCH_DATE = "RELMAP-PATH004", "no-such-date", Error,
        "<path> is filed under <YYYY/MM/DD>, which is no calendar day";
    /// A change record's date directory is not the UTC day of the
    /// newest commit it names.
    CHANGE_MISFILED = "RELMAP-PATH005", "change-misfiled", Error,
        "change record <path> belongs in <directory>: its newest commit <commit> was committed <timestamp>";
    /// A release is dated before a change it includes.
    RELEASE_PREDATES_CHANGE = "RELMAP-REL001", "release-predates-change", Error,
        "release <line> <version> is dated <date>, before change <slug> it includes (dated <date>)";
    /// A release is not greater than a release dated earlier in its
    /// line and channel.
    RELEASE_OUT_OF_ORDER = "RELMAP-REL002", "release-out-of-order", Error,
        "release <line> <version> on channel <channel> is dated <date>, but is not greater than <version> (dated <date>)";
    /// A prerelease is not greater than the line's stable releases
    /// dated earlier.
    PRERELEASE_BELOW_STABLE = "RELMAP-REL003", "prerelease-below-stable", Error,
        "release <line> <version> on channel <channel> is dated <date>, but is not greater than the line's stable <version>";
    /// A release's compat range is not one relmap accepts.
    MALFORMED_COMPAT_RANGE = "RELMAP-REL004", "malformed-compat-range", Error,
        "release <line> <version> declares compat range \"<range>\" for line <line>, which is malformed: <reason>";
    /// A release record is yanked but carries no seal.
    YANKED_UNSEALED = "RELMAP-REL005", "yanked-unsealed", Error,
        "release <line> <version> is yanked but not sealed; only a sealed release can be yanked";
    /// A carry record names a release its line has no record of.
    CARRY_UNKNOWN_RELEASE = "RELMAP-REL006", "carry-unknown-release", Error,
        "carry <line> <version> names release <version>, which line <line> has no record of";
    /// A line's fingerprint prints a digest its current release was not
    /// built to, and no pending change reaches the line.
    UNRELEASED_BUILD = "RELMAP-REL007", "unreleased-build", Error,
        "line <line> builds <digest>, not the built digest of release <version>, but no change waits for its release";
    /// Two rewrite records map one old commit to different
    /// replacements.
    CONFLICTING_REPLACEMENT = "RELMAP-RWR001", "conflicting-replacement", Error,
        "rewrite <slug> maps <commit> to <commit>, but rewrite <slug> maps it to <commit>";
    /// Two fallbacks with different targets cover one declared change.
    OVERLAPPING_FALLBACKS = "RELMAP-RWR002", "overlapping-fallbacks", Error,
        "fallbacks of rewrites <slug> and <slug> both cover change <slug>, but re-point it to <commit> and <commit>";
    /// A replace chain returns to a commit it passed, or is too long.
    REPLACE_CYCLE = "RELMAP-RWR003", "replace-cycle", Error,
        "the replace chain <commit> -> ... -> <commit> loops";
    /// A fallback re-points refs to a commit that does not resolve.
    UNRESOLVED_FALLBACK = "RELMAP-RWR004", "unresolved-fallback-target", Error,
        "rewrite <slug> falls back to <commit>, which does not resolve: <reason>";
    /// A replace pair names a commit no change or release ref writes.
    UNUSED_REPLACEMENT = "RELMAP-RWR005", "unused-replacement", Info,
        "rewrite <slug> replaces <commit>, which no change or release ref names";
    /// A manifest version disagrees with the changelog's latest
    /// release of its line.
    VERSION_DRIFT = "RELMAP-VER001", "version-drift", Error,
        "version file <path> of line <line> says <version>, but the changelog's latest release of that line is <version>";
    /// A version file cannot be read for its version.
    UNREADABLE_VERSION_FILE = "RELMAP-VER002", "unreadable-version-file", Error,
        "version file <path> of line <line> cannot be read for its version: <reason>";
    /// A `Cargo.lock` locks a package a version file governs at another
    /// version than its manifest gives it.
    LOCK_VERSION_DRIFT = "RELMAP-VER003", "lock-version-drift", Error,
        "lockfile <path> locks package <name> at <version>, but its manifest gives it <version>";
    /// A version file cannot be written: its format, or the file.
    UNWRITABLE_VERSION_FILE = "RELMAP-VER004", "unwritable-version-file", Error,
        "version file <path> of line <line> cannot be written: <reason>";
    /// A per-version file differs from what the changelog derives.
    STALE_RELEASE_FILE = "RELMAP-GEN001", "stale-release-file", Error,
        "version file <path> differs from what the changelog derives; run relmap map";
    /// A per-version file the changelog derives is not written.
    MISSING_RELEASE_FILE = "RELMAP-GEN002", "missing-release-file", Error,
        "version file <path> is derived but not written; run relmap map";
    /// A per-version file is written that no release derives.
    ORPHANED_RELEASE_FILE = "RELMAP-GEN003", "orphaned-release-file", Error,
        "version file <path> is written but no release derives it; run relmap map";
    /// A sealed release no longer derives one of its written files,
    /// which is never deleted.
    SEALED_RELEASE_FILE_ORPHANED = "RELMAP-GEN004", "sealed-release-file-orphaned", Error,
        "version file <path> names sealed release <path>, which no longer derives it; a sealed release's version files are never deleted";
    /// The written per-version files cannot be read.
    UNREADABLE_RELEASE_FILE = "RELMAP-GEN005", "unreadable-release-file", Error,
        "<path>: <reason>";
    /// A release's per-version records cannot be derived.
    UNDERIVABLE_RELEASE = "RELMAP-GEN006", "underivable-release", Error,
        "release <path> derives no version files: <reason>";
    /// The committed markdown changelog differs from what the changelog
    /// renders.
    STALE_MARKDOWN_CHANGELOG = "RELMAP-GEN007", "stale-markdown-changelog", Error,
        "markdown changelog <path> differs from what the changelog renders; run relmap map";
    /// The configured markdown changelog is not written.
    MISSING_MARKDOWN_CHANGELOG = "RELMAP-GEN008", "missing-markdown-changelog", Error,
        "markdown changelog <path> is configured but not written; run relmap map";
    /// The configured markdown changelog path leaves the repository.
    MARKDOWN_PATH_OUTSIDE_ROOT = "RELMAP-GEN009", "markdown-path-outside-root", Error,
        "markdown changelog path <path> is not a relative path inside the repository";
    /// A sealed release's records no longer hash to what its version
    /// file froze: a sealed record was edited.
    SEALED_RECORD_EDITED = "RELMAP-GEN010", "sealed-record-edited", Error,
        "version file <path> of sealed release <path> froze <digest>, and its records now hash to <digest>: a sealed release's records are never edited, and the file is not rewritten";
    /// A sealed release's version file fails its evidence digest.
    VERSION_FILE_EDITED = "RELMAP-GEN011", "version-file-edited", Error,
        "version file <path> of sealed release <path> fails its evidence digest: its frozen fields were edited, and the file is not rewritten";
    /// A committed lock cannot be used as it stands and must be
    /// re-created from its sources.
    LOCK_RECREATE = "RELMAP-LOCK001", "lock-needs-recreating", Error,
        "lock <path> must be re-created (<reason>); run relmap lock regenerate <target>";
    /// A month lock would be written where a year lock already covers
    /// its year: one lock per path.
    LOCK_UNDER_YEAR = "RELMAP-LOCK002", "lock-under-year-lock", Error,
        "lock <target> is not written: year lock <path> already covers <family>/<year>; regenerate <family>/<year> instead";
    /// The map declares no area, so there is nowhere to look.
    NO_AREAS = "RELMAP-AREA001", "no-areas", Error,
        "the map declares no area, so no file is read; add area lines to a map document (relmap map suggest drafts them)";
    /// An area pattern matches no file or directory.
    AREA_MATCHES_NOTHING = "RELMAP-AREA002", "area-matches-nothing", Warning,
        "area \"<pattern>\" matches no file or directory";
    /// An area or include value is no path pattern.
    INVALID_AREA = "RELMAP-AREA003", "invalid-area-pattern", Error,
        "area \"<pattern>\" is no area pattern; write a path from the root, where * matches within one segment";
    /// A committed map document includes an ignored path.
    INCLUDE_OUTSIDE_LOCAL = "RELMAP-AREA004", "include-outside-local", Error,
        "include is read only from a document under map.local/; a committed map cannot include an ignored path";
    /// A marker or a classified file lies outside every area.
    OUTSIDE_AREAS = "RELMAP-AREA005", "outside-areas", Error,
        "<path> lies outside every area: <what>; add area \"<pattern>\"";
    /// A tool's prune value is no directory name.
    PRUNE_NOT_A_NAME = "RELMAP-AREA006", "prune-not-a-name", Error,
        "prune \"<value>\" is no directory name; prune matches one name at any depth";
    /// A regular expression a declaration writes does not compile.
    INVALID_REGEX = "RELMAP-RUN001", "invalid-regex", Error,
        "<where> is no regular expression: <reason>";
    /// A regular expression lacks a named group its place requires, or
    /// names a group that place does not read.
    REGEX_GROUPS = "RELMAP-RUN002", "regex-groups", Error,
        "<where>: <what>";
    /// A placeholder names nothing its place can expand.
    UNKNOWN_PLACEHOLDER = "RELMAP-RUN003", "unknown-placeholder", Error,
        "<where> uses {<placeholder>}, which <reason>";
    /// A `when` or `unless` names no condition.
    UNKNOWN_CONDITION = "RELMAP-RUN004", "unknown-condition", Error,
        "args <name> of <action> tests \"<condition>\", which is no condition";
    /// Two actions in effect that serve one concern claim one file, and
    /// neither the map's choice nor a library's preference decides
    /// between them.
    CHOICE_CONFLICT = "RELMAP-RUN005", "choice-conflict", Error,
        "two tools claim <path> for <concern>; signals: <signals>; add `choose <concern> <action> { classes <class> }`";
    /// A tool and an action of one namespace share a name.
    TOOL_ACTION_NAME = "RELMAP-RUN006", "tool-action-same-name", Error,
        "<name> names both a tool and an action; a configure could not tell them apart, so rename one";
    /// A configure names no library, action or tool in effect.
    UNKNOWN_CONFIGURE_TARGET = "RELMAP-RUN007", "unknown-configure-target", Error,
        "configure <target> names no action, tool, owned file or library the map imports";
    /// A configure writes a field its target does not have.
    CONFIGURE_FIELD = "RELMAP-RUN008", "configure-field", Error,
        "configure <target> writes <field>, which <reason>";
    /// An action's forms do not fit its kind.
    ACTION_FORMS = "RELMAP-RUN009", "action-forms", Error,
        "action <action> <reason>";
    /// A configure's layer is missing where a library writes it, or
    /// written where the document decides it.
    CONFIGURE_LAYER = "RELMAP-RUN010", "configure-layer", Error,
        "configure <target> <reason>";
    /// A pin is neither a version nor a way to read one.
    INVALID_PIN = "RELMAP-RUN011", "invalid-pin", Error,
        "pin of <tool> <reason>";
    /// A parser writes a node its format does not read, or the wrong
    /// number of values.
    PARSER_SHAPE = "RELMAP-RUN012", "parser-shape", Error,
        "parser <parser> <reason>";
    /// An action's group names neither `config` nor a kind that fits
    /// what the action runs on.
    UNKNOWN_GROUP = "RELMAP-RUN013", "unknown-group", Error,
        "action <action> groups by <group>, which <reason>";
    /// A repository is named like a library it imports.
    NAMESPACE_COLLISION = "RELMAP-RUN014", "namespace-collision", Error,
        "the repository is named <name>, as a library it imports; their declarations would share one namespace";
    /// A node that stands once per namespace is written again.
    REPEATED_RUN_NODE = "RELMAP-RUN015", "repeated-run-node", Error,
        "<node> is declared more than once<where>";
    /// A requirement compares its value with nothing.
    EMPTY_REQUIREMENT = "RELMAP-RUN016", "empty-requirement", Error,
        "require \"<value>\" of <owner> states no at-least, at-most or equals";
    /// A configure's needs name no action, or no tool, in effect.
    UNKNOWN_NEED = "RELMAP-RUN017", "unknown-need", Error,
        "configure <target> needs <name>, which is no <kind> the map imports";
    /// A provider writes what its method does not read.
    PROVIDER_SHAPE = "RELMAP-RUN018", "provider-shape", Error,
        "provide <method> of <tool> <reason>";
    /// A recipe that names a template gives it an argument it does not
    /// declare, or leaves out one without a default.
    TEMPLATE_ARGS = "RELMAP-RUN020", "template-args", Error,
        "<provider> <reason>";
    /// A tool's versions, default version or pin cannot be resolved as
    /// written.
    VERSIONS_SHAPE = "RELMAP-RUN021", "versions-shape", Error,
        "<tool> <reason>";
    /// An action other than a run action is declared interactive.
    INTERACTIVE_KIND = "RELMAP-RUN022", "interactive-kind", Error,
        "<action> is interactive, which only an action of kind run can be";
    /// A test action's parsers cannot read a test verdict, so a run of
    /// it could never say what it executed.
    TEST_WITHOUT_VERDICTS = "RELMAP-RUN023", "test-without-verdicts", Error,
        "test action <action> reads its output only with <parsers>, which read no test verdict";
    /// A recipe's `inputs` glob selects no file of the repository, so
    /// the store entry it keys would not change when what it builds from
    /// does.
    RECIPE_INPUTS_EMPTY = "RELMAP-RUN024", "recipe-inputs-empty", Error,
        "provide recipe of <tool> keys its entry by inputs \"<glob>\", which selects no file of the repository";
    /// An action on files or directories whose form hands its tool none
    /// of them, so every run covers its whole group.
    MEMBERS_NOT_HANDED = "RELMAP-RUN025", "members-not-handed", Warning,
        "the <form> form of <action> hands its tool none of the files it selects: it runs over its whole group, and a narrower request is widened";
    /// An action declares an option twice, or `filter` as a switch.
    OPTION_SHAPE = "RELMAP-RUN026", "option-shape", Error,
        "<action> declares the option <option> <how>";
    /// An `accept` of an action's findings lacks its file, its digest
    /// or its reason, or names no file of the repository.
    FINDING_ACCEPT_SHAPE = "RELMAP-RUN027", "finding-accept-shape", Error,
        "accept <file> of <action> <reason>";
    // ---- tool choice: RUN040-RUN049 ----
    /// A `choose` names an action the map does not have in effect, or a
    /// concern no action in effect serves.
    CHOOSE_UNKNOWN = "RELMAP-RUN040", "choose-unknown", Error,
        "choose <concern> names <name>, which <reason>";
    /// A configuration a claim reads cannot be read, so its action
    /// claims every file it selects there.
    CLAIM_UNREADABLE = "RELMAP-RUN041", "claim-config-unreadable", Info,
        "<action> reads <config>, which relmap cannot read (<reason>): it claims every file it selects there; add `choose <concern> <action> { classes … }` where another tool should serve them";
    /// A class an action of a concern selects of which no action in
    /// effect claims a file for that concern.
    CONCERN_UNOWNED = "RELMAP-RUN042", "concern-class-unowned", Info,
        "no action claims <class> files for <concern>: <actions> select(s) them and their claims leave every one out";
    /// A claim lacks what its form reads, or writes what it does not.
    CLAIM_SHAPE = "RELMAP-RUN043", "claim-shape", Error,
        "claim <form> of <action> <reason>";
    /// What a tool lists with its claim probe differs from what its
    /// declared claims keep.
    CLAIM_PROBE_DIFFERS = "RELMAP-RUN044", "claim-probe-differs", Warning,
        "<action>: <what>";
    /// An action declares a concern it can never serve a file for.
    CONCERN_SHAPE = "RELMAP-RUN045", "concern-shape", Error,
        "concern <concern> of <action> <reason>";
    /// A carried library, passed to `tools path --library`, declares
    /// what a served tool may not have: a step that runs, a provider
    /// other than a recipe, a download with no trusted digest, or
    /// anything that does work in a run.
    CARRIED_LIBRARY = "RELMAP-RUN046", "carried-library", Error,
        "carried library <library>: <what> <reason>";
    /// `needs` and gates order the tasks of a plan in a circle.
    TASK_CYCLE = "RELMAP-RUN019", "task-cycle", Error,
        "the order of tasks is circular at <task>";
    // ---- credentials ----------------------------------------------------

    /// A declaration would put a secret's value into a command line (a
    /// placeholder or a shell expansion); secrets reach a task through
    /// its environment only.
    SECRET_IN_ARGV = "RELMAP-RUN030", "secret-in-argv", Error,
        "<where> would put the value of <name> into a command line; a secret reaches a task through its environment only";
    /// A secret, a secret source or a binding is written in a shape that
    /// cannot be carried out.
    SECRET_DECLARATION = "RELMAP-RUN031", "secret-declaration", Error,
        "<what> <reason>";
    /// A dotenv file a binding reads lies in the repository and git
    /// does not ignore it: its values would be committed.
    DOTENV_NOT_IGNORED = "RELMAP-RUN032", "dotenv-not-ignored", Error,
        "dotenv \"<path>\" of <name> lies in the repository and git does not ignore it; ignore it or keep it outside the repository";
    /// An action in effect that check or test would run requires a
    /// secret and carries no label, so a plain run needs credentials.
    SECRET_WITHOUT_LABEL = "RELMAP-RUN033", "secret-without-label", Warning,
        "<action> requires <name> and carries no label; give it a label so that only a run that asks for it needs credentials";
    /// `provision #true` on an action that is not an install action with
    /// both a probe (`check`) and an install (`run`) form.
    PROVISION_KIND = "RELMAP-RUN034", "provision-kind", Error,
        "<action> provisions, which only an install action with a check and a run form can";
    /// A requested path leaves the repository.
    PATH_OUTSIDE_REPOSITORY = "RELMAP-REQ001", "path-outside-repository", Error,
        "<path> is outside the repository";
    /// Nothing exists at a requested path.
    PATH_MISSING = "RELMAP-REQ002", "path-missing", Error,
        "<path> does not exist";
    /// A requested path lies in no declared area.
    PATH_OUTSIDE_AREAS = "RELMAP-REQ003", "path-outside-areas", Error,
        "<path> lies outside every declared area";
    /// `--only`, or `run`, names no declared action.
    UNKNOWN_ACTION = "RELMAP-REQ004", "unknown-action", Error,
        "no action is named <name>";
    /// The verb does not run the kind asked for, or the kind of the
    /// action asked for.
    KIND_NOT_RUN = "RELMAP-REQ005", "kind-not-run", Error,
        "<verb> does not run <kind> actions";
    /// The action asked for declares no form the verb runs.
    NO_FORM = "RELMAP-REQ006", "no-form", Error,
        "<action> declares no form <verb> can run";
    /// `run` names a tool that more than one `run` action runs.
    AMBIGUOUS_TOOL = "RELMAP-REQ007", "ambiguous-tool", Error,
        "<tool> is a tool that several actions run (<actions>); name one";
    /// A request names a suite the map does not declare.
    SUITE_UNKNOWN = "RELMAP-REQ008", "suite-unknown", Error,
        "no suite is named <suite>";
    /// A request names a case its suite does not hold.
    CASE_UNKNOWN = "RELMAP-REQ009", "case-unknown", Error,
        "<reference> names no case: <reason>";
    /// A request names a tag no facet declares.
    TAG_UNKNOWN = "RELMAP-REQ010", "tag-unknown", Error,
        "no tag is named <tag>";
    /// A suite that runs whole only with a reason was given no source,
    /// and the filters, if any, leave it a case to run.
    SUITE_NEEDS_SOURCE = "RELMAP-REQ011", "suite-needs-source", Error,
        "<suite> does not run whole without a reason: name paths, --changed or --case, or --suite <suite> --whole \"REASON\"; a filter (--tag, --covers) is no source";
    /// `--suite` names a suite that runs whole only with a reason.
    SUITE_NEEDS_WHOLE_REASON = "RELMAP-REQ012", "suite-needs-whole-reason", Error,
        "--suite <suite> runs every case of it, which the suite allows only with --whole \"REASON\"";
    /// A list of changed paths cannot be read.
    CHANGES_UNREADABLE = "RELMAP-REQ013", "changes-unreadable", Error,
        "<source>: <reason>";
    /// `--exclude` names a case without saying why.
    EXCLUDE_WITHOUT_REASON = "RELMAP-REQ014", "exclude-without-reason", Error,
        "--exclude <value> gives no reason; write it as NS.SUITE::ID=REASON";
    /// `--confirms` names a run that cannot be confirmed.
    CONFIRMS_UNUSABLE = "RELMAP-REQ015", "confirms-unusable", Error,
        "--confirms <run>: <reason>";
    /// `--solo` asks for single cases of an engine that cannot run one.
    SOLO_UNSUPPORTED = "RELMAP-REQ016", "solo-unsupported", Error,
        "--solo runs each case alone, and <suite> selects by <unit>";
    /// A work case has the id of another case of its suite.
    WORK_CASE_COLLIDES = "RELMAP-REQ017", "work-case-collides", Error,
        "<case> at <path> has the id of <other>";
    /// A case filter was given with `--work`.
    WORK_FILTER_UNSUPPORTED = "RELMAP-REQ018", "work-filter-unsupported", Error,
        "<flag> does not go with --work: a work run selects by its directories alone";
    /// `tools path` or `tools exec` names an executable that more than
    /// one tool provides, and they do not come to one version.
    AMBIGUOUS_EXECUTABLE = "RELMAP-REQ019", "ambiguous-executable", Error,
        "<name> is an executable several tools provide, not all at one version (<tools and versions>); name one as NS.TOOL";
    /// `--work` is given nothing to run.
    WORK_NEEDS_ARGUMENT = "RELMAP-REQ030", "work-needs-argument", Error,
        "--work takes an absolute path to a directory of work tests, or a work reference; relmap has no place to default to";
    /// The resolver refused a work reference.
    WORK_UNRESOLVED = "RELMAP-REQ031", "work-unresolved", Error,
        "<tool> did not resolve <references>: <diagnostic>";
    /// A work reference is given and no resolver is declared.
    WORK_RESOLVER_UNDECLARED = "RELMAP-REQ032", "work-resolver-undeclared", Error,
        "<references>: not an absolute path, so a work reference, and the map declares no resolver for one: write work { resolve tool=NS.TOOL { run … \"{ref}\" } }, or give --work an absolute path";
    /// An absolute path given to `--work` is no existing directory.
    WORK_DIR_MISSING = "RELMAP-REQ033", "work-dir-missing", Error,
        "<path> is not an existing directory";
    /// `--work` is given together with paths.
    WORK_TAKES_NO_PATH = "RELMAP-REQ034", "work-takes-no-path", Error,
        "--work runs what its own arguments name; it takes no PATH (<paths>)";
    /// A deploy action is named outside `relmap deploy`.
    DEPLOY_ACTION_NAMED = "RELMAP-REQ035", "deploy-action-named", Error,
        "<action> is a deploy action: only relmap deploy runs it";
    /// An option of the request (`--option`, `--filter`) that no action
    /// of the request takes.
    OPTION_NOT_TAKEN = "RELMAP-REQ036", "option-not-taken", Error,
        "no action this request plans takes the option <option>";
    /// An option given without the value an action takes it with, or
    /// with one where an action takes it as a switch.
    OPTION_VALUE = "RELMAP-REQ037", "option-value", Error,
        "<action> takes the option <option> <how>";
    /// A scoped action is asked for on a request that names no path.
    UNSCOPED = "RELMAP-REQ038", "unscoped", Error,
        "<action> runs only on a request that names its paths (scoped)";
    /// A run verb is asked to run another platform's actions.
    PLATFORM_NOT_HOST = "RELMAP-REQ039", "platform-not-host", Error,
        "--platform <platform> runs the actions bound to <platform>, and this host is <host>; relmap plan plans for another platform";
    /// `tools path --library` or `--builtin` names a tool of a namespace
    /// no library passed declares, and of which, with `--builtin`,
    /// relmap has no built-in library.
    NAMESPACE_UNDECLARED = "RELMAP-REQ040", "namespace-undeclared", Error,
        "<request>: no carried library passed declares the namespace <namespace>";
    /// `tools path --library` or `--builtin` names a tool its
    /// namespace's library does not declare.
    TOOL_UNDECLARED = "RELMAP-REQ041", "tool-undeclared", Error,
        "<request>: the <carried|built-in> library <namespace> declares no tool <tool>";
    /// A request to serve tools is malformed: a request that is no
    /// `NS.TOOL[@RANGE][:EXE]`, an empty range, a moving name or no
    /// range of versions after `@`, no request, two libraries of one
    /// namespace, or flags that do not go together.
    MALFORMED_REQUEST = "RELMAP-REQ042", "malformed-request", Error,
        "<request>: <reason>";
    /// A library passed to serve tools from cannot be used: it does not
    /// read, does not read as a carried library, declares no tool or
    /// tools of several namespaces.
    LIBRARY_UNUSABLE = "RELMAP-REQ043", "library-unusable", Error,
        "--library <library>: <reason>";
    /// `--with` names a label no action and no suite of the map
    /// carries.
    UNKNOWN_LABEL = "RELMAP-REQ044", "unknown-label", Error,
        "no action or suite carries the label <label>; <known>";
    /// A tool ended with an exit code its action lists neither as ok
    /// nor as findings.
    UNEXPECTED_EXIT = "RELMAP-EXE001", "unexpected-exit", Error,
        "<task>: <detail>";
    /// A tool's exit says findings and its parsers read none.
    NONZERO_NO_FINDINGS = "RELMAP-EXE002", "nonzero-no-findings", Error,
        "<task>: <detail>";
    /// A tool printed what its declared parser cannot read.
    UNPARSEABLE_OUTPUT = "RELMAP-EXE003", "unparseable-output", Error,
        "<task>: <detail>";
    /// A test action ran no test.
    VACUOUS = "RELMAP-EXE004", "vacuous", Error,
        "<task>: <detail>";
    /// A parser read another number of verdicts than the tool says it
    /// ran.
    TEST_COUNT_MISMATCH = "RELMAP-EXE005", "test-count-mismatch", Error,
        "<task>: <detail>";
    /// A tool reported it could not analyse what it was given.
    INCOMPLETE = "RELMAP-EXE006", "incomplete", Error,
        "<task>: <detail>";
    /// A task was killed at its time limit.
    TIMEOUT = "RELMAP-EXE007", "timeout", Error,
        "<task>: <detail>";
    /// A tool was ended by a signal.
    KILLED = "RELMAP-EXE008", "killed", Error,
        "<task>: <detail>";
    /// A task's program could not be started.
    SPAWN_FAILED = "RELMAP-EXE009", "spawn-failed", Error,
        "<task>: <detail>";
    /// A tool run wider than the request failed, and nothing it found
    /// lies inside the request.
    OUTSIDE_REQUEST = "RELMAP-EXE010", "outside-request", Error,
        "<task>: <detail>";
    /// A fixer wrote outside what it was given.
    FIX_ESCAPE = "RELMAP-EXE011", "fix-escape", Error,
        "<task>: <detail>";
    /// A generator wrote outside its declared outputs.
    GENERATE_ESCAPE = "RELMAP-EXE012", "generate-escape", Error,
        "<task>: <detail>";
    /// A writing form ended in failure.
    WRITER_FAILED = "RELMAP-EXE013", "writer-failed", Error,
        "<task>: <detail>";
    /// A fixer broke a member that had passed its gate; the member was
    /// put back.
    FIX_REVERTED = "RELMAP-EXE014", "fix-reverted", Error,
        "<task>: <detail>";
    /// An `outcome error` rule of the form matched.
    OUTCOME_ERROR = "RELMAP-EXE015", "outcome-error", Error,
        "<task>: <detail>";
    /// A parser cannot be used as declared, or its adapter wrote
    /// nothing.
    PARSER_INVALID = "RELMAP-EXE016", "parser-invalid", Error,
        "<task>: <detail>";
    /// An argument names a value nothing provides for the task.
    UNRESOLVED_PLACEHOLDER = "RELMAP-EXE017", "unresolved-placeholder", Error,
        "<task>: <detail>";
    /// The run was interrupted.
    INTERRUPTED = "RELMAP-EXE018", "interrupted", Error,
        "<task>: <detail>";
    /// The verb planned no task.
    NO_TASKS = "RELMAP-EXE019", "no-tasks", Error,
        "<verb> planned no task<why>";
    /// An action a task needs failed, was skipped or could not be
    /// verified.
    PREREQUISITE_FAILED = "RELMAP-EXE020", "prerequisite-failed", Error,
        "<task>: <detail>";
    /// What a task needs is not installed.
    NEEDS_INSTALL = "RELMAP-EXE021", "needs-install", Error,
        "<task>: <detail>";
    /// A requested path exists and no action selects it.
    NO_TARGETS = "RELMAP-EXE022", "no-targets", Error,
        "no action selects <path>";
    /// A task needs the network and the run is offline.
    NETWORK_DENIED = "RELMAP-EXE023", "network-denied", Error,
        "<task>: <detail>";
    /// An interactive action was asked for where it cannot have the
    /// terminal.
    NEEDS_TERMINAL = "RELMAP-EXE024", "needs-terminal", Error,
        "<action> is interactive: <why>";
    /// A task's output is not all there: longer than relmap reads, or a
    /// stream whose spill file could not be written.
    OUTPUT_TRUNCATED = "RELMAP-EXE025", "output-truncated", Error,
        "<task>: <detail>";
    /// A file of a `check` request no action in effect selects, or one
    /// an action selects but holds under no target of its kind, under
    /// the map's `unchecked withhold` policy.
    UNCHECKED = "RELMAP-EXE026", "unchecked", Error,
        "<path> <why nothing checked it>; the map's policy (unchecked withhold) withholds the verdict";
    /// What an action found in a file is accepted: the file's bytes are
    /// the ones the acceptance names. Said on every run.
    FINDING_ACCEPTED = "RELMAP-EXE027", "finding-accepted", Info,
        "<task>: accept <path> (<rules>): <reason>";
    /// An acceptance of what an action finds in a file names a digest
    /// the file's bytes no longer have: the finding is reported again.
    FINDING_ACCEPT_STALE = "RELMAP-EXE028", "finding-accept-stale", Error,
        "<task>: accept <path> is stale: it accepts sha256 <expected>, and the file's is <actual>";
    /// An acceptance of what an action finds in a file accepts nothing:
    /// the action checked the file and found nothing there.
    FINDING_ACCEPT_UNUSED = "RELMAP-EXE029", "finding-accept-unused", Warning,
        "<task>: accept <path> accepts nothing: <why>";
    /// A secret a task requires is yielded by no source, and its tool
    /// keeps no login.
    CREDENTIALS_MISSING = "RELMAP-EXE030", "credentials-missing", Error,
        "<task>: <name>: tried <sources>; <hint>";
    /// A secret source's release did not succeed: what it minted may
    /// still be valid.
    SECRET_RELEASE_FAILED = "RELMAP-EXE031", "secret-release-failed", Warning,
        "<source>: the release of what it yielded for <name> failed: <reason>";
    /// The resolver says the store of a work reference is not on this
    /// device.
    WORK_UNAVAILABLE = "RELMAP-EXE080", "work-unavailable", Error,
        "<reference> is not available here: <reason>";
    /// The resolver's answer is not one relmap reads.
    WORK_RESOLVE_PROTOCOL = "RELMAP-EXE081", "work-resolve-protocol", Error,
        "<tool> answered what relmap does not read: <reason>";
    /// A file of a work-test directory of the run was run by nothing.
    WORK_SKIPPED = "RELMAP-EXE082", "work-skipped", Error,
        "<path>: <reason>";
    /// No provider has a tool.
    TOOL_MISSING = "RELMAP-TOOL001", "tool-missing", Error,
        "<task>: <detail>";
    /// A tool exists at a version its pin does not allow.
    TOOL_PIN_MISMATCH = "RELMAP-TOOL002", "tool-pin-mismatch", Error,
        "<task>: <detail>";
    /// A `require` of a tool or of an action is unmet.
    TOOL_UNUSABLE = "RELMAP-TOOL003", "tool-unusable", Error,
        "<task>: <detail>";
    /// Getting a tool needs the network, and the run is offline.
    TOOL_OFFLINE_REFUSED = "RELMAP-TOOL004", "tool-offline-refused", Error,
        "<task>: <detail>";
    /// A tool resolves to something other than the local lock records,
    /// and the lock is frozen.
    TOOL_LOCK_MISMATCH = "RELMAP-TOOL005", "tool-lock-mismatch", Error,
        "<task>: <detail>";
    /// A fetched file does not have the digest expected of it.
    TOOL_CHECKSUM_MISMATCH = "RELMAP-TOOL006", "tool-checksum-mismatch", Error,
        "<task>: <detail>";
    /// A store entry failed its integrity check again after a rebuild.
    TOOL_STORE_CORRUPT = "RELMAP-TOOL007", "tool-store-corrupt", Error,
        "<task>: <detail>";
    /// A recipe step failed, or what it built does not run.
    TOOL_INSTALL_FAILED = "RELMAP-TOOL008", "tool-install-failed", Error,
        "<task>: <detail>";
    /// A tool's declaration cannot be carried out as written.
    TOOL_DECLARATION = "RELMAP-TOOL009", "tool-declaration", Error,
        "<task>: <detail>";
    /// The tool store cannot be opened or kept.
    STORE_UNAVAILABLE = "RELMAP-TOOL010", "store-unavailable", Error,
        "the tool store cannot be used: <reason>";
    /// The local tool lock does not read.
    TOOL_LOCK_UNREADABLE = "RELMAP-TOOL011", "tool-lock-unreadable", Error,
        "<path> does not read as a tool lock: <reason>";
    /// The local tool lock cannot be written.
    TOOL_LOCK_UNWRITABLE = "RELMAP-TOOL012", "tool-lock-unwritable", Warning,
        "the local tool lock was not written: <reason>";
    /// Tools need each other in a circle.
    TOOL_CYCLE = "RELMAP-TOOL013", "tool-cycle", Error,
        "tools depend on each other: <chain>";
    /// Installing a tool needs its licence accepted, and the map does
    /// not accept it.
    TOOL_LICENCE_REFUSED = "RELMAP-TOOL014", "tool-licence-refused", Error,
        "<task>: <detail>";
    /// A fetched file's signature does not verify.
    TOOL_SIGNATURE_INVALID = "RELMAP-TOOL015", "tool-signature-invalid", Error,
        "<task>: <detail>";
    /// The program that checks a declared signature is not on PATH.
    TOOL_VERIFIER_MISSING = "RELMAP-TOOL016", "tool-verifier-missing", Error,
        "<task>: <detail>";
    /// No version the tool lists satisfies its pin, or its versions
    /// cannot be listed.
    TOOL_NO_VERSION = "RELMAP-TOOL017", "tool-no-version", Error,
        "<task>: <detail>";
    /// A pin source the repository declares yields no value, and the
    /// repository gives no default version to fall back to.
    TOOL_PIN_UNRESOLVED = "RELMAP-TOOL018", "tool-pin-unresolved", Error,
        "<task>: <detail>";
    /// A recipe's build read repository files its inputs do not select;
    /// the entry is not completed.
    TOOL_INPUT_UNDECLARED = "RELMAP-TOOL019", "tool-input-undeclared", Error,
        "<task>: <detail>";
    /// The build action a tool's `provide build` names did not build
    /// its executable; no earlier build stands in.
    TOOL_BUILD_FAILED = "RELMAP-TOOL020", "tool-build-failed", Error,
        "<task>: <detail>";
    /// A download to be served has no digest that is pinned, published
    /// by its upstream or signed: it would be trusted on first use, and
    /// nothing is fetched.
    TOOL_DIGEST_UNTRUSTED = "RELMAP-TOOL021", "tool-digest-untrusted", Error,
        "<tool>: <detail>";
    /// A recipe's `inputs unit=` names no unit of the map.
    RECIPE_INPUT_UNIT = "RELMAP-RUN028", "recipe-input-unit", Error,
        "provide recipe of <tool> takes the inputs of unit <unit>, which <reason>";
    // ---- work tests (RELMAP-WORK003…; 001 and 002 were the checks of a
    // declared work root and are not reused) ----
    /// A work file mirrors a directory the repository does not have.
    WORK_MIRROR_MISSING = "RELMAP-WORK003", "work-mirror-missing", Error,
        "<path> mirrors <mirror>, whose directory <dir> does not exist in the repository";
    /// A placement would shadow a file that exists.
    WORK_PLACED_EXISTS = "RELMAP-WORK004", "work-placed-exists", Error,
        "<task>: <detail>";
    /// A work test does not compile.
    WORK_NOT_COMPILED = "RELMAP-WORK005", "work-not-compiled", Error,
        "<task>: <detail>";
    /// A work test could not be placed: the work copy, a rendered file
    /// or an edit failed.
    WORK_PLACEMENT_FAILED = "RELMAP-WORK006", "work-placement-failed", Error,
        "<task>: <detail>";
    /// A work block or a repository's `work` node cannot be carried out
    /// as written.
    WORK_DECLARATION = "RELMAP-WORK007", "work-declaration", Error,
        "<what>: <reason>";
    /// A work-test directory is the repository root or holds it.
    WORK_DIR_ESCAPES = "RELMAP-WORK008", "work-dir-escapes", Error,
        "<dir> is the repository root or a directory above it; a work-test directory holds work tests only";
    /// A work-test directory inside the repository is not ignored by
    /// git.
    WORK_DIR_NOT_IGNORED = "RELMAP-WORK009", "work-dir-not-ignored", Error,
        "the work-test directory <dir> lies in the repository and git does not ignore it; ignore it, or keep it outside the repository";
    /// git tracks, or has staged, a file of a work-test directory.
    WORK_DIR_TRACKED = "RELMAP-WORK010", "work-dir-tracked", Error,
        "<path> lies in the work-test directory <dir> and git has it; work files are never committed: git rm --cached <path>";
    /// Two work files of one run mirror one repository path.
    WORK_MIRROR_COLLIDES = "RELMAP-WORK011", "work-mirror-collides", Error,
        "<first> and <second> both mirror <mirror>; within a run a mirrored path belongs to one work file";

    // ---- owned files ------------------------------------------------------
    /// An owned file in effect holds other values (or bytes) than the
    /// map renders.
    FILE_STALE = "RELMAP-FILE001", "owned-file-stale", Error,
        "<path> is not what the map declares";
    /// An owned file in effect does not exist.
    FILE_MISSING = "RELMAP-FILE002", "owned-file-missing", Error,
        "<path> is missing";
    /// An operation does not apply: a pointer crosses a value that is
    /// not an object, an array operation meets another kind of value,
    /// or the operation does not fit the file's format.
    FILE_OPERATION = "RELMAP-FILE003", "file-operation", Error,
        "<operation> of <file>: <reason>";
    /// A file in effect for the first time exists and differs: relmap
    /// leaves it alone until the map adopts it, disables it, or the
    /// write is forced.
    FILE_TAKE_OVER = "RELMAP-FILE004", "file-take-over", Error,
        "<path> holds content the map does not declare: adopt it (relmap files adopt <path>), disable <file>, or pass --force";
    /// A file written per unit or workspace whose unit no longer exists.
    FILE_ORPHAN = "RELMAP-FILE005", "file-orphan", Warning,
        "<path> is <file> of <root>, which is no longer a unit of its kinds; relmap files --prune removes it";
    /// A file's content, a merge fragment, or the file on disk does not
    /// read in its format.
    FILE_UNREADABLE = "RELMAP-FILE006", "file-unreadable", Error,
        "<what> does not read as <format>: <reason>";
    /// A placeholder names nothing its file expands.
    FILE_PLACEHOLDER = "RELMAP-FILE007", "file-placeholder", Error,
        "<file> uses {<placeholder>}, which names nothing: <reason>";
    /// A file's `when` is no condition.
    FILE_CONDITION = "RELMAP-FILE008", "file-condition", Error,
        "<file> tests \"<condition>\": <reason>";
    /// `for`, `adopt` or a command line names no file, tool or action
    /// the map imports.
    FILE_UNKNOWN_NAME = "RELMAP-FILE009", "file-unknown-name", Error,
        "<name> names no <what> the map imports";
    /// Two path alternatives of one file exist together.
    FILE_ALTERNATIVES = "RELMAP-FILE013", "file-alternatives", Error,
        "<path> and <path> both exist; the tool reads only one of them, so remove the other";
    /// `map.local/` changes a committed file.
    FILE_LOCAL_COMMITTED = "RELMAP-FILE014", "file-local-committed", Error,
        "configure <file> in map.local/ changes a committed file, which must render the same on every machine";
    /// `{tool.NS.T.version}` names a tool without one exact committed
    /// pin.
    FILE_TOOL_VERSION = "RELMAP-FILE015", "file-tool-version", Error,
        "<file> uses {tool.<tool>.version}: <reason>";
    /// relmap would write a file git shows modified and unstaged.
    FILE_UNSTAGED = "RELMAP-FILE018", "file-unstaged", Error,
        "<path> has changes git has not staged; relmap writes it only with --force";

    // ---- the git files (RELMAP-FILE010…012, 016, 017, 019, 022, 023) --------
    /// The tracked set names a path relmap keeps for this machine:
    /// `map.local/`.
    FILE_LOCAL_TRACKED = "RELMAP-FILE010", "file-local-tracked", Error,
        "<path> lies in <kept>/, which relmap keeps for this machine and the generated .gitignore always ignores; it cannot be tracked";
    /// git tracks a file the generated `.gitignore` would ignore.
    FILE_TRACKED_IGNORED = "RELMAP-FILE011", "file-tracked-ignored", Error,
        "git tracks <path>, which the generated .gitignore ignores (<line>); track it, or stop committing it (git rm --cached <path>)";
    /// A map `ignore` hides a whole area.
    FILE_IGNORE_AREA = "RELMAP-FILE012", "file-ignore-area", Error,
        "ignore \"<pattern>\" hides the whole area <area>; drop the area, or ignore what in it is not committed";
    /// A condition of a git declaration reads the classified tree.
    FILE_CONDITION_TREE = "RELMAP-FILE016", "file-condition-tree", Error,
        "a git declaration tests \"<condition>\": <reason>";
    /// A class sets an attribute `.gitattributes` cannot carry for it.
    FILE_CLASS_ATTRIBUTE = "RELMAP-FILE017", "file-class-attribute", Error,
        "class <class> sets <attribute>, which <reason>";
    /// A tracked file holds CRLF line endings in the index under a rule
    /// that normalises them.
    FILE_CRLF_INDEX = "RELMAP-FILE019", "file-crlf-index", Warning,
        "<path> holds CRLF line endings in the index, which the generated .gitattributes normalises: git add --renormalize would rewrite it";
    /// An `lfs` rule's `over` is no size.
    FILE_LFS_SIZE = "RELMAP-FILE022", "file-lfs-size", Error,
        "lfs over=\"<size>\" is no size: write bytes, or a whole number with k, M or G (1024, 1024², 1024³ bytes)";
    /// The index holds a file an `lfs` rule sends through git-lfs as a
    /// plain blob, not as a git-lfs pointer.
    FILE_LFS_BLOB = "RELMAP-FILE023", "file-lfs-blob", Error,
        "git has <path> as a plain blob, and an lfs rule sends it through git-lfs: write .gitattributes (relmap files), then git add --renormalize <path>";

    /// An owned file's path is not a regular file (a link, a device, a
    /// pipe), or a directory on its way is a link: relmap writes,
    /// replaces and removes only regular files in the repository.
    FILE_NOT_REGULAR = "RELMAP-FILE020", "file-not-regular", Error,
        "<path> cannot be written: <reason>";
    /// A `unit` block of a configure names no unit or workspace the file
    /// is written for, or configures a file written once.
    FILE_UNIT = "RELMAP-FILE021", "file-unit", Error,
        "configure <file> unit \"<root>\": <reason>";

    // ---- the commit policy (RELMAP-COMMIT0xx) ------------------------------
    /// A commit subject breaks the declared style, types, scopes or
    /// forms, or is empty or ends in whitespace.
    COMMIT_STYLE = "RELMAP-COMMIT001", "commit-style", Error,
        "<commit>: the subject <reason>";
    /// A commit subject is longer than `max-subject`.
    COMMIT_SUBJECT_LENGTH = "RELMAP-COMMIT002", "commit-subject-length", Error,
        "<commit>: the subject is <length> characters long; the policy allows <max>";
    /// A commit message has a body the policy forbids.
    COMMIT_BODY = "RELMAP-COMMIT003", "commit-body", Error,
        "<commit>: the message has a body; the policy allows the subject alone";
    /// A commit message ends in trailers the policy forbids.
    COMMIT_TRAILERS = "RELMAP-COMMIT004", "commit-trailers", Error,
        "<commit>: the message ends in trailers (<trailers>); the policy allows none";
    /// The commit is, or would be, authored as an identity a list of
    /// authors in effect does not name.
    COMMIT_AUTHOR = "RELMAP-COMMIT005", "commit-author", Error,
        "<commit> authored as <identity>, which the <layer> commits block does not name (<expected>)";
    /// A `commits` block declares what belongs to another layer (the
    /// rules under `map.local/`), several committed blocks, or rules
    /// that cannot hold together or do not read.
    COMMIT_DECLARATION = "RELMAP-COMMIT006", "commit-declaration", Error,
        "<what>: <reason>";
    /// A commit subject holds an uppercase character.
    COMMIT_CASE = "RELMAP-COMMIT007", "commit-case", Error,
        "<commit>: the subject is not lowercase";
    /// A commit subject ends in a period.
    COMMIT_PERIOD = "RELMAP-COMMIT008", "commit-period", Error,
        "<commit>: the subject ends in a period";
    /// The declared floor of the commit policy names no commit of the
    /// repository, or one HEAD does not descend from.
    COMMIT_FLOOR = "RELMAP-COMMIT009", "commit-floor", Error,
        "the floor <floor> <reason>";
    /// A commit message lacks a trailer the policy requires, or holds
    /// one it forbids, or one whose value is none the map names.
    COMMIT_TRAILER = "RELMAP-COMMIT010", "commit-trailer", Error,
        "<commit>: the message <reason>";
    /// The commit is, or would be, committed as an identity a list of
    /// committers in effect does not name.
    COMMIT_COMMITTER = "RELMAP-COMMIT011", "commit-committer", Error,
        "<commit> committed as <identity>, which the <layer> commits block does not name (<expected>)";
    /// A commit message is not UTF-8, or holds a carriage return that
    /// ends no line.
    COMMIT_TEXT = "RELMAP-COMMIT012", "commit-text", Error,
        "<commit>: the message <reason>";
    /// The bound of an identity list's entry (`until`) names no commit
    /// of the repository, or one HEAD does not descend from.
    COMMIT_BOUND = "RELMAP-COMMIT013", "commit-bound", Error,
        "the bound <sha> of <identity> <reason>";

    // ---- discovery of a suite's cases (RELMAP-EXE040…050) ------------------
    /// A discovery could not be carried out: its command did not exit
    /// 0, could not be started or ran out of time, or a file an
    /// enumerator reads cannot be read.
    DISCOVERY_FAILED = "RELMAP-EXE040", "discovery-failed", Error,
        "discovery of <suite>: <reason>";
    /// A suite holds no case: an empty suite proves nothing.
    DISCOVERY_EMPTY = "RELMAP-EXE041", "discovery-empty", Error,
        "discovery of <suite> found no case";
    /// Two cases of one suite share an id.
    DISCOVERY_DUPLICATE = "RELMAP-EXE042", "discovery-duplicate", Error,
        "discovery of <suite> found the case <case> more than once: <where>";
    /// The static enumerator and the engine list different cases.
    DISCOVERY_DISAGREEMENT = "RELMAP-EXE043", "discovery-disagreement", Error,
        "the cases of <suite> differ between <one> and <other>: <difference>";
    /// What an engine wrote does not follow the case protocol, or a case
    /// id is not one an engine can be handed.
    PROTOCOL_VIOLATION = "RELMAP-EXE044", "protocol-violation", Error,
        "<suite>: <reason>";
    /// A `cases` pattern of a `relate`, a label or an exclusion matches
    /// no case.
    CASES_UNMATCHED = "RELMAP-EXE045", "cases-unmatched", Error,
        "<what> of <suite> names cases \"<pattern>\", which match no case";
    /// A case depends on a path outside what its suite declares it may
    /// depend on.
    DEP_OUTSIDE_SCOPE = "RELMAP-EXE046", "dep-outside-scope", Error,
        "<case> <relation> <path>, which lies outside the scope of <suite>; widen the action's inputs or attach";
    /// A case depends on a path that is not there.
    DEP_DANGLING = "RELMAP-EXE047", "dep-dangling", Error,
        "<case> <relation> <path>, which names nothing in the repository";
    /// A case names a tag, a provider or a state scope nothing declares.
    NAME_UNDECLARED = "RELMAP-EXE048", "name-undeclared", Error,
        "<case> names <kind> <name>, which nothing declares";
    /// A case is defined outside its suite's roots or outside the tree
    /// the map reads.
    CASE_MISPLACED = "RELMAP-EXE049", "case-misplaced", Error,
        "<case> is defined at <path>, which <reason>";
    /// A file that may hold cases could not be loaded.
    DISCOVERY_LOAD = "RELMAP-EXE050", "discovery-load", Error,
        "discovery of <suite>: <path>: <reason>";

    // ---- selection of cases (RELMAP-EXE051…053) ----------------------------
    /// The selection could not decide every candidate case.
    SELECTION_UNRESOLVED = "RELMAP-EXE051", "selection-unresolved", Error,
        "<suite>: <what> is undecided (<why>); <remedy>";
    /// A changed path the request gave reaches no case, lies in no
    /// suite's scope and is declared nowhere.
    SEED_UNATTRIBUTED = "RELMAP-EXE052", "seed-unattributed", Error,
        "<path> changed and nothing says what tests it: no case depends on it, no suite or provider names it, and no `untested` covers it";
    /// A well-formed request whose complete selection holds no case.
    NOTHING_SELECTED = "RELMAP-EXE053", "nothing-selected", Error,
        "the request selects no case";

    // ---- a batch that was not started (RELMAP-EXE054…059) ------------------
    /// A provider a batch requires is not ready.
    PROVIDER_UNAVAILABLE = "RELMAP-EXE054", "provider-unavailable", Error,
        "<task>: provider <provider> is not ready: <reason>";
    /// A provider a batch requires does not exist on this platform, or
    /// a claim cannot be checked here.
    PRECONDITION_UNSUPPORTED = "RELMAP-EXE055", "precondition-unsupported", Error,
        "<task>: <reason>";
    /// A batch claims more memory than the host has available.
    RESOURCE_UNAVAILABLE = "RELMAP-EXE056", "resource-unavailable", Error,
        "<task>: <reason>";
    /// A lock a batch claims is held by another relmap process.
    RESOURCE_BUSY = "RELMAP-EXE057", "resource-busy", Error,
        "<task>: <reason>";
    /// Selected cases whose batch an action-level skip removed.
    BATCH_SKIPPED = "RELMAP-EXE058", "batch-skipped", Error,
        "<suite>: <count> selected case(s) did not run: <reason>";
    /// The split of a suite's cases that its declarations require is one
    /// its engine cannot be handed.
    PARTITION_UNPLANNABLE = "RELMAP-EXE059", "partition-impossible", Error,
        "<suite>: <reason>";

    // ---- a batch that ran (RELMAP-EXE060…071) ------------------------------
    /// The engine refused the cases it was handed.
    SELECTION_REJECTED = "RELMAP-EXE060", "selection-rejected", Error,
        "<task>: the engine refused its selection: <reason>";
    /// A case that was handed to the engine has no record.
    CASE_MISSING = "RELMAP-EXE061", "case-missing", Error,
        "<task>: <case> was handed to the engine and has no record";
    /// The engine reported a case it was not handed.
    CASE_UNEXPECTED = "RELMAP-EXE062", "case-unexpected", Error,
        "<task>: the engine reported <case>, which it was not handed";
    /// The engine reported one case more than once.
    CASE_DUPLICATE = "RELMAP-EXE063", "case-duplicate", Error,
        "<task>: the engine reported <case> <count> times";
    /// A case could not be judged.
    CASE_ERRORED = "RELMAP-EXE064", "case-errored", Error,
        "<task>: <case> could not be judged: <reason>";
    /// The engine skipped a case it was handed.
    CASE_SKIPPED = "RELMAP-EXE065", "case-skipped", Error,
        "<task>: the engine skipped <case>";
    /// A case passed without executing a check.
    CASE_VACUOUS = "RELMAP-EXE066", "case-vacuous", Error,
        "<task>: <case> passed with no check executed";
    /// A standing check of a batch errored or did not run.
    CHECK_NOT_RUN = "RELMAP-EXE067", "check-not-run", Error,
        "<task>: the check <check> <status>";
    /// The engine's environment could not be set up.
    PROVIDER_FAILED = "RELMAP-EXE068", "provider-failed", Error,
        "<task>: <reason>";
    /// The engine's environment was not torn down, or left residue.
    TEARDOWN_FAILED = "RELMAP-EXE069", "teardown-failed", Error,
        "<task>: <reason>";
    /// A provider's precondition held before a batch and not after it.
    PRECONDITION_LOST = "RELMAP-EXE070", "precondition-lost", Error,
        "<task>: the precondition of <provider> no longer holds";
    /// The run changed the work tree.
    TREE_MODIFIED = "RELMAP-EXE071", "tree-modified", Error,
        "the run changed the work tree: <paths>";
    /// A batch claimed exclusive had another task of its run running
    /// beside it, by the windows the run measured.
    NOT_ALONE = "RELMAP-EXE074", "not-alone", Error,
        "<task>: claimed exclusive, and <tasks> ran beside it";

    // ---- what the cases found (RELMAP-EXE072, 073) -------------------------
    /// A case observed a defect in what it tests.
    CASE_FAILED = "RELMAP-EXE072", "case-failed", Error,
        "<case> failed";
    /// A standing check of a batch failed.
    CHECK_FAILED = "RELMAP-EXE073", "check-failed", Error,
        "the check <check> failed";
    // ---- the policy lines of testing (RELMAP-TST020…029) ------------------
    /// One policy line is written with two values in one layer.
    POLICY_CONFLICT = "RELMAP-TST020", "policy-conflict", Error,
        "policy <line> is written as <value> here and as <value> in another document of the same layer; keep one";

    /// A `tests allow` line that is no exception as written.
    TESTS_ALLOW_SHAPE = "RELMAP-TST021", "tests-allow-shape", Error,
        "tests allow <what>";
    /// A `tests allow` line names nothing the repository holds.
    TESTS_ALLOW_UNMATCHED = "RELMAP-TST022", "tests-allow-unmatched", Error,
        "tests allow <target> matches no file of the map; an exception that excuses nothing is removed";

    // ---- what may be committed (RELMAP-POL0xx) -----------------------------
    /// A tracked file holds test code the committed-tests policy
    /// refuses.
    COMMITTED_TEST = "RELMAP-POL001", "committed-test", Error,
        "<path> <what> (<names>); <remedy>";
    /// As many test names left an edited file as came to it.
    COMMITTED_TEST_RENAMED = "RELMAP-POL002", "committed-test-renamed", Warning,
        "<path>: <count> test name(s) went and as many came (<names>); taken for renamed tests, not for new ones";
    /// git tracks a file the repository's own ignore rules ignore.
    TRACKED_IGNORED = "RELMAP-POL003", "tracked-ignored", Error,
        "git tracks <path>, which the repository's own ignore rules ignore; stop committing it (git rm --cached <path>), or stop ignoring it";
    /// A pattern of the scan matches a tracked file's line, a tracked
    /// path, or a commit's message or added line, and nothing excuses it.
    SCAN_MATCH = "RELMAP-POL004", "scan-match", Error,
        "<where>: <pattern> matches \"<excerpt>\"";
    /// A scan pattern disabled or a match accepted, said on every run.
    SCAN_EXCUSED = "RELMAP-POL005", "scan-excused", Info,
        "<form> <pattern> <target>: <reason>";
    /// An acceptance of the scan excuses nothing: the file's content is
    /// not what it was pinned to, the commit is outside the window, or
    /// the pattern matches nothing there.
    SCAN_STALE = "RELMAP-POL006", "scan-stale", Error,
        "accept <pattern> <target> excuses nothing: <why>";
    /// A declaration of the scan that cannot be used as written.
    SCAN_DECLARATION = "RELMAP-POL007", "scan-declaration", Error,
        "<declaration>: <why>";
    /// A block of comments goes over the limits of its kind.
    COMMENT_BLOCK = "RELMAP-POL008", "comment-block", Error,
        "<path>:<line>: a <kind> comment block of <lines> line(s) and <chars> character(s) is over its limits (<limits>)";
    /// A comment kind turned off, said on every run.
    COMMENT_EXCUSED = "RELMAP-POL009", "comment-excused", Info,
        "disable <kind> <target>: <reason>";
    /// A declaration of the comment check that cannot be used as
    /// written.
    COMMENT_DECLARATION = "RELMAP-POL010", "comment-declaration", Error,
        "<declaration>: <why>";

    // ---- what a discovery says of the declared relations (RELMAP-EXE090…092)
    /// A relation the map declares for cases whose engine, reporting
    /// every dependency, does not report it.
    RELATION_DRIFT = "RELMAP-EXE090", "relation-drift", Warning,
        "<site> declares <relation> \"<path>\" for <cases>, and <engine>, which reports every dependency, does not report it for <case>";
    /// A relation the map declares that the engine reports itself.
    RELATION_REDUNDANT = "RELMAP-EXE091", "relation-redundant", Info,
        "<site> declares <relation> \"<path>\" for <cases>, which <engine> reports itself";
    /// The bindings the map declares for a case are not the ones its
    /// engine derives from the case's definition.
    BINDING_DRIFT = "RELMAP-EXE092", "binding-drift", Error,
        "<case> is bound by <site> to <declared>, and <engine> derives <derived> from its definition at <path>";

    // ---- where a task runs (RELMAP-EXE093) ---------------------------------
    /// An action's tasks run on other platforms than this host's.
    OTHER_PLATFORM = "RELMAP-EXE093", "other-platform", Error,
        "<task>: <detail>";

    // ---- what the secret sources cost (RELMAP-EXE094) ----------------------
    /// The run's secret sources ran more commands than the map's
    /// `secret-budget`: a warning naming the costliest reads.
    SECRET_BUDGET_EXCEEDED = "RELMAP-EXE094", "secret-budget-exceeded", Warning,
        "secret sources ran <n> command(s), over the map's secret-budget of <budget>; the costliest: <reads>";

    // ---- the test layer's declarations (RELMAP-TST0xx) ---------------------
    /// A suite binds an action no document declares.
    SUITE_ACTION_MISSING = "RELMAP-TST001", "suite-action-missing", Error,
        "suite <suite> binds <action>, which no document declares";
    /// A suite binds an action that is not of kind test.
    SUITE_ACTION_NOT_TEST = "RELMAP-TST002", "suite-action-not-test", Error,
        "suite <suite> binds <action>, an action of kind <kind>; a suite binds a test action";
    /// A suite binds an action that runs on files, directories, units,
    /// workspaces or commits.
    SUITE_ACTION_NOT_REPO = "RELMAP-TST003", "suite-action-not-repo", Error,
        "suite <suite> binds <action>, which runs on <level>; a suite binds an action on repo";
    /// Two suites bind one action.
    SUITE_ACTION_SHARED = "RELMAP-TST004", "suite-action-shared", Error,
        "suites <suite> and <suite> both bind <action>; an action is bound by at most one suite";
    /// A suite selects cases or groups and its action's command line
    /// has no place for them.
    SUITE_SELECT_WITHOUT_PLACEHOLDER = "RELMAP-TST005", "suite-select-without-placeholder", Error,
        "suite <suite> selects by <unit>, and the run form of <action> names neither {cases} nor {cases.file}";
    /// A suite declaration the schema admits and relmap cannot use.
    SUITE_SHAPE = "RELMAP-TST006", "suite-shape", Error,
        "<what>: <reason>";
    /// A declaration asks for a split of a suite's cases that its
    /// engine, as `select` describes it, cannot be handed.
    PARTITION_IMPOSSIBLE = "RELMAP-TST007", "partition-impossible", Error,
        "suite <suite> selects by <unit>, and <what> needs <need>";
    /// A suite, a `relate`, a label or a provider names a provider no
    /// document declares.
    PROVIDER_UNDECLARED = "RELMAP-TST008", "provider-undeclared", Error,
        "<what> names provider <provider>, which no document declares";
    /// Providers need one another in a circle.
    PROVIDER_CYCLE = "RELMAP-TST009", "provider-cycle", Error,
        "providers need one another in a circle: <chain>";
    /// A provider declaration the schema admits and relmap cannot use.
    TEST_PROVIDER_SHAPE = "RELMAP-TST010", "provider-shape", Error,
        "<what>: <reason>";
    /// An engine discovery names no input, or inputs that select no
    /// file.
    DISCOVER_INPUTS_EMPTY = "RELMAP-TST011", "discover-inputs-empty", Error,
        "<what>: <reason>";
    /// A suite or a `relate` names a tag no facet declares.
    TAG_UNDECLARED = "RELMAP-TST012", "tag-undeclared", Error,
        "<what> names tag <tag>, which no facet declares";
    /// A document under `map.local/` changes what a committed suite
    /// runs or what the test layer accepts.
    LOCAL_OVERRIDE = "RELMAP-TST013", "local-override", Error,
        "<what> in map.local/ <reason>";
    /// A suite or a provider is declared under `map.local/`.
    LOCAL_SUITE = "RELMAP-TST014", "local-suite", Error,
        "<kind> <name> is declared in map.local/; the test layer is the same on every machine, so it belongs to a committed map document";
    /// A declared relation names a path that is no file, directory,
    /// unit or input of the repository.
    RELATION_DANGLING = "RELMAP-TST015", "relation-dangling", Error,
        "suite <suite> declares <relation> \"<path>\", which names no file, directory or input of the repository";
    /// A suite's exclusions leave it no case to run.
    SUITE_ALL_EXCLUDED = "RELMAP-TST016", "suite-all-excluded", Error,
        "suite <suite> excludes every case it holds; a suite that can never run proves nothing";
    /// An engine discovery's command names a placeholder relmap does
    /// not fill for it: one that is none of the three it takes, or a
    /// capture of an action the suite's action does not need.
    DISCOVER_PLACEHOLDER = "RELMAP-TST030", "discover-placeholder", Error,
        "discover engine of <suite> names {<placeholder>}; its command takes {repo}, {relmap}, {scratch} and {capture.ACTION.KEY} of an action <action> needs";

    // ---- what a task claims of the host (RELMAP-TST040…049) ----------------
    /// An action's memory claim is no size, or says more than a size
    /// and `advisory`.
    MEMORY_SHAPE = "RELMAP-TST040", "memory-shape", Error,
        "action <action> declares <what>";
    /// A suite's or a provider's `claim exclusive` given a key or a
    /// scope, or written twice: it holds every other task of its own
    /// run, and nothing narrower or wider.
    EXCLUSIVE_SHAPE = "RELMAP-TST041", "exclusive-shape", Error,
        "<what> claims exclusive <how>";

    // ---- the trees a kdlith.lock pins (RELMAP-SRC001…008) ------------------
    /// A `kdlith.lock` does not read, by the rules kdlith reads it under.
    SOURCES_LOCK_INVALID = "RELMAP-SRC001", "sources-lock-invalid", Error,
        "<lock>: <subject>: <reason>";
    /// The tree an origin names does not digest to the pin; nothing is
    /// placed.
    SOURCE_PIN_MISMATCH = "RELMAP-SRC002", "source-pin-mismatch", Error,
        "source <name> of <lock>: <git>@<rev> path <path> digests to <digest>, not the pin <pin>; nothing was placed";
    /// The tree an origin names has no canonical digest.
    SOURCE_NO_DIGEST = "RELMAP-SRC003", "source-no-digest", Error,
        "source <name> of <lock>: the tree at <git>@<rev>:<path> has no digest: <reason>; nothing was placed";
    /// A fetch, a read of the cache or a write into the store failed, or
    /// git is missing.
    SOURCE_FETCH_FAILED = "RELMAP-SRC004", "source-fetch-failed", Error,
        "source <name> of <lock>: <reason>";
    /// The run is offline, and neither the store nor the fetch cache can
    /// place the tree.
    SOURCE_OFFLINE = "RELMAP-SRC005", "source-offline", Error,
        "source <name> of <lock>: --offline, and neither <store>/<target> nor the fetch cache holds <rev>";
    /// The run is frozen, and the entry is not pinned.
    SOURCE_UNPINNED_FROZEN = "RELMAP-SRC006", "source-unpinned-frozen", Error,
        "source <name> of <lock> is not pinned, and --frozen places only pinned trees; pin it with kdlith sources lock";
    /// A tree in the store is not what its pin names.
    SOURCE_TREE_TAMPERED = "RELMAP-SRC007", "source-tree-tampered", Error,
        "<store>/<target> of source <name> digests to <digest>, not the pin <pin>";
    /// The commit an origin names holds no directory at its path.
    SOURCE_PATH_ABSENT = "RELMAP-SRC008", "source-path-absent", Error,
        "source <name> of <lock>: <git>@<commit> holds no directory at <path>";
}

/// The exit stratum a failure ends a run in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExitClass {
    /// `1`: the run found an error, or could not read what it was asked
    /// about.
    Findings,
    /// `2`: the command line asked for something that cannot be.
    Usage,
    /// `3`: the run could not produce the result it was asked for, so
    /// it cannot vouch for it.
    Withheld,
}

impl ExitClass {
    /// The process exit status.
    pub fn code(self) -> u8 {
        match self {
            ExitClass::Findings => 1,
            ExitClass::Usage => 2,
            ExitClass::Withheld => 3,
        }
    }
}

/// A failure that ends a verb: its registered code, what it says, where
/// it is sited, and the exit stratum it ends the run in. A failure
/// whose diagnostics were already written carries none of its own.
#[derive(Debug)]
#[non_exhaustive]
pub struct Failure {
    said: Option<Said>,
    class: ExitClass,
}

#[derive(Debug)]
struct Said {
    code: &'static Code,
    message: String,
    at: String,
}

impl Failure {
    /// A failure of `code` at `at`, ending the run in `class`.
    pub fn new(
        code: &'static Code,
        message: impl Into<String>,
        at: impl Into<String>,
        class: ExitClass,
    ) -> Self {
        Self {
            said: Some(Said {
                code,
                message: message.into(),
                at: at.into(),
            }),
            class,
        }
    }

    /// A failure whose diagnostics were already written to stderr.
    pub fn reported(class: ExitClass) -> Self {
        Self { said: None, class }
    }

    /// The same failure, ending the run in `class` instead.
    pub fn in_class(self, class: ExitClass) -> Self {
        Self { class, ..self }
    }

    pub fn class(&self) -> ExitClass {
        self.class
    }

    /// The registered code, unless the failure was reported already.
    pub fn code(&self) -> Option<&'static Code> {
        self.said.as_ref().map(|said| said.code)
    }

    /// The failure as a diagnostic line, unless it was reported already.
    pub fn rendered(&self) -> Option<String> {
        self.said
            .as_ref()
            .map(|said| render(said.code.level, said.code, &said.message, &said.at, None))
    }
}

/// One diagnostic of `code` at `level`, sited at `at` (a path, with
/// `:line:col` when known), with the earlier site it conflicts with.
pub fn render(level: Level, code: &Code, message: &str, at: &str, earlier: Option<&str>) -> String {
    let mut line = format!("{}[{}]: {message}\n  --> {at}", level.spelled(), code.code);
    if let Some(earlier) = earlier {
        line.push_str(&format!("\n  note: first declared here ({earlier})"));
    }
    line
}
