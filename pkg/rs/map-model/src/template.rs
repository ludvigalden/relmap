//! Identity templates: `{name}` and `{name|filter|...}` placeholders
//! over a fixed set of variables. The map schema checks only the brace
//! shape; names and filters are checked here.

use std::collections::BTreeMap;

/// The variables a template may name. A known variable without a value
/// leaves the template unexpanded; any other name is an error.
const VARIABLES: &[&str] = &["component.id", "module-path", "path"];

/// The values a template is expanded with.
#[derive(Clone, Debug, Default)]
pub(crate) struct Vars(BTreeMap<&'static str, String>);

impl Vars {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn set(&mut self, name: &'static str, value: String) {
        self.0.insert(name, value);
    }
}

/// `template` with each placeholder replaced; `None` when a variable it
/// names has no value. An empty value drops the separator before it, so
/// a crate's root module is the crate itself and a module's root package
/// is the module itself.
pub(crate) fn expand(template: &str, vars: &Vars) -> Result<Option<String>, String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..]
            .find('}')
            .map(|at| open + at)
            .ok_or_else(|| "an opening brace is never closed".to_owned())?;
        let mut pipeline = rest[open + 1..close].split('|');
        let name = pipeline.next().unwrap_or_default();
        if !VARIABLES.contains(&name) {
            return Err(format!(
                "unknown variable {name}; known: {}",
                VARIABLES.join(", ")
            ));
        }
        let Some(value) = vars.0.get(name) else {
            return Ok(None);
        };
        let mut value = value.clone();
        for filter in pipeline {
            value = apply(filter, &value)?;
        }
        if value.is_empty() {
            let trimmed = out.trim_end_matches([':', '/']).len();
            out.truncate(trimmed);
        }
        out.push_str(&value);
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Ok(Some(out))
}

/// One filter over a value: `snake` spells a name as a Rust identifier
/// (`tern-ledger` to `tern_ledger`), `basename` keeps a path's last
/// segment.
fn apply(filter: &str, value: &str) -> Result<String, String> {
    match filter {
        "snake" => Ok(value
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect()),
        "basename" => Ok(value.rsplit('/').next().unwrap_or(value).to_owned()),
        other => Err(format!("unknown filter {other}; known: snake, basename")),
    }
}
