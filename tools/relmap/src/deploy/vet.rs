//! What `vet map` says of deployments across targets: each target's
//! deploy action and single artifact, promotion cycles, `steps all`
//! from an environment that skips, and where an image or file is found.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{ArtifactKind, Steps, TargetKind};
use map_model::target::{deploys, preset_action};
use map_model::{Finding, Model, Site};
use run_model::model::{ActionKind, Decls};

/// Every deployment finding of the map.
pub(crate) fn findings(model: &Model, decls: &Decls) -> Vec<Finding> {
    let mut findings = Vec::new();
    let delivered = delivered_to(model);
    for (target, site) in model.target_sites() {
        if !deploys(target.kind) {
            continue;
        }
        let name = target.name.as_str();
        let problem = |findings: &mut Vec<Finding>, reason: String| {
            findings.push(Finding::new(
                &diagnostics::DEPLOYMENT_DECLARATION,
                format!("target {name} {reason}"),
                site.clone(),
            ));
        };
        match (target.deploy.as_ref(), preset_action(target.kind)) {
            (Some(action), _) => match decls.action(action.as_str()) {
                None => problem(
                    &mut findings,
                    format!(
                        "has deploy {}, which names no action the map declares",
                        action.as_str()
                    ),
                ),
                Some(found) if found.kind != ActionKind::Deploy => problem(
                    &mut findings,
                    format!(
                        "has deploy {}, which is a kind={} action, not kind=deploy",
                        action.as_str(),
                        found.kind.as_str()
                    ),
                ),
                Some(_) => {}
            },
            (None, Some(preset)) if decls.action(preset).is_none() => {
                findings.push(Finding::new(
                    &diagnostics::DEPLOY_ACTION_UNIMPORTED,
                    format!(
                        "target {name} kind={} deploys through {preset} by default, which no imported library declares",
                        target.kind.member()
                    ),
                    site.clone(),
                ));
            }
            _ => {}
        }
        for (env, bound) in &target.envs {
            for follow_up in &bound.follow_ups {
                let action = follow_up.action.as_str();
                match decls.action(action) {
                    None => problem(
                        &mut findings,
                        format!(
                            "has env {env} after {action}, which names no action the map declares"
                        ),
                    ),
                    Some(found) if found.kind != ActionKind::Run => problem(
                        &mut findings,
                        format!(
                            "has env {env} after {action}, which is a kind={} action; a follow-up runs a kind=run action",
                            found.kind.as_str()
                        ),
                    ),
                    Some(_) => {}
                }
            }
        }
        for (env, bound) in &target.envs {
            let (Some(Steps::All), Some(promote)) = (bound.steps, &bound.promote) else {
                continue;
            };
            let from = promote.from.as_str();
            if target
                .envs
                .get(from)
                .is_some_and(|source| source.steps != Some(Steps::All))
            {
                problem(
                    &mut findings,
                    format!(
                        "env {env} has steps all and promotes from {from}, which moves to the newest release: {from} would skip the releases {env} waits for; give {from} steps all too"
                    ),
                );
            }
        }
        let artifacts = delivered.get(name).cloned().unwrap_or_default();
        if artifacts.len() > 1 {
            problem(
                &mut findings,
                format!(
                    "takes {} artifacts ({}); a deployment target takes one, so declare a target per artifact",
                    artifacts.len(),
                    artifacts.into_iter().collect::<Vec<_>>().join(", ")
                ),
            );
        }
    }
    findings.extend(promotion_cycle(model));
    findings.extend(sources(model, &delivered));
    findings
}

/// Each deployment target's artifacts, by target name.
fn delivered_to(model: &Model) -> BTreeMap<String, BTreeSet<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for artifact in model.artifacts() {
        for delivery in &artifact.deliveries {
            let target = delivery.target.written();
            if model
                .target(target)
                .is_some_and(|bound| deploys(bound.kind))
            {
                found
                    .entry(target.to_owned())
                    .or_default()
                    .insert(artifact.name.as_str().to_owned());
            }
        }
    }
    found
}

/// Promotions between environment names, over every deployment target,
/// that come back to where they start.
fn promotion_cycle(model: &Model) -> Option<Finding> {
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut at: Option<(String, Site)> = None;
    for (target, site) in model.target_sites() {
        if !deploys(target.kind) {
            continue;
        }
        for (env, bound) in &target.envs {
            if let Some(promote) = &bound.promote {
                edges
                    .entry(env.clone())
                    .or_default()
                    .insert(promote.from.as_str().to_owned());
                at.get_or_insert_with(|| (target.name.as_str().to_owned(), site.clone()));
            }
        }
    }
    let cycle = cycle_in(&edges)?;
    let (name, site) = at?;
    Some(Finding::new(
        &diagnostics::DEPLOYMENT_DECLARATION,
        format!(
            "target {name} is in a cycle of promotions between environments: {}",
            cycle.join(" after ")
        ),
        site,
    ))
}

/// A path that leads back to its start, smallest start first.
fn cycle_in(edges: &BTreeMap<String, BTreeSet<String>>) -> Option<Vec<String>> {
    for start in edges.keys() {
        let mut path = vec![start.clone()];
        let mut seen: BTreeSet<String> = BTreeSet::new();
        if let Some(found) = walk(edges, start, &mut path, &mut seen) {
            return Some(found);
        }
    }
    None
}

fn walk(
    edges: &BTreeMap<String, BTreeSet<String>>,
    start: &str,
    path: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) -> Option<Vec<String>> {
    let at = path.last()?.clone();
    for next in edges.get(&at).into_iter().flatten() {
        if next == start {
            let mut found = path.clone();
            found.push(next.clone());
            return Some(found);
        }
        if seen.insert(next.clone()) {
            path.push(next.clone());
            if let Some(found) = walk(edges, start, path, seen) {
                return Some(found);
            }
            path.pop();
        }
    }
    None
}

/// Where a deploy finds what it delivers: an image needs a registry, a
/// file a release or a bucket; and a promotion between channels never
/// sees one build of an artifact that embeds its version.
fn sources(model: &Model, delivered: &BTreeMap<String, BTreeSet<String>>) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (artifact, site) in model.artifact_sites() {
        let name = artifact.name.as_str();
        let kinds: Vec<TargetKind> = artifact
            .deliveries
            .iter()
            .filter_map(|delivery| model.target(delivery.target.written()))
            .map(|target| target.kind)
            .collect();
        let mut unpublished_said = false;
        for delivery in &artifact.deliveries {
            let target_name = delivery.target.written();
            let Some(target) = model.target(target_name) else {
                continue;
            };
            if !deploys(target.kind)
                || !delivered
                    .get(target_name)
                    .is_some_and(|names| names.contains(name))
            {
                continue;
            }
            let named = artifact
                .file_name
                .as_ref()
                .map(|template| template.as_str().to_owned());
            if artifact.kind == ArtifactKind::OciImage
                && !named
                    .as_deref()
                    .is_some_and(|name| name.ends_with(".oci.tar"))
            {
                findings.push(Finding::new(
                    &diagnostics::DEPLOYMENT_DECLARATION,
                    format!(
                        "artifact {name} is an oci-image delivered to deployment target {target_name}, and its name {} does not end .oci.tar: a release tag lists an image's OCI digest by that file name",
                        named.as_deref().map_or("(none)".to_owned(), |name| format!("{name:?}"))
                    ),
                    site.clone(),
                ));
            }
            match artifact.kind {
                ArtifactKind::OciImage if !kinds.contains(&TargetKind::OciRegistry) => {
                    findings.push(Finding::new(
                        &diagnostics::IMAGE_UNREGISTERED,
                        format!(
                            "artifact {name} is an oci-image delivered to deployment target {target_name} and to no oci-registry target: nothing names the image to pull"
                        ),
                        site.clone(),
                    ));
                }
                ArtifactKind::OciImage | ArtifactKind::SourceTag => {}
                _ if !unpublished_said
                    && !kinds.iter().any(|kind| {
                        matches!(kind, TargetKind::GithubRelease | TargetKind::ObjectStore)
                    }) =>
                {
                    unpublished_said = true;
                    findings.push(Finding::new(
                        &diagnostics::DEPLOY_FILES_UNPUBLISHED,
                        format!(
                            "artifact {name} is delivered to deployment target {target_name} and to no github-release or object-store target: deploy apply needs --files"
                        ),
                        site.clone(),
                    ));
                }
                _ => {}
            }
            if !artifact.version_embedded {
                continue;
            }
            for (env, bound) in &target.envs {
                let Some(promote) = &bound.promote else {
                    continue;
                };
                let Some(source) = target.envs.get(promote.from.as_str()) else {
                    continue;
                };
                if source.channel.as_str() != bound.channel.as_str() {
                    findings.push(Finding::new(
                        &diagnostics::PROMOTION_NEVER_EQUAL,
                        format!(
                            "target {target_name} env {env} promotes from {} on channel {}, but artifact {name} embeds its version: the two builds never equal, so {env} never deploys",
                            promote.from.as_str(),
                            source.channel.as_str()
                        ),
                        site.clone(),
                    ));
                }
            }
        }
    }
    findings
}
