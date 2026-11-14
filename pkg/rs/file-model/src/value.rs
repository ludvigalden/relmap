//! The value model every structured format reads into and writes from:
//! JSON's values, objects keeping their members' order, plus TOML's
//! date-times kept as written. Two values are compared by value, never
//! by layout: members in any order, an integer equal to the float of
//! the same number.

/// One value of a structured file.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    /// A TOML date, time or date-time, as written.
    Datetime(String),
    Array(Vec<Value>),
    /// Members in the order they were read or added.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// An object with no members.
    pub fn object() -> Value {
        Value::Object(Vec::new())
    }

    /// Every string value (not a key), in order.
    pub fn strings(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.collect_strings(&mut out);
        out
    }

    fn collect_strings<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Value::String(text) => out.push(text),
            Value::Array(items) => items.iter().for_each(|item| item.collect_strings(out)),
            Value::Object(members) => members
                .iter()
                .for_each(|(_, item)| item.collect_strings(out)),
            _ => {}
        }
    }

    /// Every string value (not a key) replaced by what `map` makes of
    /// it.
    pub fn try_map_strings<E>(
        &mut self,
        map: &mut dyn FnMut(&str) -> Result<String, E>,
    ) -> Result<(), E> {
        match self {
            Value::String(text) => *text = map(text)?,
            Value::Array(items) => {
                for item in items {
                    item.try_map_strings(map)?;
                }
            }
            Value::Object(members) => {
                for (_, item) in members {
                    item.try_map_strings(map)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether two values are the same by value: objects by their
    /// members whatever their order, arrays element by element, numbers
    /// by the number they spell.
    pub fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Integer(a), Value::Integer(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b || (a.is_nan() && b.is_nan()),
            (Value::Integer(a), Value::Float(b)) | (Value::Float(b), Value::Integer(a)) => {
                (*a as f64) == *b && b.fract() == 0.0
            }
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Datetime(a), Value::Datetime(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b))
            }
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter().all(|(key, value)| {
                        b.iter()
                            .find(|(other, _)| other == key)
                            .is_some_and(|(_, other)| value.same(other))
                    })
            }
            _ => false,
        }
    }

    /// The member `key` of an object.
    pub fn member(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members
                .iter()
                .rev()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The member `key` of an object, to change.
    pub fn member_mut(&mut self, key: &str) -> Option<&mut Value> {
        match self {
            Value::Object(members) => members
                .iter_mut()
                .rev()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// Sets the member `key` of an object: in its place when it exists,
    /// last otherwise. Does nothing on another value.
    pub fn insert(&mut self, key: &str, value: Value) {
        if let Value::Object(members) = self {
            match members.iter_mut().find(|(name, _)| name == key) {
                Some((_, held)) => *held = value,
                None => members.push((key.to_owned(), value)),
            }
        }
    }

    /// Removes the member `key` of an object; what it held.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        match self {
            Value::Object(members) => {
                let at = members.iter().position(|(name, _)| name == key)?;
                Some(members.remove(at).1)
            }
            _ => None,
        }
    }

    /// The value as a scalar's text: a string itself, a number or a
    /// boolean spelled as JSON spells it.
    pub fn scalar_text(&self) -> Option<String> {
        match self {
            Value::String(text) | Value::Datetime(text) => Some(text.clone()),
            Value::Bool(flag) => Some(flag.to_string()),
            Value::Integer(number) => Some(number.to_string()),
            Value::Float(number) => Some(float_text(*number)),
            Value::Null => Some("null".to_owned()),
            Value::Array(_) | Value::Object(_) => None,
        }
    }

    /// What kind of value this is, for messages.
    pub fn kind(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "a boolean",
            Value::Integer(_) | Value::Float(_) => "a number",
            Value::String(_) => "a string",
            Value::Datetime(_) => "a date-time",
            Value::Array(_) => "an array",
            Value::Object(_) => "an object",
        }
    }

    /// The value at a JSON pointer.
    pub fn pointer(&self, pointer: &str) -> Option<&Value> {
        let mut current = self;
        for segment in segments(pointer).ok()? {
            current = match current {
                Value::Object(_) => current.member(&segment)?,
                Value::Array(items) => items.get(segment.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(current)
    }

    /// Every string value, depth first, to change in place.
    pub fn strings_mut(
        &mut self,
        visit: &mut dyn FnMut(&mut Value) -> Result<(), String>,
    ) -> Result<(), String> {
        match self {
            Value::String(_) => visit(self),
            Value::Array(items) => {
                for item in items {
                    item.strings_mut(visit)?;
                }
                Ok(())
            }
            Value::Object(members) => {
                for (_, value) in members {
                    value.strings_mut(visit)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// A float as JSON spells it: always with a fraction or an exponent, so
/// it reads back as a float.
pub fn float_text(number: f64) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 1e16 {
        format!("{number:.1}")
    } else {
        number.to_string()
    }
}

/// The members of a JSON pointer, unescaped. `""` is the whole value.
pub fn segments(pointer: &str) -> Result<Vec<String>, String> {
    if pointer.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = pointer.strip_prefix('/') else {
        return Err(format!(
            "{pointer:?} is not a JSON pointer: it must start with /"
        ));
    };
    Ok(rest
        .split('/')
        .map(|segment| segment.replace("~1", "/").replace("~0", "~"))
        .collect())
}

/// A JSON pointer naming `segments`.
pub fn pointer_of(segments: &[String]) -> String {
    segments
        .iter()
        .map(|segment| format!("/{}", segment.replace('~', "~0").replace('/', "~1")))
        .collect()
}
