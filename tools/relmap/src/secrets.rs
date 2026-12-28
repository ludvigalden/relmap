//! `relmap list secrets`: each secret name, its sources in order and
//! the actions receiving it, read from the map's documents alone; no
//! source runs.
use std::collections::BTreeMap;

use run_model::secret::{self, From};
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::session::Session;
use crate::vet;

/// The version of the JSON document.
const SCHEMA: u32 = 1;

/// One action's use of a secret.
struct Use {
    action: String,
    optional: bool,
    /// The action is in effect (on, or opt-in), not disabled.
    enabled: bool,
}

/// One line, or one object of the JSON document, per name, sorted.
pub(crate) fn run(session: &Session<'_>, json: bool) -> Exit {
    let vet::Documents {
        catalog,
        declared,
        local,
        ..
    } = match vet::documents_of(session) {
        Ok(documents) => documents,
        Err(failure) => return failure.into(),
    };
    let decls = run_model::convert::decls(&declared, &catalog);
    let mut uses: BTreeMap<String, Vec<Use>> = decls
        .secrets
        .bindings
        .keys()
        .map(|name| (name.clone(), Vec::new()))
        .collect();
    for (action, resolved) in &decls.actions {
        for used in &resolved.action.secrets {
            uses.entry(used.name.clone()).or_default().push(Use {
                action: action.clone(),
                optional: used.optional,
                enabled: !resolved.disabled,
            });
        }
    }
    let mut objects = Vec::new();
    for (name, uses) in &uses {
        // A pattern takes every variable of the caller it matches, from
        // the environment alone.
        let froms = if secret::is_pattern(name) {
            vec![From::Env]
        } else {
            decls.secrets.sources_of(name)
        };
        if json {
            objects.push(object(name, &froms, uses));
        } else {
            outln!("{}", line(name, &froms, uses));
        }
    }
    if json {
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("query".into(), json!("list secrets"));
        document.insert("secrets".into(), Value::Array(objects));
        document.insert(
            "map_local".into(),
            if local.is_empty() {
                Value::Null
            } else {
                json!(local)
            },
        );
        if let Err(exit) = vet::print_document(&Value::Object(document)) {
            return exit;
        }
    }
    Exit::Clean
}

/// `secret NAME from [SOURCE...] actions [ACTION...]`, an action that
/// receives it as optional marked `?`, a disabled one `!`.
fn line(name: &str, froms: &[From], uses: &[Use]) -> String {
    let froms: Vec<String> = froms
        .iter()
        .map(|from| match from {
            From::Env => "env".to_owned(),
            From::Source { source, .. } => source.clone(),
            From::Dotenv(_) => "dotenv".to_owned(),
            From::Helper(_) => "helper".to_owned(),
        })
        .collect();
    let actions: Vec<String> = uses
        .iter()
        .map(|used| {
            format!(
                "{}{}{}",
                used.action,
                if used.optional { "?" } else { "" },
                if used.enabled { "" } else { "!" }
            )
        })
        .collect();
    format!(
        "secret {name} from [{}] actions [{}]{}",
        froms.join(" "),
        actions.join(" "),
        if secret::is_pattern(name) {
            " pattern"
        } else {
            ""
        }
    )
}

/// `{"name","pattern","from","actions"}`; a source carries its
/// arguments as the binding writes them (`{"ref":"op://…"}` for
/// `security.op`).
fn object(name: &str, froms: &[From], uses: &[Use]) -> Value {
    let froms: Vec<Value> = froms
        .iter()
        .map(|from| match from {
            From::Env => json!({"kind": "env"}),
            From::Dotenv(path) => json!({"kind": "dotenv", "path": path}),
            From::Helper(argv) => json!({"kind": "helper", "argv": argv}),
            From::Source { source, args } => {
                let args: Map<String, Value> = args
                    .iter()
                    .map(|(arg, value)| (arg.clone(), json!(value)))
                    .collect();
                json!({"kind": "source", "source": source, "args": args})
            }
        })
        .collect();
    let actions: Vec<Value> = uses
        .iter()
        .map(
            |used| json!({"name": used.action, "optional": used.optional, "enabled": used.enabled}),
        )
        .collect();
    json!({
        "name": name,
        "pattern": secret::is_pattern(name),
        "from": froms,
        "actions": actions,
    })
}
