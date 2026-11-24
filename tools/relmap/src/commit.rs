//! `relmap commit check|policy`, for a tool that makes commits: judge
//! a message and identities before staging, as the hooks would, or
//! state the policy to compose them from. Writes nothing.

use std::io::Read as _;
use std::path::PathBuf;

use run_model::commits::{Identity, Reach, Role};
use serde_json::{Value, json};

use crate::Exit;
use crate::paths;
use crate::vet;

/// The map's declarations, or the exit when the root cannot be opened
/// or the map read.
fn declared(root: Option<PathBuf>) -> Result<(PathBuf, run_model::Declarations), Exit> {
    let root = paths::open_root(root.as_deref())?;
    match vet::declarations(&root) {
        Some(declared) => Ok((root, declared)),
        None => {
            eprintln!(
                "relmap: the map under {} cannot be read; relmap vet map says why",
                root.display()
            );
            Err(Exit::Findings)
        }
    }
}

fn problem_json(subject: &str, problem: &run_model::commits::Problem) -> Value {
    json!({
        "code": problem.code.code(),
        "name": problem.code.label(),
        "subject": subject,
        "message": problem.message,
    })
}

/// `relmap commit check`: the message in `message` (`-` for standard
/// input), if given, against the policy and the scan in effect for the
/// commit being made; the author and committer, `Name <email>` or else
/// the ones git would use, against the identity lists in effect. Exit 0
/// when everything holds, 1 when anything does not, 2 when the message
/// cannot be read.
pub(crate) fn check(
    root: Option<PathBuf>,
    message: Option<String>,
    author: Option<String>,
    committer: Option<String>,
    as_json: bool,
) -> Exit {
    let (root, declared) = match declared(root) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    let mut problems: Vec<(&str, run_model::commits::Problem)> = Vec::new();
    let mut message_checked = false;
    if let Some(file) = &message {
        let read = if file == "-" {
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map(|_| bytes)
        } else {
            std::fs::read(file)
        };
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("relmap: cannot read the message {file}: {error}");
                return Exit::Usage;
            }
        };
        if let Some(found) = crate::run::message_problems(&declared, &bytes) {
            message_checked = true;
            problems.extend(found.into_iter().map(|problem| ("message", problem)));
        }
    }
    let mut identities = serde_json::Map::new();
    for (role, given, key) in [
        (Role::Author, &author, "author"),
        (Role::Committer, &committer, "committer"),
    ] {
        let listed = run_model::commits::identities(&declared, role, Reach::Commit);
        if listed.is_empty() {
            identities.insert(key.to_owned(), Value::Null);
            continue;
        }
        let ident = match given {
            Some(ident) => ident.clone(),
            None => crate::run::pending_ident(&root, role),
        };
        let (name, email) = run_model::commits::parse_ident(&ident);
        let found = crate::run::identity_problems(&declared, role, &ident);
        identities.insert(
            key.to_owned(),
            json!({ "name": name, "email": email, "named": found.is_empty() }),
        );
        problems.extend(found.into_iter().map(|(_, problem)| (key, problem)));
    }
    let ok = problems.is_empty();
    if as_json {
        let document = json!({
            "verb": "commit check",
            "ok": ok,
            "message": message.as_ref().map(|_| json!({ "checked": message_checked })),
            "author": identities.remove("author").unwrap_or(Value::Null),
            "committer": identities.remove("committer").unwrap_or(Value::Null),
            "problems": problems
                .iter()
                .map(|(subject, problem)| problem_json(subject, problem))
                .collect::<Vec<_>>(),
        });
        println!("{document}");
    } else {
        for (subject, problem) in &problems {
            let at = match (*subject, &message) {
                ("message", Some(file)) => file.clone(),
                _ => "map".to_owned(),
            };
            eprintln!(
                "{}",
                diagnostics::render(
                    problem.code.level(),
                    problem.code,
                    &problem.message,
                    &at,
                    None
                )
            );
        }
        if ok {
            println!("ok: commit check");
        } else {
            println!("failed: commit check problems={}", problems.len());
        }
    }
    if ok { Exit::Clean } else { Exit::Findings }
}

fn identity_json(identity: &Identity) -> Value {
    json!({
        "layer": if identity.local { "map.local" } else { "map" },
        "name": identity.name,
        "emails": identity.emails,
        "until": identity.until,
    })
}

/// `relmap commit policy`: what the map declares for the commit being
/// made, both layers read: the message's rules, the trailers, the
/// identity lists and the scan's patterns, by name.
pub(crate) fn policy(root: Option<PathBuf>, as_json: bool) -> Exit {
    let (_, declared) = match declared(root) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    let policy = run_model::commits::policy(&declared, Reach::Commit);
    let authors = run_model::commits::identities(&declared, Role::Author, Reach::Commit);
    let committers = run_model::commits::identities(&declared, Role::Committer, Reach::Commit);
    let scan: Vec<String> = run_model::scan::policy(&declared)
        .map(|scan| {
            let mut labels: Vec<String> =
                scan.rules.iter().map(|rule| rule.label.clone()).collect();
            labels.dedup();
            labels
        })
        .unwrap_or_default();
    let message = policy.as_ref().map(|policy| {
        let forms = |forms: &[run_model::commits::Form]| -> Vec<Value> {
            forms
                .iter()
                .map(|form| json!({ "regex": form.pattern, "about": form.about }))
                .collect()
        };
        json!({
            "style": if policy.conventional { Some("conventional") } else { None },
            "types": match (policy.conventional, policy.open_types) {
                (false, _) => None,
                (true, true) => Some(vec![run_model::commits::OPEN.to_owned()]),
                (true, false) => Some(policy.types.clone()),
            },
            "scopes": policy.scopes,
            "subjects": forms(&policy.subjects),
            "refuse_subjects": forms(&policy.refusals),
            "max_subject": policy.max_subject,
            "body": policy.body,
            "trailers": policy.trailers,
            "require_trailers": policy.required,
            "forbid_trailers": policy.forbidden,
            "trailer_values": policy.values.iter().map(|named| json!({
                "key": named.key,
                "values": named.values,
                "layer": if named.local { "map.local" } else { "map" },
            })).collect::<Vec<_>>(),
            "floor": policy.floor,
        })
    });
    if as_json {
        let document = json!({
            "verb": "commit policy",
            "message": message,
            "authors": authors.iter().map(identity_json).collect::<Vec<_>>(),
            "committers": committers.iter().map(identity_json).collect::<Vec<_>>(),
            "scan": scan,
        });
        println!("{document}");
        return Exit::Clean;
    }
    match &policy {
        None => println!("message: no policy"),
        Some(policy) => {
            if policy.conventional && policy.open_types {
                println!("style conventional types={}", run_model::commits::OPEN);
            } else if policy.conventional {
                println!("style conventional types={}", policy.types.join(","));
            }
            if !policy.scopes.is_empty() {
                println!("scopes {}", policy.scopes.join(","));
            }
            for form in &policy.subjects {
                println!("subject /{}/", form.pattern);
            }
            for form in &policy.refusals {
                println!("refuse-subject /{}/", form.pattern);
            }
            if let Some(max) = policy.max_subject {
                println!("max-subject {max}");
            }
            println!("body {}", policy.body);
            println!("trailers {}", policy.trailers);
            for key in &policy.required {
                println!("require-trailer {key}");
            }
            for key in &policy.forbidden {
                println!("forbid-trailer {key}");
            }
            for named in &policy.values {
                println!(
                    "trailer {} values={} layer={}",
                    named.key,
                    named.values.len(),
                    if named.local { "map.local" } else { "map" }
                );
            }
            if let Some(floor) = &policy.floor {
                println!("floor {floor}");
            }
        }
    }
    for (word, list) in [("author", &authors), ("committer", &committers)] {
        for identity in list {
            println!(
                "{word} {} layer={}",
                identity.shown(),
                if identity.local { "map.local" } else { "map" }
            );
        }
    }
    if !scan.is_empty() {
        println!("scan {}", scan.join(","));
    }
    Exit::Clean
}
