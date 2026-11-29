//! A `plist=` version file: enough of an XML property list to walk
//! its dictionaries to one `<string>`.

/// The `<string>` the `/`-joined dictionary keys of `path` lead to;
/// a binary property list is refused.
pub(super) fn string_at(bytes: &[u8], path: &str) -> Result<String, String> {
    if bytes.starts_with(b"bplist") {
        return Err(
            "is a binary property list; relmap reads XML property lists (plutil -convert xml1 FILE)"
                .to_owned(),
        );
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|error| format!("is not an XML property list in UTF-8: {error}"))?;
    let mut reader = Reader { text, at: 0 };
    let root = reader.document()?;
    let keys: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let mut value = &root;
    for key in &keys {
        let Value::Dict(entries) = value else {
            return Err(format!("holds no dictionary above {key} of {path}"));
        };
        value = entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
            .ok_or_else(|| format!("holds no key {path}"))?;
    }
    match value {
        Value::String(text) => Ok(text.clone()),
        _ => Err(format!("holds no string at {path}")),
    }
}

/// One value of a property list; what is not a string or a container
/// is kept only as being something else.
enum Value {
    Dict(Vec<(String, Value)>),
    Array,
    String(String),
    Other,
}

/// One tag of the document: its name, whether it closes an element,
/// and whether it closes itself (`<true/>`).
struct Tag<'a> {
    name: &'a str,
    closing: bool,
    empty: bool,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    /// The value the `<plist>` element holds.
    fn document(&mut self) -> Result<Value, String> {
        let tag = self.tag()?;
        if tag.name != "plist" || tag.closing {
            return Err(format!(
                "is not an XML property list: it opens <{}>, not <plist>",
                tag.name
            ));
        }
        if tag.empty {
            return Err("is an empty property list".to_owned());
        }
        let opened = self.tag()?;
        let value = self.value(&opened)?;
        self.close("plist")?;
        Ok(value)
    }

    /// The value the element `tag` opens, read to its closing tag.
    fn value(&mut self, tag: &Tag<'a>) -> Result<Value, String> {
        if tag.closing {
            return Err(format!("closes </{}> where a value belongs", tag.name));
        }
        match tag.name {
            "dict" if tag.empty => Ok(Value::Dict(Vec::new())),
            "dict" => {
                let mut entries = Vec::new();
                loop {
                    let next = self.tag()?;
                    if next.closing && next.name == "dict" {
                        return Ok(Value::Dict(entries));
                    }
                    if next.name != "key" || next.closing {
                        return Err(format!("holds <{}> where a <key> belongs", next.name));
                    }
                    let key = if next.empty {
                        String::new()
                    } else {
                        self.text_until("key")?
                    };
                    let opened = self.tag()?;
                    let value = self.value(&opened)?;
                    entries.push((key, value));
                }
            }
            "array" if tag.empty => Ok(Value::Array),
            "array" => loop {
                let next = self.tag()?;
                if next.closing && next.name == "array" {
                    return Ok(Value::Array);
                }
                self.value(&next)?;
            },
            "string" if tag.empty => Ok(Value::String(String::new())),
            "string" => Ok(Value::String(self.text_until("string")?)),
            "true" | "false" if tag.empty => Ok(Value::Other),
            "integer" | "real" | "date" | "data" | "true" | "false" => {
                if !tag.empty {
                    self.text_until(tag.name)?;
                }
                Ok(Value::Other)
            }
            other => Err(format!("holds <{other}>, which is no property list value")),
        }
    }

    /// The next tag, past text between tags, comments, and the XML
    /// declaration and doctype.
    fn tag(&mut self) -> Result<Tag<'a>, String> {
        let text = self.text;
        loop {
            let rest = &text[self.at..];
            let Some(open) = rest.find('<') else {
                return Err("ends before its property list does".to_owned());
            };
            let rest = &rest[open..];
            let skip = |end: &str| {
                rest.find(end)
                    .map(|close| open + close + end.len())
                    .ok_or_else(|| "ends inside markup".to_owned())
            };
            if rest.starts_with("<!--") {
                self.at += skip("-->")?;
                continue;
            }
            if rest.starts_with("<?") {
                self.at += skip("?>")?;
                continue;
            }
            if rest.starts_with("<!") {
                self.at += skip(">")?;
                continue;
            }
            let end = skip(">")?;
            let inner = &text[self.at + open + 1..self.at + end - 1];
            self.at += end;
            let closing = inner.starts_with('/');
            let empty = inner.ends_with('/');
            let inner = inner.trim_start_matches('/').trim_end_matches('/');
            let name = inner.split_whitespace().next().unwrap_or("");
            return Ok(Tag {
                name,
                closing,
                empty,
            });
        }
    }

    /// The decoded text up to the closing tag of `name`, and past it.
    fn text_until(&mut self, name: &str) -> Result<String, String> {
        let close = format!("</{name}>");
        let rest = &self.text[self.at..];
        let Some(end) = rest.find(&close) else {
            return Err(format!("never closes <{name}>"));
        };
        let raw = &rest[..end];
        self.at += end + close.len();
        let raw = match raw.strip_prefix("<![CDATA[") {
            Some(data) => return Ok(data.trim_end_matches("]]>").to_owned()),
            None => raw,
        };
        decode(raw)
    }

    /// Read the closing tag of `name`, which must come next.
    fn close(&mut self, name: &str) -> Result<(), String> {
        let tag = self.tag()?;
        if tag.closing && tag.name == name {
            Ok(())
        } else {
            Err(format!("holds <{}> where </{name}> belongs", tag.name))
        }
    }
}

/// `raw` with its character and entity references replaced.
fn decode(raw: &str) -> Result<String, String> {
    let mut decoded = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        decoded.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            return Err("holds an unterminated entity reference".to_owned());
        };
        let entity = &after[..semi];
        let ch = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .map(|hex| u32::from_str_radix(hex, 16).ok())
                .unwrap_or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        let Some(ch) = ch else {
            return Err(format!("holds the unknown entity &{entity};"));
        };
        decoded.push(ch);
        rest = &after[semi + 1..];
    }
    decoded.push_str(rest);
    Ok(decoded)
}
