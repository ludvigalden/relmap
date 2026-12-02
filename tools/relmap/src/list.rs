//! `relmap list`: what the classified map holds, one line per entry,
//! sorted, so the output is stable across runs and checkouts. Each set
//! is written in brackets, so a reader can match it whole.

use std::path::{Path, PathBuf};

use changelog_model::{Family, Identity};

use crate::Exit;
use crate::paths;
use crate::session::Session;
use crate::vet;

/// `part <path> components [<component>...]` for every part.
pub(crate) fn parts(session: &Session<'_>) -> Exit {
    let classified = match session.mapped() {
        Ok(found) => &found.classified,
        Err(failure) => return failure.into(),
    };
    for (part, within) in classified.parts() {
        let within: Vec<&str> = within.collect();
        outln!("part {part} components [{}]", within.join(" "));
    }
    Exit::Clean
}

/// `component <path> kinds [<kind>...]` for every component.
pub(crate) fn components(session: &Session<'_>) -> Exit {
    let classified = match session.mapped() {
        Ok(found) => &found.classified,
        Err(failure) => return failure.into(),
    };
    for (path, component) in classified.components() {
        let kinds: Vec<&str> = component.kinds().collect();
        outln!("component {path} kinds [{}]", kinds.join(" "));
    }
    Exit::Clean
}

/// `profile <name> on|off [<reason>...]` for every built-in profile.
pub(crate) fn profiles(session: &Session<'_>) -> Exit {
    let classified = match session.mapped() {
        Ok(found) => &found.classified,
        Err(failure) => return failure.into(),
    };
    for (name, why) in classified.profiles() {
        let state = if why.is_empty() { "off" } else { "on" };
        outln!("profile {name} {state} [{}]", why.join(" "));
    }
    Exit::Clean
}

/// `selector <form> <pattern> components [<component>...]` for every
/// distinct selector the map writes.
pub(crate) fn selectors(session: &Session<'_>) -> Exit {
    let classified = match session.mapped() {
        Ok(found) => &found.classified,
        Err(failure) => return failure.into(),
    };
    for selection in classified.selections() {
        let picked: Vec<&str> = selection.components().collect();
        outln!(
            "selector {} {} components [{}]",
            selection.form(),
            selection.pattern(),
            picked.join(" ")
        );
    }
    Exit::Clean
}

/// `area <path> role <role> files <count>` for every file or directory
/// an area matches.
pub(crate) fn areas(session: &Session<'_>) -> Exit {
    let index = match session.mapped() {
        Ok(found) => &found.index,
        Err(failure) => return failure.into(),
    };
    for (area, fixture) in index.areas() {
        let files = index
            .files()
            .filter(|file| {
                file.path == area || area == "." || file.path.starts_with(&format!("{area}/"))
            })
            .count();
        let role = if fixture { "fixture" } else { "-" };
        outln!("area {area} role {role} files {files}");
    }
    Exit::Clean
}

/// `unit <root> kinds [<kind>...] id <id> workspaces [<kind>:<root>...]
/// tags [<tag>...]` for every unit of the index.
pub(crate) fn units(session: &Session<'_>) -> Exit {
    let index = match session.mapped() {
        Ok(found) => &found.index,
        Err(failure) => return failure.into(),
    };
    for unit in index.units() {
        let kinds: Vec<&str> = unit.kinds.iter().map(String::as_str).collect();
        let workspaces: Vec<String> = unit
            .workspaces
            .iter()
            .map(|(kind, root)| format!("{kind}:{root}"))
            .collect();
        let tags: Vec<&str> = unit.tags.iter().map(String::as_str).collect();
        outln!(
            "unit {} kinds [{}] id {} workspaces [{}] tags [{}]",
            unit.root,
            kinds.join(" "),
            unit.id.as_deref().unwrap_or("-"),
            workspaces.join(" "),
            tags.join(" ")
        );
    }
    Exit::Clean
}

/// `action <name> kind <kind> state <on|disabled|opt-in> tool <tool>
/// on <level> forms [<form>...] except [<pattern>...] timeout <limit>
/// configured [<layer>...] labels [<label>...] options [<option>...]
/// [scoped]` for every action the map and its libraries declare, as it
/// stands once each configure is laid over it.
pub(crate) fn actions(session: &Session<'_>) -> Exit {
    let declared = match session.mapped() {
        Ok(found) => &found.declared,
        Err(failure) => return failure.into(),
    };
    for (name, _) in declared.actions() {
        let Some(effective) = declared.action(name) else {
            continue;
        };
        let state = match declared.state(name) {
            Some(run_model::State::Disabled) => "disabled",
            Some(run_model::State::OptIn) => "opt-in",
            _ => "on",
        };
        let action = &effective.action;
        let forms: Vec<&str> = [
            ("check", action.check.is_some()),
            ("fix", action.fix.is_some()),
            ("run", action.run.is_some()),
        ]
        .into_iter()
        .filter(|(_, written)| *written)
        .map(|(form, _)| form)
        .collect();
        let layers: Vec<&str> = effective
            .configured
            .iter()
            .map(|(layer, _)| layer.as_str())
            .collect();
        let labels: Vec<&str> = action.labels.iter().map(|label| label.as_str()).collect();
        let options: Vec<String> = action
            .options
            .iter()
            .map(|option| match (&option.fixed, option.value) {
                (Some(fixed), _) => format!("{}={fixed}", option.name.as_str()),
                (None, true) => format!("{}=VALUE", option.name.as_str()),
                (None, false) => option.name.as_str().to_owned(),
            })
            .collect();
        outln!(
            "action {name} kind {} state {state} tool {} on {} forms [{}] except [{}] timeout {} configured [{}] labels [{}] options [{}]{}",
            action.kind.member(),
            action.tool.as_ref().map_or("-", |tool| tool.written()),
            action.on.level.member(),
            forms.join(" "),
            action.except.join(" "),
            action
                .timeout
                .as_ref()
                .map_or("-", |timeout| timeout.as_str()),
            layers.join(" "),
            labels.join(" "),
            options.join(" "),
            if action.scoped == Some(true) {
                " scoped"
            } else {
                ""
            }
        );
    }
    Exit::Clean
}

/// `suite <name> action <action> discover <mode> select <unit>[:<max>]
/// protocol <n|-> roots [<root>...] requires [<provider>...] tags
/// [<tag>...] labels [<label>...] excludes <n> whole <policy>` for
/// every suite.
pub(crate) fn suites(session: &Session<'_>) -> Exit {
    let tests = match session.mapped() {
        Ok(found) => &found.tests,
        Err(failure) => return failure.into(),
    };
    for (name, suite) in &tests.suites {
        let discover = match &suite.enumerator {
            Some(enumerator) if suite.engine_discovery.is_some() => {
                format!("hybrid:{}", enumerator.as_str())
            }
            Some(enumerator) => format!("static:{}", enumerator.as_str()),
            None => suite.discovery().to_owned(),
        };
        let select = match suite.select.max {
            Some(max) => format!("{}:{max}", suite.select.unit.as_str()),
            None => suite.select.unit.as_str().to_owned(),
        };
        let labels: Vec<&str> = suite
            .labels
            .iter()
            .map(|label| label.name.as_str())
            .collect();
        outln!(
            "suite {name} action {} discover {discover} select {select} protocol {} roots [{}] requires [{}] tags [{}] labels [{}] excludes {} whole {}",
            suite.action,
            suite
                .protocol
                .map_or("-".to_owned(), |protocol| protocol.to_string()),
            suite.roots.join(" "),
            suite.requires.join(" "),
            suite.tags.join(" "),
            labels.join(" "),
            suite.excludes.len(),
            suite.whole.as_str()
        );
    }
    Exit::Clean
}

/// `provider <name> kind <kind> needs [<provider>...] platforms
/// [<platform>...] checks [<check>...] claims [<claim>...] states
/// [<scope>:<share>...] inputs [<pattern>...]` for every provider.
pub(crate) fn providers(session: &Session<'_>) -> Exit {
    let tests = match session.mapped() {
        Ok(found) => &found.tests,
        Err(failure) => return failure.into(),
    };
    for (name, provider) in &tests.providers {
        let checks: Vec<&str> = [
            ("probe", provider.probe.is_some()),
            ("precondition", provider.precondition.is_some()),
            ("clean", provider.clean.is_some()),
        ]
        .into_iter()
        .filter(|(_, declared)| *declared)
        .map(|(check, _)| check)
        .collect();
        let claims: Vec<String> = provider.claims.iter().map(|claim| claim.shown()).collect();
        let states: Vec<String> = provider
            .states
            .iter()
            .map(|(scope, share)| format!("{scope}:{}", share.as_str()))
            .collect();
        outln!(
            "provider {name} kind {} needs [{}] platforms [{}] checks [{}] claims [{}] states [{}] inputs [{}]",
            provider.kind.as_str(),
            provider.needs.join(" "),
            provider.platforms.join(" "),
            checks.join(" "),
            claims.join(" "),
            states.join(" "),
            provider.inputs.join(" ")
        );
    }
    Exit::Clean
}

/// `tool <name> provide [<method>...] prune [<dir>...] configured
/// [<layer>...] hints <count> [outside-runs]` for every tool the map and
/// its libraries declare.
pub(crate) fn tools(session: &Session<'_>) -> Exit {
    let declared = match session.mapped() {
        Ok(found) => &found.declared,
        Err(failure) => return failure.into(),
    };
    for (name, _) in declared.tools() {
        let Some(effective) = declared.tool(name) else {
            continue;
        };
        let methods: Vec<&str> = effective
            .tool
            .providers
            .iter()
            .map(|provider| provider.method.member())
            .collect();
        let layers: Vec<&str> = effective
            .configured
            .iter()
            .map(|(layer, _)| layer.as_str())
            .collect();
        outln!(
            "tool {name} provide [{}] prune [{}] configured [{}] hints {}{}",
            methods.join(" "),
            effective.tool.prune.join(" "),
            layers.join(" "),
            effective.tool.hints.len(),
            if effective.tool.outside_runs == Some(true) {
                " outside-runs"
            } else {
                ""
            }
        );
    }
    Exit::Clean
}

/// `target <path> files <count> dirs [<dir>...] units [<root>...]
/// workspaces [<kind>:<root>...] inputs [<name>...]` for each named
/// path: what a request for it selects. A path that does not exist, or
/// that no area holds, is a usage error.
pub(crate) fn targets(session: &Session<'_>, paths: &[String]) -> Exit {
    let at = session
        .asked()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let index = match session.mapped() {
        Ok(found) => &found.index,
        Err(failure) => return failure.into(),
    };
    for path in paths {
        let targets = match index.resolve(&at, ".", path) {
            Ok(targets) => targets,
            Err(unresolved) => {
                let why = match unresolved {
                    map_model::Unresolved::Outside(path) => {
                        format!("{path} is not a path inside the repository")
                    }
                    map_model::Unresolved::Missing(path) => format!("{path} does not exist"),
                    map_model::Unresolved::NotIndexed(path) => {
                        format!("{path} holds no file of an area")
                    }
                };
                eprintln!("relmap: {why}");
                return Exit::Usage;
            }
        };
        let dirs: Vec<&str> = targets.dirs.iter().map(String::as_str).collect();
        let units: Vec<&str> = targets.units.iter().map(String::as_str).collect();
        let workspaces: Vec<String> = targets
            .workspaces
            .iter()
            .map(|workspace| format!("{}:{}", workspace.kind, workspace.root))
            .collect();
        let inputs: Vec<&str> = targets.inputs.iter().map(String::as_str).collect();
        outln!(
            "target {path} files {} dirs [{}] units [{}] workspaces [{}] inputs [{}]",
            targets.files.len(),
            dirs.join(" "),
            units.join(" "),
            workspaces.join(" "),
            inputs.join(" ")
        );
    }
    Exit::Clean
}

/// `edge <consumer> <dependency> kind <kind> from [<origin>...]` for
/// every edge of the graph, with ` ordering <order>` where a binding
/// orders delivery.
pub(crate) fn edges(session: &Session<'_>) -> Exit {
    let graph = match session.mapped() {
        Ok(found) => &found.graph,
        Err(failure) => return failure.into(),
    };
    for edge in graph.edges() {
        let origins: Vec<String> = edge.origins.iter().map(ToString::to_string).collect();
        let ordering = edge
            .ordering
            .as_ref()
            .map(|order| format!(" ordering {order}"))
            .unwrap_or_default();
        outln!(
            "edge {} {} kind {} from [{}]{ordering}",
            edge.consumer,
            edge.dependency,
            edge.kind,
            origins.join(" ")
        );
    }
    Exit::Clean
}

/// `document <family> <date|-> <identity|-> <path>` for every document
/// the changelog index holds, rewrite records among them, in path
/// order; then `family <family> documents=<n>` for every family.
pub(crate) fn changelog(session: &Session<'_>) -> Exit {
    let (root, index) = match session
        .root()
        .and_then(|root| Ok((root, vet::indexed(session)?)))
    {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    for entry in index.entries() {
        let identity = match entry.identity() {
            Some(Identity::Slug(slug)) => slug.clone(),
            Some(Identity::Release { line, version }) => format!("{line}@{version}"),
            Some(Identity::Notes {
                line,
                version,
                unit,
            }) => format!("{line}@{version}:{unit}"),
            _ => "-".to_owned(),
        };
        outln!(
            "document {} {} {identity} {}",
            entry.family().as_str(),
            entry.date().unwrap_or("-"),
            paths::shown(root, entry.path())
        );
    }
    for family in Family::ALL {
        outln!(
            "family {} documents={}",
            family.as_str(),
            index.family(family).count()
        );
    }
    Exit::Clean
}

/// `line <line> releases [<version>...]` for every line with a release
/// record, its versions newest first: by date directory, then by
/// version within a day. Then `release <line> <version> date <date>
/// channel <channel> sealed <commit|-> <path>` for each record, in the
/// same order.
pub(crate) fn releases(session: &Session<'_>) -> Exit {
    let (root, releases) = match session
        .root()
        .and_then(|root| Ok((root, &session.changelog()?.releases)))
    {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    for (line, records) in releases.lines() {
        let versions: Vec<&str> = records.iter().map(|record| record.version()).collect();
        outln!("line {line} releases [{}]", versions.join(" "));
    }
    for (line, records) in releases.lines() {
        for record in records {
            outln!(
                "release {line} {} date {} channel {} sealed {} {}",
                record.version(),
                record.date(),
                record.channel(),
                record.sealed().unwrap_or("-"),
                paths::shown(root, record.path())
            );
        }
    }
    Exit::Clean
}
