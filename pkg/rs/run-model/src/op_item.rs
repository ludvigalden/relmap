//! 1Password references read an item at a time: each field is taken
//! from the item's JSON only where `op read` would print the same.

/// A reference split into its group and the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub vault: String,
    pub item: String,
    pub section: Option<String>,
    pub field: String,
    /// The reference as written.
    pub written: String,
}

impl Reference {
    /// The group a reference is read with: its vault and item, folded
    /// to lower case, as 1Password matches them.
    pub fn group(&self) -> (String, String) {
        (self.vault.to_lowercase(), self.item.to_lowercase())
    }

    /// How the group is shown: `op://VAULT/ITEM`.
    pub fn group_label(&self) -> String {
        format!("op://{}/{}", self.vault, self.item)
    }
}

/// Splits a secret reference; `None` for one an item cannot settle: no
/// `op://`, a query, or other than three or four parts.
pub fn parse(reference: &str) -> Option<Reference> {
    let rest = reference.strip_prefix("op://")?;
    if rest.contains('?') || rest.contains('$') {
        return None;
    }
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.iter().any(|part| part.trim().is_empty()) {
        return None;
    }
    let (vault, item, section, field) = match parts.as_slice() {
        [vault, item, field] => (vault, item, None, field),
        [vault, item, section, field] => (vault, item, Some(section.to_string()), field),
        _ => return None,
    };
    Some(Reference {
        vault: vault.to_string(),
        item: item.to_string(),
        section,
        field: field.to_string(),
        written: reference.to_owned(),
    })
}

/// What an item's JSON says of a reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// The field's value, as `op read` prints it.
    Found(String),
    /// The item holds no such field, nor a file of that name: `op read`
    /// fails on it too.
    Absent(String),
    /// The item does not settle it: `op read` does.
    Undecided,
}

/// The kinds of field whose JSON value is what `op read` prints.
const PLAIN: &[&str] = &["STRING", "CONCEALED", "EMAIL", "URL", "PHONE"];

/// Looks `reference` up in `item`, the JSON `op item get --format json`
/// printed.
pub fn lookup(item: &serde_json::Value, reference: &Reference) -> Lookup {
    let fields: &[serde_json::Value] = item
        .get("fields")
        .and_then(serde_json::Value::as_array)
        .map_or(&[], Vec::as_slice);
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let text = |value: &serde_json::Value, key: &str| -> Option<String> {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let names = |value: &serde_json::Value, wanted: &str| {
        text(value, "id").is_some_and(|id| same(&id, wanted))
            || text(value, "label").is_some_and(|label| same(&label, wanted))
    };
    // The field 1Password itself names by this reference.
    let canonical: Vec<&serde_json::Value> = fields
        .iter()
        .filter(|field| text(field, "reference").is_some_and(|at| same(&at, &reference.written)))
        .collect();
    let candidates: Vec<&serde_json::Value> = if canonical.len() == 1 {
        canonical
    } else {
        fields
            .iter()
            .filter(|field| names(field, &reference.field))
            .filter(|field| match &reference.section {
                Some(wanted) => section_of(field).is_some_and(|section| names(section, wanted)),
                None => true,
            })
            .collect()
    };
    let files = item
        .get("files")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|files| {
            files.iter().any(|file| {
                text(file, "name").is_some_and(|name| same(&name, &reference.field))
                    || text(file, "id").is_some_and(|id| same(&id, &reference.field))
            })
        });
    match candidates.as_slice() {
        [] if files => Lookup::Undecided,
        [] => Lookup::Absent(format!(
            "{} holds no field {}",
            reference.group_label(),
            match &reference.section {
                Some(section) => format!("{section}/{}", reference.field),
                None => reference.field.clone(),
            }
        )),
        [field] => {
            let canonical =
                text(field, "reference").is_some_and(|at| same(&at, &reference.written));
            // A field in a section the reference does not name: whether
            // `op read` finds it there is op's to say.
            if reference.section.is_none() && section_of(field).is_some() && !canonical {
                return Lookup::Undecided;
            }
            let kind = text(field, "type").unwrap_or_else(|| "STRING".to_owned());
            if !PLAIN.contains(&kind.as_str()) {
                return Lookup::Undecided;
            }
            match field.get("value") {
                None | Some(serde_json::Value::Null) => Lookup::Found(String::new()),
                Some(serde_json::Value::String(value)) => Lookup::Found(value.clone()),
                Some(_) => Lookup::Undecided,
            }
        }
        _ => Lookup::Undecided,
    }
}

fn section_of(field: &serde_json::Value) -> Option<&serde_json::Value> {
    field.get("section").filter(|section| !section.is_null())
}

/// Whether what `op item get` said on failing means the item is not
/// there: every reference to it then fails as `op read` would.
pub fn absent_item(stderr: &str) -> bool {
    let said = stderr.to_lowercase();
    said.contains("isn't an item") || said.contains("is not an item") || said.contains("no item")
}
