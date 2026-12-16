//! What a `target` declares that the schema cannot refuse: each kind's
//! own settings, an OCI registry's host, an object store's bucket and
//! per-file key, and promotions between a target's own environments.

use map_kdl::types::{ArtifactKind, Target, TargetKind};

use crate::{Finding, Model, Site};

/// The placeholders an object key template may name.
const KEY_PLACEHOLDERS: &[&str] = &["line", "version", "channel", "file", "component"];

/// Whether a target of `kind` is a deployment target: one whose
/// environments a `kind=deploy` action probes and applies.
pub fn deploys(kind: TargetKind) -> bool {
    matches!(kind, TargetKind::Deployment | TargetKind::CloudflareWorker)
}

/// The deploy action a preset deployment kind takes when its target
/// names none.
pub fn preset_action(kind: TargetKind) -> Option<&'static str> {
    match kind {
        TargetKind::CloudflareWorker => Some("cloudflare.worker-deploy"),
        _ => None,
    }
}

/// Report each setting of `target` its kind does not take, and each
/// value it takes that names nothing.
pub(crate) fn check(target: &Target, site: &Site, findings: &mut Vec<Finding>) {
    let name = target.name.as_str();
    let kind = target.kind;
    let mut problem = |reason: String| {
        findings.push(Finding::new(
            &diagnostics::TARGET_DECLARATION,
            format!("target {name} kind={} {reason}", kind.member()),
            site.clone(),
        ));
    };
    let oci = kind == TargetKind::OciRegistry;
    let store = kind == TargetKind::ObjectStore;
    let tagged = oci || kind == TargetKind::NpmRegistry;
    let settings = [
        ("registry", target.registry.is_some(), oci),
        ("repository", target.repository.is_some(), oci),
        ("url", target.url.is_some(), store),
        ("key", target.key.is_some(), store),
        ("channel-tag", !target.channel_tags.is_empty(), tagged),
        ("env", !target.envs.is_empty(), deploys(kind)),
        ("setting", !target.settings.is_empty(), deploys(kind)),
        ("deploy", target.deploy.is_some(), deploys(kind)),
    ];
    for (setting, given, taken) in settings {
        if given && !taken {
            problem(format!(
                "has {setting}, which only {} targets take",
                takers(setting)
            ));
        }
    }
    if oci && target.registry.is_none() {
        problem(
            "names no registry; write registry=\"HOST\", such as registry=\"ghcr.io\"".to_owned(),
        );
    }
    if store {
        match target.url.as_deref() {
            None => problem(
                "names no url; write url=\"s3://BUCKET/PREFIX\", gs://BUCKET/PREFIX or https://ACCOUNT.blob.core.windows.net/CONTAINER/PREFIX".to_owned(),
            ),
            Some(url) if !bucket_url(url) => problem(format!(
                "has url \"{url}\", which names no bucket; write s3://BUCKET/PREFIX, gs://BUCKET/PREFIX or https://ACCOUNT.blob.core.windows.net/CONTAINER/PREFIX"
            )),
            Some(_) => {}
        }
    }
    if let Some(key) = &target.key
        && let Err(reason) = key_template(key.as_str())
    {
        problem(format!("has key \"{}\", which {reason}", key.as_str()));
    }
    let worker = kind == TargetKind::CloudflareWorker;
    for (env, bound) in &target.envs {
        for (setting, given) in [
            ("route", bound.route.is_some()),
            ("main", bound.main.is_some()),
        ] {
            if given && !worker {
                problem(format!(
                    "has env {env} with {setting}, which only cloudflare-worker targets take; write setting {setting} \"VALUE\""
                ));
            }
        }
    }
    for (channel, tags) in &target.channel_tags {
        if tags.tags.is_empty() {
            problem(format!(
                "has channel-tag {channel} with no tag; write channel-tag {channel} TAG..."
            ));
        }
    }
    deployment(target, site, findings);
}

/// Each delivery to a homebrew-tap target that names no formula: the
/// tap is written formula by formula, so a release has nothing to write.
pub fn formulas(model: &Model) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (artifact, site) in model.artifact_sites() {
        for delivery in &artifact.deliveries {
            let target = delivery.target.written();
            if delivery.formula.is_none()
                && model
                    .target(target)
                    .is_some_and(|bound| bound.kind == TargetKind::HomebrewTap)
            {
                findings.push(Finding::new(
                    &diagnostics::HOMEBREW_FORMULA_MISSING,
                    format!(
                        "artifact {} is delivered to homebrew-tap target {target} with no formula; write to {target} formula=\"NAME\"",
                        artifact.name.as_str()
                    ),
                    site.clone(),
                ));
            }
        }
    }
    findings
}

/// Each `package` artifact that names no file, and each delivery of one
/// to a target that takes no package file: a package is a file uploaded
/// somewhere to be installed, so it goes to a `deployment` target, a
/// `github-release` or an `object-store`, never to a registry of another
/// format, a tap or a worker.
pub fn packages(model: &Model) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (artifact, site) in model.artifact_sites() {
        if artifact.kind != ArtifactKind::Package {
            continue;
        }
        let name = artifact.name.as_str();
        let mut problem = |reason: String| {
            findings.push(Finding::new(
                &diagnostics::PACKAGE_DECLARATION,
                format!("artifact {name} is a package {reason}"),
                site.clone(),
            ));
        };
        if artifact.file_name.is_none() {
            problem(
                "with no name, so a release names no file to upload; write name \"TEMPLATE\", such as name \"app-{version}.pkg\"".to_owned(),
            );
        }
        for delivery in &artifact.deliveries {
            let target = delivery.target.written();
            let Some(bound) = model.target(target) else {
                continue;
            };
            if !matches!(
                bound.kind,
                TargetKind::Deployment | TargetKind::GithubRelease | TargetKind::ObjectStore
            ) {
                problem(format!(
                    "delivered to {} target {target}, which takes no package file; deliver it to a deployment, github-release or object-store target",
                    bound.kind.member()
                ));
            }
        }
    }
    findings
}

/// Each artifact whose contents or build do not fit its kind. Only a
/// `tarball` packs a `library` or an `include` beside its binaries, and
/// each included file must be one `holds` finds in the repository. Only
/// a `file` artifact names a `build`: it is the one file that action
/// makes, the same for every platform, so it needs a name and a build
/// and takes no platforms, and it goes where a file is uploaded (a
/// `deployment`, `github-release` or `object-store` target).
pub fn contents(model: &Model, holds: impl Fn(&str) -> bool) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (artifact, site) in model.artifact_sites() {
        let name = artifact.name.as_str();
        let kind = artifact.kind;
        let mut problem = |reason: String| {
            findings.push(Finding::new(
                &diagnostics::ARTIFACT_DECLARATION,
                format!("artifact {name} {reason}"),
                site.clone(),
            ));
        };
        if kind != ArtifactKind::Tarball {
            for (node, given) in [
                ("library", !artifact.libraries.is_empty()),
                ("include", !artifact.includes.is_empty()),
            ] {
                if given {
                    problem(format!(
                        "is a {} with {node}, which only a tarball packs beside its binaries",
                        kind.member()
                    ));
                }
            }
        }
        for path in &artifact.includes {
            if !holds(path) {
                problem(format!(
                    "includes \"{path}\", which is no file of the repository; name a file from the root"
                ));
            }
        }
        if kind != ArtifactKind::File {
            if artifact.build.is_some() {
                problem(format!(
                    "is a {} with build, which only a file artifact names; the build action of its component makes it",
                    kind.member()
                ));
            }
            continue;
        }
        if artifact.file_name.is_none() {
            problem(
                "is a file with no name, so a release names no file to upload; write name \"TEMPLATE\", such as name \"core-{version}.wasm\"".to_owned(),
            );
        }
        if artifact.build.is_none() {
            problem(
                "is a file with no build, so nothing makes it; write build NS.ACTION capture=\"KEY\", the kind=build action and the key of its capture that names the file".to_owned(),
            );
        }
        if !artifact.platforms.is_empty() {
            problem(
                "is a file with platforms; a file artifact is one file for every platform, so a platform's own files are a tarball's or a binary's".to_owned(),
            );
        }
        for delivery in &artifact.deliveries {
            let target = delivery.target.written();
            let Some(bound) = model.target(target) else {
                continue;
            };
            if !matches!(
                bound.kind,
                TargetKind::Deployment | TargetKind::GithubRelease | TargetKind::ObjectStore
            ) {
                problem(format!(
                    "is a file delivered to {} target {target}, which takes no file; deliver it to a deployment, github-release or object-store target",
                    bound.kind.member()
                ));
            }
        }
    }
    findings
}

/// What a deployment target needs: a deploy action unless its kind has
/// a default, and each promotion from an environment it has.
fn deployment(target: &Target, site: &Site, findings: &mut Vec<Finding>) {
    if !deploys(target.kind) {
        return;
    }
    let name = target.name.as_str();
    let mut problem = |reason: String| {
        findings.push(Finding::new(
            &diagnostics::DEPLOYMENT_DECLARATION,
            format!("target {name} {reason}"),
            site.clone(),
        ));
    };
    if target.deploy.is_none() && preset_action(target.kind).is_none() {
        problem(
            "is a deployment target with no deploy action; write deploy NS.ACTION, a kind=deploy action".to_owned(),
        );
    }
    for (env, bound) in &target.envs {
        let Some(promote) = &bound.promote else {
            continue;
        };
        let from = promote.from.as_str();
        if from == env {
            problem(format!("has env {env} promote from itself"));
        } else if !target.envs.contains_key(from) {
            problem(format!(
                "has env {env} promote from={from}, which is no env of the target"
            ));
        }
    }
}

/// The kinds that take `setting`, as a message names them.
fn takers(setting: &str) -> &'static str {
    match setting {
        "registry" | "repository" => "oci-registry",
        "url" | "key" => "object-store",
        "env" | "setting" | "deploy" => "deployment and cloudflare-worker",
        _ => "npm-registry and oci-registry",
    }
}

/// Whether `url` names a bucket: `s3://` or `gs://` with a bucket, or
/// an Azure blob endpoint with a container; a prefix may follow.
fn bucket_url(url: &str) -> bool {
    let named = |rest: &str| {
        rest.split('/')
            .next()
            .is_some_and(|first| !first.is_empty())
    };
    if let Some(rest) = url
        .strip_prefix("s3://")
        .or_else(|| url.strip_prefix("gs://"))
    {
        return named(rest);
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    host.strip_suffix(".blob.core.windows.net")
        .is_some_and(|account| !account.is_empty() && !account.contains('.'))
        && named(path)
}

/// Whether an object key template names only known placeholders and
/// `{file}`, so each file of a release gets its own key.
fn key_template(template: &str) -> Result<(), String> {
    let mut rest = template;
    let mut file = false;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return Err("leaves a { unclosed".to_owned());
        };
        let placeholder = &after[..close];
        if !KEY_PLACEHOLDERS.contains(&placeholder) {
            return Err(format!(
                "names placeholder {{{placeholder}}}; a key names {{{}}}",
                KEY_PLACEHOLDERS.join("}, {")
            ));
        }
        file |= placeholder == "file";
        rest = &after[close + 1..];
    }
    if file {
        Ok(())
    } else {
        Err("does not name {file}, so every file would get the same key".to_owned())
    }
}
