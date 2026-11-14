//! The operations a layer lays over a structured file's value: a merge
//! patch (RFC 7386), and `set`, `delete`, `append` and `remove` at a
//! JSON pointer. Each fails, naming the pointer, where it would cross a
//! value that is not an object or works on one of the wrong kind.

use crate::value::{Value, segments};

/// Lays the merge patch `patch` over `target`: objects merge member by
/// member, `null` deletes, any other value replaces.
pub fn merge(target: &mut Value, patch: &Value) {
    let Value::Object(members) = patch else {
        *target = patch.clone();
        return;
    };
    if !matches!(target, Value::Object(_)) {
        *target = Value::object();
    }
    for (key, value) in members {
        if matches!(value, Value::Null) {
            target.remove(key);
            continue;
        }
        match target.member_mut(key) {
            Some(held) if matches!(value, Value::Object(_)) => merge(held, value),
            Some(held) => *held = strip_nulls(value),
            None => target.insert(key, strip_nulls(value)),
        }
    }
}

/// A patch value as it lands where nothing was: its `null` members say
/// nothing to delete.
fn strip_nulls(value: &Value) -> Value {
    match value {
        Value::Object(members) => Value::Object(
            members
                .iter()
                .filter(|(_, value)| !matches!(value, Value::Null))
                .map(|(key, value)| (key.clone(), strip_nulls(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The value at `pointer`, made where it is missing: every missing
/// member on the way is a new object. `None` and why when the pointer
/// crosses a value that is neither an object nor an array.
fn reach<'a>(
    target: &'a mut Value,
    path: &[String],
    pointer: &str,
) -> Result<&'a mut Value, String> {
    let mut current = target;
    for (at, segment) in path.iter().enumerate() {
        if matches!(current, Value::Null) {
            *current = Value::object();
        }
        current = match current {
            Value::Object(_) => {
                if current.member(segment).is_none() {
                    current.insert(segment, Value::Null);
                }
                current
                    .member_mut(segment)
                    .expect("the member was just inserted")
            }
            Value::Array(items) => {
                let index = segment
                    .parse::<usize>()
                    .ok()
                    .filter(|index| *index < items.len());
                match index {
                    Some(index) => &mut items[index],
                    None => {
                        return Err(format!(
                            "{pointer} names element {segment} of an array of {} at {}",
                            items.len(),
                            crate::value::pointer_of(&path[..at])
                        ));
                    }
                }
            }
            other => {
                return Err(format!(
                    "{pointer} crosses {} at {}, which is not an object",
                    other.kind(),
                    shown(&crate::value::pointer_of(&path[..at]))
                ));
            }
        };
    }
    Ok(current)
}

fn shown(pointer: &str) -> &str {
    if pointer.is_empty() {
        "the root"
    } else {
        pointer
    }
}

/// Sets the value at `pointer`, making the objects on the way.
pub fn set(target: &mut Value, pointer: &str, value: Value) -> Result<(), String> {
    let path = segments(pointer)?;
    *reach(target, &path, pointer)? = value;
    Ok(())
}

/// Deletes the value at `pointer`; a missing one is nothing to delete.
pub fn delete(target: &mut Value, pointer: &str) -> Result<(), String> {
    let mut path = segments(pointer)?;
    let Some(last) = path.pop() else {
        *target = Value::Null;
        return Ok(());
    };
    let mut current = &mut *target;
    for (at, segment) in path.iter().enumerate() {
        current = match current {
            Value::Object(_) => match current.member_mut(segment) {
                Some(next) => next,
                None => return Ok(()),
            },
            Value::Array(items) => {
                match segment.parse::<usize>().ok().and_then(|i| items.get_mut(i)) {
                    Some(next) => next,
                    None => return Ok(()),
                }
            }
            Value::Null => return Ok(()),
            other => {
                return Err(format!(
                    "{pointer} crosses {} at {}, which is not an object",
                    other.kind(),
                    shown(&crate::value::pointer_of(&path[..at]))
                ));
            }
        };
    }
    match current {
        Value::Object(_) => {
            current.remove(&last);
            Ok(())
        }
        Value::Array(items) => {
            if let Some(index) = last
                .parse::<usize>()
                .ok()
                .filter(|index| *index < items.len())
            {
                items.remove(index);
            }
            Ok(())
        }
        Value::Null => Ok(()),
        other => Err(format!(
            "{pointer} crosses {} at {}, which is not an object",
            other.kind(),
            shown(&crate::value::pointer_of(&path))
        )),
    }
}

/// Appends each value to the array at `pointer` that it does not hold
/// yet; a missing array is made.
pub fn append(target: &mut Value, pointer: &str, values: &[Value]) -> Result<(), String> {
    let path = segments(pointer)?;
    let at = reach(target, &path, pointer)?;
    if matches!(at, Value::Null) {
        *at = Value::Array(Vec::new());
    }
    let Value::Array(items) = at else {
        return Err(format!(
            "append {pointer}: the value there is {}, not an array",
            at.kind()
        ));
    };
    for value in values {
        if !items.iter().any(|held| held.same(value)) {
            items.push(value.clone());
        }
    }
    Ok(())
}

/// Removes every element equal to one of `values` from the array at
/// `pointer`; a missing array holds nothing to remove.
pub fn remove(target: &mut Value, pointer: &str, values: &[Value]) -> Result<(), String> {
    let path = segments(pointer)?;
    let Some(at) = pointed_mut(target, &path) else {
        return Ok(());
    };
    match at {
        Value::Array(items) => {
            items.retain(|held| !values.iter().any(|value| held.same(value)));
            Ok(())
        }
        Value::Null => Ok(()),
        other => Err(format!(
            "remove {pointer}: the value there is {}, not an array",
            other.kind()
        )),
    }
}

fn pointed_mut<'a>(target: &'a mut Value, path: &[String]) -> Option<&'a mut Value> {
    let mut current = target;
    for segment in path {
        current = match current {
            Value::Object(_) => current.member_mut(segment)?,
            Value::Array(items) => items.get_mut(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

/// The operations that turn `base` into `wanted`: one merge patch for
/// what objects change, array appends where `wanted` only adds to an
/// array `base` holds, and a `set` for each `null` member a patch
/// cannot carry (a patch's null deletes). Applying the patch, then the
/// appends and the sets, to `base` gives a value the same as `wanted`.
pub fn difference(base: &Value, wanted: &Value) -> Difference {
    let mut found = Difference {
        patch: None,
        appends: Vec::new(),
        sets: Vec::new(),
    };
    found.patch = diff_value(base, wanted, &mut Vec::new(), &mut found);
    found
}

/// What [`difference`] finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    /// The merge patch; `None` when nothing but appends differ.
    pub patch: Option<Value>,
    /// `(pointer, values)` per array that only gains elements.
    pub appends: Vec<(String, Vec<Value>)>,
    /// `(pointer, null)` per member whose value is null.
    pub sets: Vec<(String, Value)>,
}

impl Difference {
    /// Whether nothing differs.
    pub fn is_empty(&self) -> bool {
        self.patch.is_none() && self.appends.is_empty() && self.sets.is_empty()
    }

    /// The operations applied to `base`.
    pub fn apply(&self, base: &Value) -> Result<Value, String> {
        let mut value = base.clone();
        if let Some(patch) = &self.patch {
            merge(&mut value, patch);
        }
        for (pointer, values) in &self.appends {
            append(&mut value, pointer, values)?;
        }
        for (pointer, set_to) in &self.sets {
            set(&mut value, pointer, set_to.clone())?;
        }
        Ok(value)
    }
}

fn diff_value(
    base: &Value,
    wanted: &Value,
    path: &mut Vec<String>,
    found: &mut Difference,
) -> Option<Value> {
    if base.same(wanted) {
        return None;
    }
    match (base, wanted) {
        (_, Value::Object(members)) => {
            let empty = Value::object();
            let held = if matches!(base, Value::Object(_)) {
                base
            } else {
                &empty
            };
            let mut patch = Vec::new();
            for (key, value) in members {
                path.push(key.clone());
                if matches!(value, Value::Null) {
                    if !matches!(held.member(key), Some(Value::Null)) {
                        found
                            .sets
                            .push((crate::value::pointer_of(path), Value::Null));
                    }
                } else {
                    let old = held.member(key).cloned().unwrap_or(Value::Null);
                    if let Some(change) = diff_value(&old, value, path, found) {
                        patch.push((key.clone(), change));
                    } else if !matches!(held, Value::Object(m) if m.iter().any(|(k, _)| k == key)) {
                        // An empty object where nothing was: the
                        // patch must still make it.
                        patch.push((key.clone(), Value::object()));
                    }
                }
                path.pop();
            }
            if let Value::Object(old) = held {
                for (key, _) in old {
                    if wanted.member(key).is_none() {
                        patch.push((key.clone(), Value::Null));
                    }
                }
            }
            if patch.is_empty() && !matches!(base, Value::Object(_)) {
                return Some(Value::object());
            }
            (!patch.is_empty()).then_some(Value::Object(patch))
        }
        (Value::Array(old), Value::Array(new))
            if new.len() > old.len()
                && old.iter().zip(new).all(|(a, b)| a.same(b))
                && new[old.len()..].iter().enumerate().all(|(at, value)| {
                    !old.iter().any(|held| held.same(value))
                        && !new[old.len()..old.len() + at]
                            .iter()
                            .any(|held| held.same(value))
                }) =>
        {
            found
                .appends
                .push((crate::value::pointer_of(path), new[old.len()..].to_vec()));
            None
        }
        _ => Some(wanted.clone()),
    }
}
