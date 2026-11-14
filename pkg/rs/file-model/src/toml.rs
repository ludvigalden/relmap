//! TOML: read into the value model in document order, rendered from it,
//! and edited in place: keys that differ are replaced with their
//! decoration (comments, spacing) kept, new keys added to the table that
//! holds them, removed keys taken out; every other line stays.

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table};

use crate::value::Value;

/// Reads a TOML document's value.
pub fn read(text: &str) -> Result<Value, String> {
    let document: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.to_string().trim().replace('\n', " "))?;
    Ok(table_value(document.as_table()))
}

fn table_value(table: &Table) -> Value {
    Value::Object(
        table
            .iter()
            .filter_map(|(key, item)| item_value(item).map(|value| (key.to_owned(), value)))
            .collect(),
    )
}

fn item_value(item: &Item) -> Option<Value> {
    match item {
        Item::None => None,
        Item::Value(value) => Some(value_of(value)),
        Item::Table(table) => Some(table_value(table)),
        Item::ArrayOfTables(tables) => Some(Value::Array(tables.iter().map(table_value).collect())),
    }
}

fn value_of(value: &toml_edit::Value) -> Value {
    match value {
        toml_edit::Value::String(text) => Value::String(text.value().clone()),
        toml_edit::Value::Integer(number) => Value::Integer(*number.value()),
        toml_edit::Value::Float(number) => Value::Float(*number.value()),
        toml_edit::Value::Boolean(flag) => Value::Bool(*flag.value()),
        toml_edit::Value::Datetime(when) => Value::Datetime(when.value().to_string()),
        toml_edit::Value::Array(items) => Value::Array(items.iter().map(value_of).collect()),
        toml_edit::Value::InlineTable(table) => Value::Object(
            table
                .iter()
                .map(|(key, value)| (key.to_owned(), value_of(value)))
                .collect(),
        ),
    }
}

/// Whether TOML can hold the value: it has no null.
fn holds_null(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some(String::new()),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(at, item)| holds_null(item).map(|path| format!("/{at}{path}"))),
        Value::Object(members) => members.iter().find_map(|(key, item)| {
            holds_null(item)
                .map(|path| format!("/{}{path}", key.replace('~', "~0").replace('/', "~1")))
        }),
        _ => None,
    }
}

/// `value` as a new TOML document, members in their order.
pub fn render(value: &Value) -> Result<String, String> {
    let Value::Object(members) = value else {
        return Err(format!("a TOML document is a table, not {}", value.kind()));
    };
    if let Some(at) = holds_null(value) {
        return Err(format!("TOML has no null, which {at} holds"));
    }
    let mut document = DocumentMut::new();
    apply_table(document.as_table_mut(), members);
    Ok(document.to_string())
}

/// `text` changed in place to hold `wanted`.
pub fn edit(text: &str, wanted: &Value) -> Result<String, String> {
    let Value::Object(members) = wanted else {
        return Err(format!("a TOML document is a table, not {}", wanted.kind()));
    };
    if let Some(at) = holds_null(wanted) {
        return Err(format!("TOML has no null, which {at} holds"));
    }
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.to_string().trim().replace('\n', " "))?;
    let was_empty = document.as_table().is_empty();
    apply_table(document.as_table_mut(), members);
    // A document that held only comments keeps them above what is
    // added, not below it.
    let trailing = document.trailing().as_str().unwrap_or_default().to_owned();
    if was_empty && !trailing.trim().is_empty() {
        let first = document
            .as_table()
            .iter()
            .next()
            .map(|(key, _)| key.to_owned());
        if let Some(first) = first {
            let mut prefix = trailing.clone();
            if !prefix.ends_with('\n') {
                prefix.push('\n');
            }
            let is_value = table_item_kind(&first, document.as_table()) == Some(true);
            if is_value && let Some(mut key) = document.as_table_mut().key_mut(&first) {
                key.leaf_decor_mut().set_prefix(prefix);
            }
            if let Some(Item::Table(inner)) = document.as_table_mut().get_mut(&first) {
                let existing = inner
                    .decor()
                    .prefix()
                    .and_then(|raw| raw.as_str())
                    .unwrap_or_default()
                    .to_owned();
                inner
                    .decor_mut()
                    .set_prefix(format!("{trailing}{existing}"));
            }
            document.set_trailing("");
        }
    }
    Ok(document.to_string())
}

/// Whether the item `key` of `table` is a value (written as a key line)
/// rather than a table.
fn table_item_kind(key: &str, table: &Table) -> Option<bool> {
    table.get(key).map(|item| matches!(item, Item::Value(_)))
}

fn apply_table(table: &mut Table, members: &[(String, Value)]) {
    table.retain(|key, _| members.iter().any(|(name, _)| name == key));
    for (key, value) in members {
        match table.get_mut(key) {
            Some(item) => {
                if item_value(item).is_some_and(|held| held.same(value)) {
                    continue;
                }
                update_item(item, value);
            }
            None => {
                table.insert(key, new_item(value));
            }
        }
    }
    // A table that holds nothing but tables needs no header of its own.
    let only_tables = !table.is_empty()
        && table
            .iter()
            .all(|(_, item)| matches!(item, Item::Table(_) | Item::ArrayOfTables(_)));
    if only_tables && table.decor().prefix().is_none() && table.span().is_none() {
        table.set_implicit(true);
    }
}

fn apply_inline(table: &mut InlineTable, members: &[(String, Value)]) {
    table.retain(|key, _| members.iter().any(|(name, _)| name == key));
    for (key, value) in members {
        match table.get_mut(key) {
            Some(held) => {
                if value_of(held).same(value) {
                    continue;
                }
                update_value(held, value);
            }
            None => {
                table.insert(key, inline_value(value));
            }
        }
    }
}

fn update_item(item: &mut Item, value: &Value) {
    match (item, value) {
        (Item::Table(table), Value::Object(members)) => apply_table(table, members),
        (Item::ArrayOfTables(tables), Value::Array(items))
            if items.len() == tables.len()
                && items.iter().all(|item| matches!(item, Value::Object(_))) =>
        {
            for (table, item) in tables.iter_mut().zip(items) {
                if let Value::Object(members) = item {
                    apply_table(table, members);
                }
            }
        }
        // Tables added after those held: appended, the others kept as
        // they are written.
        (Item::ArrayOfTables(tables), Value::Array(items))
            if items.len() > tables.len()
                && items.iter().all(|item| matches!(item, Value::Object(_)))
                && tables
                    .iter()
                    .zip(items)
                    .all(|(table, item)| table_value(table).same(item)) =>
        {
            for item in &items[tables.len()..] {
                if let Value::Object(members) = item {
                    let mut table = Table::new();
                    apply_table(&mut table, members);
                    tables.push(table);
                }
            }
        }
        (Item::Value(held), value) => update_value(held, value),
        (item, value) => *item = new_item(value),
    }
}

fn update_value(held: &mut toml_edit::Value, value: &Value) {
    match (&mut *held, value) {
        (toml_edit::Value::InlineTable(table), Value::Object(members)) => {
            apply_inline(table, members)
        }
        (toml_edit::Value::Array(array), Value::Array(items)) => update_array(array, items),
        _ => {
            let decor = held.decor().clone();
            *held = inline_value(value);
            *held.decor_mut() = decor;
        }
    }
}

fn update_array(array: &mut Array, items: &[Value]) {
    let held: Vec<Value> = array.iter().map(value_of).collect();
    if held.len() == items.len() {
        for (at, item) in items.iter().enumerate() {
            if let Some(slot) = array.get_mut(at)
                && !held[at].same(item)
            {
                update_value(slot, item);
            }
        }
        return;
    }
    if items.len() > held.len() && held.iter().zip(items).all(|(a, b)| a.same(b)) {
        // Added at the end, in the layout the last element has.
        let decor = array
            .get(held.len().saturating_sub(1))
            .map(|last| last.decor().clone());
        for item in &items[held.len()..] {
            let mut value = inline_value(item);
            if let Some(decor) = &decor {
                *value.decor_mut() = decor.clone();
            }
            array.push_formatted(value);
        }
        return;
    }
    if items.len() < held.len() {
        // Removed elements: those not in the wanted order.
        let mut wanted = items.iter().peekable();
        let mut keep = Vec::new();
        for value in &held {
            if wanted.peek().is_some_and(|next| next.same(value)) {
                wanted.next();
                keep.push(true);
            } else {
                keep.push(false);
            }
        }
        if wanted.peek().is_none() {
            let mut at = 0;
            array.retain(|_| {
                let kept = keep[at];
                at += 1;
                kept
            });
            return;
        }
    }
    let trailing = array.trailing().clone();
    let comma = array.trailing_comma();
    let multiline = array.iter().any(|item| {
        item.decor()
            .prefix()
            .and_then(|prefix| prefix.as_str())
            .is_some_and(|text| text.contains('\n'))
    });
    let decor = array.iter().next().map(|first| first.decor().clone());
    array.clear();
    for item in items {
        let mut value = inline_value(item);
        if multiline && let Some(decor) = &decor {
            *value.decor_mut() = decor.clone();
        }
        array.push_formatted(value);
    }
    array.set_trailing(trailing);
    array.set_trailing_comma(comma);
}

/// A new item: an object a table of its own, an array of objects an
/// array of tables, anything else a value.
fn new_item(value: &Value) -> Item {
    match value {
        Value::Object(members) => {
            let mut table = Table::new();
            apply_table(&mut table, members);
            Item::Table(table)
        }
        Value::Array(items)
            if !items.is_empty() && items.iter().all(|item| matches!(item, Value::Object(_))) =>
        {
            let mut tables = ArrayOfTables::new();
            for item in items {
                if let Value::Object(members) = item {
                    let mut table = Table::new();
                    apply_table(&mut table, members);
                    tables.push(table);
                }
            }
            Item::ArrayOfTables(tables)
        }
        other => Item::Value(inline_value(other)),
    }
}

/// A value written inline.
fn inline_value(value: &Value) -> toml_edit::Value {
    match value {
        Value::Null => toml_edit::Value::from(""),
        Value::Bool(flag) => toml_edit::Value::from(*flag),
        Value::Integer(number) => toml_edit::Value::from(*number),
        Value::Float(number) => toml_edit::Value::from(*number),
        Value::String(text) => toml_edit::Value::from(text.as_str()),
        Value::Datetime(text) => match text.parse::<toml_edit::Datetime>() {
            Ok(when) => toml_edit::Value::from(when),
            Err(_) => toml_edit::Value::from(text.as_str()),
        },
        Value::Array(items) => {
            let mut array = Array::new();
            for item in items {
                array.push(inline_value(item));
            }
            toml_edit::Value::Array(array)
        }
        Value::Object(members) => {
            let mut table = InlineTable::new();
            for (key, item) in members {
                table.insert(key, inline_value(item));
            }
            toml_edit::Value::InlineTable(table)
        }
    }
}
