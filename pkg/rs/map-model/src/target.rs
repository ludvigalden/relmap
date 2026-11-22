//! What a `target` declares that the schema cannot refuse: each kind
//! takes only its own settings, an OCI registry names its host, and an
//! object store names a bucket URL and an object key template that
//! expands to one key per file.

use map_kdl::types::{Target, TargetKind};

use crate::{Finding, Site};

/// The placeholders an object key template may name.
const KEY_PLACEHOLDERS: &[&str] = &["line", "version", "channel", "file", "component"];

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
    for (channel, tags) in &target.channel_tags {
        if tags.tags.is_empty() {
            problem(format!(
                "has channel-tag {channel} with no tag; write channel-tag {channel} TAG..."
            ));
        }
    }
}

/// The kinds that take `setting`, as a message names them.
fn takers(setting: &str) -> &'static str {
    match setting {
        "registry" | "repository" => "oci-registry",
        "url" | "key" => "object-store",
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
