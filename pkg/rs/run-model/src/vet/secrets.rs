//! What the schema cannot say about credentials: usable sources,
//! bindings that reach one, no value on a command line, no committed
//! dotenv, and no unlabelled need in a check or test.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{ActionKind, BatchKind, ReleaseInput, SecretFrom, SecretSource, SourceFormat};
use map_model::Site;

use super::{Vet, placeholders};
use crate::convert::source_ref;
use crate::declared::{EffectiveAction, Layer, State};

/// The placeholders a source's command, release and environment expand
/// beside `{arg.NAME}` and `{var.NAME}`.
const SOURCE_PLACEHOLDERS: &[&str] = &["name", "repo"];

impl Vet<'_> {
    pub(super) fn secrets(&mut self, effective: &[EffectiveAction]) {
        let declared = self.declared;
        for (name, source) in declared.secret_sources() {
            self.source(name, &source.value, &source.site);
        }
        self.bindings();
        for action in effective {
            let Some(site) = declared
                .declared_action(&action.name)
                .map(|declared| declared.site.clone())
            else {
                continue;
            };
            self.action_secrets(action, &site);
        }
    }

    fn source(&mut self, name: &str, source: &SecretSource, site: &Site) {
        let what = format!("secret-source {name}");
        let mut problems: Vec<String> = Vec::new();
        if source.name.as_str() == "env" {
            problems.push(
                "is named env, which a binding reads as the caller's environment; name it otherwise"
                    .to_owned(),
            );
        }
        if source.name.as_str() == "helper" {
            problems.push(
                "is named helper, which a binding reads as a credential helper it runs; name it otherwise"
                    .to_owned(),
            );
        }
        if let Some(positional) = &source.positional {
            let positional = positional.as_str();
            if !Self::source_args(source).contains(positional) {
                problems.push(format!(
                    "names positional {positional}, which its command does not read; write {{arg.{positional}}} where the value goes"
                ));
            }
        }
        let json = source.run.format == SourceFormat::Json;
        if json && source.run.value.is_none() {
            problems.push(
                "reads JSON and says not where the value is; write value \"/POINTER\"".to_owned(),
            );
        }
        if !json && (source.run.value.is_some() || source.run.handle.is_some()) {
            problems.push(format!(
                "writes value or handle, which only format json reads; its format is {}",
                source.run.format.member()
            ));
        }
        if !json && source.expires.is_some() {
            problems.push(format!(
                "writes expires, which only format json reads; its format is {}",
                source.run.format.member()
            ));
        }
        if let Some(release) = &source.release
            && release.stdin == Some(ReleaseInput::Value)
            && source.run.format == SourceFormat::Dotenv
        {
            problems.push(
                "releases by its value, which a dotenv source does not have one of; release by nothing, or read value or json"
                    .to_owned(),
            );
        }
        if let Some(release) = &source.release
            && release.stdin == Some(ReleaseInput::Handle)
            && source.run.handle.is_none()
        {
            problems.push(
                "releases by its handle and says not where the handle is; write handle \"/POINTER\""
                    .to_owned(),
            );
        }
        if let Some(batch) = &source.batch {
            if source.positional.is_none() {
                problems.push(format!(
                    "batches its bindings ({}), which it groups by its positional arg; it names none",
                    batch.kind.member()
                ));
            }
            if source.run.format != SourceFormat::Value {
                problems.push(format!(
                    "batches its bindings, which only a source of format value does; its format is {}",
                    source.run.format.member()
                ));
            }
            if source.release.is_some() {
                problems.push(
                    "batches its bindings and releases what it yields; a batch reads a group once for the whole run, so it releases nothing"
                        .to_owned(),
                );
            }
        }
        for problem in problems {
            self.report(
                &diagnostics::SECRET_DECLARATION,
                format!("{what} {problem}"),
                site,
            );
        }
        let vars: BTreeSet<&str> = source.vars.keys().map(|var| var.as_str()).collect();
        let mut texts: Vec<(String, String)> = Vec::new();
        texts.push((
            format!("the command of {what}"),
            source.run.program.as_str().to_owned(),
        ));
        for arg in &source.run.args {
            texts.push((format!("the command of {what}"), arg.as_str().to_owned()));
        }
        if let Some(release) = &source.release {
            texts.push((
                format!("the release of {what}"),
                release.program.as_str().to_owned(),
            ));
            for arg in &release.args {
                texts.push((format!("the release of {what}"), arg.as_str().to_owned()));
            }
        }
        for (key, value) in &source.env {
            texts.push((format!("env {key} of {what}"), value.value.clone()));
        }
        let mut batch_keys: &[&str] = &[];
        if let Some(batch) = &source.batch {
            batch_keys = match batch.kind {
                BatchKind::OpItem => &["vault", "item"],
            };
            texts.push((
                format!("the batch of {what}"),
                batch.program.as_str().to_owned(),
            ));
            for arg in &batch.args {
                texts.push((format!("the batch of {what}"), arg.as_str().to_owned()));
            }
        }
        for (place, text) in texts {
            for placeholder in placeholders(&text) {
                if let Some(secret) = placeholder
                    .strip_prefix("secret.")
                    .or_else(|| placeholder.strip_prefix("env."))
                {
                    self.report(
                        &diagnostics::SECRET_IN_ARGV,
                        format!(
                            "{place} uses {{{placeholder}}}, which would put the value of {secret} into a command line; a source reads its own credentials from its environment"
                        ),
                        site,
                    );
                    continue;
                }
                let in_batch = place.starts_with("the batch of ");
                let known = if in_batch {
                    placeholder == "repo"
                        || placeholder
                            .strip_prefix("var.")
                            .is_some_and(|var| vars.contains(var))
                        || placeholder
                            .strip_prefix("batch.")
                            .is_some_and(|key| batch_keys.contains(&key))
                } else {
                    SOURCE_PLACEHOLDERS.contains(&placeholder)
                        || placeholder
                            .strip_prefix("arg.")
                            .is_some_and(|arg| !arg.is_empty() && !arg.contains('.'))
                        || placeholder
                            .strip_prefix("var.")
                            .is_some_and(|var| vars.contains(var))
                };
                if !known {
                    let reason = if placeholder.starts_with("var.")
                        && !vars.contains(&placeholder[4..])
                    {
                        "names no var the source declares".to_owned()
                    } else if in_batch {
                        format!(
                            "names nothing a batch expands; it expands {{repo}}, {{var.NAME}} and {}",
                            batch_keys
                                .iter()
                                .map(|key| format!("{{batch.{key}}}"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    } else {
                        "names nothing a source expands; it expands {name}, {repo}, {arg.NAME} and {var.NAME}".to_owned()
                    };
                    self.report(
                        &diagnostics::UNKNOWN_PLACEHOLDER,
                        format!("{place} uses {{{placeholder}}}, which {reason}"),
                        site,
                    );
                }
            }
        }
    }

    /// The `{arg.NAME}` a source's command, release and environment use.
    fn source_args(source: &SecretSource) -> BTreeSet<String> {
        let mut texts: Vec<&str> = vec![source.run.program.as_str()];
        texts.extend(source.run.args.iter().map(|arg| arg.as_str()));
        if let Some(release) = &source.release {
            texts.push(release.program.as_str());
            texts.extend(release.args.iter().map(|arg| arg.as_str()));
        }
        texts.extend(source.env.values().map(|value| value.value.as_str()));
        texts
            .into_iter()
            .flat_map(placeholders)
            .filter_map(|placeholder| placeholder.strip_prefix("arg."))
            .map(str::to_owned)
            .collect()
    }

    fn bindings(&mut self) {
        let declared = self.declared;
        let mut seen: BTreeMap<(Layer, String), Site> = BTreeMap::new();
        for (layer, binding) in declared.bindings() {
            let site = &binding.site;
            let value = &binding.value;
            let name = value.name.as_str();
            if let Some(first) = seen.insert((layer, name.to_owned()), site.clone()) {
                self.findings.push(
                    map_model::Finding::new(
                        &diagnostics::SECRET_DECLARATION,
                        format!(
                            "secret {name} is bound twice in {}; one binding per name and layer",
                            if layer == Layer::Local {
                                "map.local"
                            } else {
                                "the map"
                            }
                        ),
                        site.clone(),
                    )
                    .with_earlier(first),
                );
            }
            if value.sources.is_empty() {
                self.report(
                    &diagnostics::SECRET_DECLARATION,
                    format!("secret {name} names no source; write from env, from SOURCE or dotenv \"FILE\""),
                    site,
                );
            }
            let own = value.namespace.as_str();
            for from in &value.sources {
                match from {
                    SecretFrom::From(used) => {
                        let named = used.source.as_str();
                        if used.value.as_deref().is_some_and(|value| {
                            value.contains("{secret.") || value.contains("{env.")
                        }) {
                            self.report(
                                &diagnostics::SECRET_IN_ARGV,
                                format!(
                                    "the value of secret {name} after {named} names a value; it is written as it is, and a source reads credentials from its environment"
                                ),
                                site,
                            );
                        }
                        for (arg, given) in &used.args {
                            if given.value.contains("{secret.") || given.value.contains("{env.") {
                                self.report(
                                    &diagnostics::SECRET_IN_ARGV,
                                    format!(
                                        "arg {arg} of secret {name} names a value; an argument is written as it is, and a source reads credentials from its environment"
                                    ),
                                    site,
                                );
                            }
                        }
                        if named == "helper" {
                            if used.value.is_none() {
                                self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!("secret {name} reads from helper and names no program; write from helper \"PROGRAM\" \"ARG\"…"),
                                    site,
                                );
                            }
                            if !used.args.is_empty() {
                                self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!("secret {name} gives helper an arg NAME; a helper's arguments are written after its program"),
                                    site,
                                );
                            }
                            continue;
                        }
                        if !used.helper_args.is_empty() {
                            let reference = if named == "env" {
                                named.to_owned()
                            } else {
                                source_ref(own, named)
                            };
                            self.report(
                                &diagnostics::SECRET_DECLARATION,
                                format!(
                                    "secret {name} gives {reference} more than one value after its name; only from helper takes arguments"
                                ),
                                site,
                            );
                        }
                        if named == "env" {
                            if used.value.is_some() {
                                self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!("secret {name} gives env a value, which the caller's environment does not take"),
                                    site,
                                );
                            }
                            if !used.args.is_empty() {
                                self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!("secret {name} gives env an arg, which the caller's environment does not take"),
                                    site,
                                );
                            }
                            continue;
                        }
                        let reference = source_ref(own, named);
                        let Some(source) = declared.secret_source(&reference) else {
                            self.report(
                                &diagnostics::SECRET_DECLARATION,
                                format!(
                                    "secret {name} reads from {named}, which names no secret source the map declares or imports"
                                ),
                                site,
                            );
                            continue;
                        };
                        let source = &source.value;
                        // The positional value stands for the arg the source
                        // names; it counts as given below.
                        let positional = source.positional.as_ref().map(|arg| arg.as_str());
                        if used.value.is_some() {
                            match positional {
                                None => self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!(
                                        "secret {name} gives {reference} a value after its name, but {reference} names no positional arg; write arg NAME \"VALUE\""
                                    ),
                                    site,
                                ),
                                Some(arg) if used.args.keys().any(|given| given.as_str() == arg) => self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!(
                                        "secret {name} gives {reference} arg {arg} twice: after its name and as arg {arg}"
                                    ),
                                    site,
                                ),
                                Some(_) => {}
                            }
                        }
                        let given_positional =
                            |arg: &str| used.value.is_some() && positional == Some(arg);
                        let used_args = Self::source_args(source);
                        let vars: BTreeSet<String> = source
                            .vars
                            .keys()
                            .map(|var| var.as_str().to_owned())
                            .collect();
                        for arg in used.args.keys() {
                            let arg = arg.as_str();
                            if !used_args.contains(arg) && !vars.contains(arg) {
                                self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!(
                                        "secret {name} gives {reference} arg {arg}, which it does not read"
                                    ),
                                    site,
                                );
                            }
                        }
                        for arg in &used_args {
                            if !used.args.keys().any(|given| given.as_str() == arg)
                                && !given_positional(arg)
                                && !vars.contains(arg)
                            {
                                self.report(
                                    &diagnostics::SECRET_DECLARATION,
                                    format!(
                                        "secret {name} reads from {reference}, which needs arg {arg}; write arg {arg} \"VALUE\""
                                    ),
                                    site,
                                );
                            }
                        }
                    }
                    SecretFrom::Dotenv(dotenv) => self.dotenv(name, &dotenv.path, site),
                }
            }
        }
    }

    /// A dotenv file inside the repository must be one git ignores.
    fn dotenv(&mut self, name: &str, path: &str, site: &Site) {
        if path.starts_with("~/") {
            return;
        }
        let root = std::fs::canonicalize(self.root).unwrap_or_else(|_| self.root.to_path_buf());
        let relative = if std::path::Path::new(path).is_absolute() {
            match std::path::Path::new(path).strip_prefix(&root) {
                Ok(inside) => inside.to_string_lossy().into_owned(),
                Err(_) => return,
            }
        } else {
            let normal = std::path::Path::new(path)
                .components()
                .filter(|part| !matches!(part, std::path::Component::CurDir))
                .collect::<std::path::PathBuf>();
            if normal
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                // Leaves the repository only if it climbs above it.
                let joined = root.join(&normal);
                let resolved = joined
                    .parent()
                    .and_then(|dir| std::fs::canonicalize(dir).ok())
                    .map(|dir| dir.join(joined.file_name().unwrap_or_default()));
                match resolved {
                    Some(resolved) => match resolved.strip_prefix(&root) {
                        Ok(inside) => inside.to_string_lossy().into_owned(),
                        Err(_) => return,
                    },
                    None => return,
                }
            } else {
                normal.to_string_lossy().into_owned()
            }
        };
        let ignored = map_model::git_ignores(&root, &relative).unwrap_or(false);
        if !ignored {
            self.report(
                &diagnostics::DOTENV_NOT_IGNORED,
                format!(
                    "dotenv \"{path}\" of {name} lies in the repository and git does not ignore it; ignore it or keep it outside the repository"
                ),
                site,
            );
        }
    }

    fn action_secrets(&mut self, effective: &EffectiveAction, site: &Site) {
        let name = effective.name.as_str();
        let action = &effective.action;
        let mut names: BTreeSet<&str> = BTreeSet::new();
        for use_ in &action.secrets {
            let secret = use_.name.as_str();
            if crate::secret::is_pattern(secret) && !use_.optional {
                self.report(
                    &diagnostics::SECRET_DECLARATION,
                    format!(
                        "action {name} declares the pattern {secret} as a required secret; a pattern passes whichever variables of the caller match it, so it is optional: write optional #true"
                    ),
                    site,
                );
            }
            if !names.insert(secret) {
                self.report(
                    &diagnostics::SECRET_DECLARATION,
                    format!("action {name} declares secret {secret} twice"),
                    site,
                );
            }
            if action.env.keys().any(|key| key.as_str() == secret)
                || self.declared.env().any(|(key, _)| key == secret)
            {
                self.report(
                    &diagnostics::SECRET_DECLARATION,
                    format!(
                        "action {name} receives secret {secret}, which an env of the action or the map also sets; a secret's value comes from its sources alone"
                    ),
                    site,
                );
            }
        }
        // A form's `secrets` names secrets its action receives: a name
        // it does not is a misspelling the form would quietly go without.
        let forms = [
            ("check", &action.check),
            ("fix", &action.fix),
            ("run", &action.run),
            ("probe", &action.probe),
            ("plan", &action.plan),
            ("apply", &action.apply),
            ("drift", &action.drift),
            ("destroy", &action.destroy),
        ];
        for (form, invocation) in forms {
            let Some(selected) = invocation.as_ref().and_then(|form| form.secrets.as_ref()) else {
                continue;
            };
            for named in &selected.names {
                let named = named.as_str();
                if !names
                    .iter()
                    .any(|secret| crate::secret::name_matches(named, secret))
                {
                    self.report(
                        &diagnostics::SECRET_DECLARATION,
                        format!(
                            "the {form} form of action {name} receives secret {named}, which the action does not receive; name one of its secrets, or declare it on the action"
                        ),
                        site,
                    );
                }
            }
        }
        // The names a shell in the command line could expand to a
        // value: the action's secrets given as values (a file's path is
        // no value), and what its tool reads credentials from.
        let mut shell: BTreeSet<String> = action
            .secrets
            .iter()
            .filter(|secret| secret.r#as != map_kdl::types::SecretDelivery::File)
            .map(|secret| secret.name.as_str().to_owned())
            .collect();
        if let Some(tool) = action
            .tool
            .as_ref()
            .and_then(|tool| self.declared.tool(tool.written()))
        {
            shell.extend(
                tool.tool
                    .secret_names
                    .iter()
                    .map(|name| name.as_str().to_owned()),
            );
        }
        let mut argv: Vec<(String, &str)> = Vec::new();
        for (form, invocation) in [
            ("check", &action.check),
            ("fix", &action.fix),
            ("run", &action.run),
        ] {
            if let Some(invocation) = invocation {
                argv.push((
                    format!("the {form} form of {name}"),
                    invocation.program.as_str(),
                ));
                for arg in &invocation.args {
                    argv.push((format!("the {form} form of {name}"), arg.as_str()));
                }
            }
        }
        for arg in &action.member {
            argv.push((format!("member of {name}"), arg.as_str()));
        }
        for group in &action.args {
            for arg in &group.args {
                argv.push((format!("args {} of {name}", group.name), arg.as_str()));
            }
        }
        for (place, text) in argv {
            for secret in &shell {
                if expands(text, secret) {
                    self.report(
                        &diagnostics::SECRET_IN_ARGV,
                        format!(
                            "{place} expands ${secret} in a shell, which would put its value into a command line; let the tool read it from its environment"
                        ),
                        site,
                    );
                }
            }
        }
        let required = action.secrets.iter().find(|secret| !secret.optional);
        if let Some(required) = required
            && matches!(
                action.kind,
                ActionKind::Generate
                    | ActionKind::Typecheck
                    | ActionKind::Format
                    | ActionKind::Lint
                    | ActionKind::Test
            )
            && action.labels.is_empty()
            && self.declared.state(name) == Some(State::On)
        {
            self.report(
                &diagnostics::SECRET_WITHOUT_LABEL,
                format!(
                    "{name} requires {} and carries no label; give it a label so that only a run that asks for it needs credentials",
                    required.name
                ),
                site,
            );
        }
    }
}

/// Whether `text` expands the variable `name` the way a shell does:
/// `$NAME` not followed by a name character, or `${NAME…}`.
fn expands(text: &str, name: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(at) = text[from..].find('$') {
        let start = from + at + 1;
        let rest = &text[start..];
        if let Some(braced) = rest.strip_prefix('{') {
            if braced.starts_with(name)
                && braced[name.len()..]
                    .chars()
                    .next()
                    .is_some_and(|next| !(next.is_ascii_alphanumeric() || next == '_'))
            {
                return true;
            }
        } else if rest.starts_with(name)
            && bytes
                .get(start + name.len())
                .is_none_or(|next| !(next.is_ascii_alphanumeric() || *next == b'_'))
        {
            return true;
        }
        from = start;
    }
    false
}
