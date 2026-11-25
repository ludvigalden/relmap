//! JSON and JSONC (comments, trailing commas): a reader that keeps where
//! every value lies, a renderer, and an editor that changes only the
//! members that differ, keeping comments and layout.

use crate::value::{Value, float_text};

/// A value as it lies in the text.
#[derive(Clone, Debug)]
pub struct Node {
    /// The first byte of the value.
    pub start: usize,
    /// The byte after its last.
    pub end: usize,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Scalar(Value),
    Array(Vec<Node>),
    Object(Vec<Member>),
}

#[derive(Clone, Debug)]
pub struct Member {
    pub key: String,
    /// Where the key's opening quote is.
    pub key_start: usize,
    pub value: Node,
}

impl Node {
    /// The value the node spells.
    pub fn value(&self) -> Value {
        match &self.kind {
            Kind::Scalar(value) => value.clone(),
            Kind::Array(items) => Value::Array(items.iter().map(Node::value).collect()),
            Kind::Object(members) => {
                let mut object = Value::object();
                for member in members {
                    // A repeated key: the last one stands, as JSON
                    // readers take it.
                    object.insert(&member.key, member.value.value());
                }
                object
            }
        }
    }
}

/// Reads a JSON or JSONC document.
pub fn parse(text: &str) -> Result<Node, String> {
    let mut reader = Reader {
        text,
        bytes: text.as_bytes(),
        at: 0,
        depth: 0,
    };
    reader.skip()?;
    let node = reader.value()?;
    reader.skip()?;
    if reader.at < reader.bytes.len() {
        return Err(reader.error("text after the value"));
    }
    Ok(node)
}

/// Reads a JSON or JSONC document's value.
pub fn read(text: &str) -> Result<Value, String> {
    parse(text).map(|node| node.value())
}

struct Reader<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn error(&self, what: &str) -> String {
        let line = self.text[..self.at.min(self.text.len())]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        format!("line {line}: {what}")
    }

    /// Whitespace and comments.
    fn skip(&mut self) -> Result<(), String> {
        loop {
            match self.bytes.get(self.at) {
                Some(b' ' | b'\t' | b'\n' | b'\r') => self.at += 1,
                Some(b'\xEF') if self.text[self.at..].starts_with('\u{feff}') => self.at += 3,
                Some(b'/') => match self.bytes.get(self.at + 1) {
                    Some(b'/') => {
                        while self.at < self.bytes.len() && self.bytes[self.at] != b'\n' {
                            self.at += 1;
                        }
                    }
                    Some(b'*') => {
                        let Some(end) = self.text[self.at + 2..].find("*/") else {
                            return Err(self.error("a comment that never ends"));
                        };
                        self.at += 2 + end + 2;
                    }
                    _ => return Err(self.error("a stray /")),
                },
                _ => return Ok(()),
            }
        }
    }

    fn value(&mut self) -> Result<Node, String> {
        let start = self.at;
        match self.bytes.get(self.at) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => {
                let text = self.string()?;
                Ok(Node {
                    start,
                    end: self.at,
                    kind: Kind::Scalar(Value::String(text)),
                })
            }
            Some(_) => {
                while self.at < self.bytes.len()
                    && !matches!(
                        self.bytes[self.at],
                        b',' | b']' | b'}' | b' ' | b'\t' | b'\n' | b'\r' | b'/' | b':'
                    )
                {
                    self.at += 1;
                }
                let word = &self.text[start..self.at];
                let value = match word {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" => Value::Null,
                    _ => number(word)
                        .ok_or_else(|| self.error(&format!("{word:?} is not a JSON value")))?,
                };
                Ok(Node {
                    start,
                    end: self.at,
                    kind: Kind::Scalar(value),
                })
            }
            None => Err(self.error("a value is missing")),
        }
    }

    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > 128 {
            return Err(self.error("values nest too deep"));
        }
        Ok(())
    }

    fn object(&mut self) -> Result<Node, String> {
        let start = self.at;
        self.enter()?;
        self.at += 1;
        let mut members = Vec::new();
        loop {
            self.skip()?;
            match self.bytes.get(self.at) {
                Some(b'}') => {
                    self.at += 1;
                    break;
                }
                Some(b'"') => {}
                _ => return Err(self.error("a member's key or } is missing")),
            }
            let key_start = self.at;
            let key = self.string()?;
            self.skip()?;
            if self.bytes.get(self.at) != Some(&b':') {
                return Err(self.error("a : is missing after a key"));
            }
            self.at += 1;
            self.skip()?;
            let value = self.value()?;
            members.push(Member {
                key,
                key_start,
                value,
            });
            self.skip()?;
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    break;
                }
                _ => return Err(self.error("a , or } is missing")),
            }
        }
        self.depth -= 1;
        Ok(Node {
            start,
            end: self.at,
            kind: Kind::Object(members),
        })
    }

    fn array(&mut self) -> Result<Node, String> {
        let start = self.at;
        self.enter()?;
        self.at += 1;
        let mut items = Vec::new();
        loop {
            self.skip()?;
            if self.bytes.get(self.at) == Some(&b']') {
                self.at += 1;
                break;
            }
            items.push(self.value()?);
            self.skip()?;
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    break;
                }
                _ => return Err(self.error("a , or ] is missing")),
            }
        }
        self.depth -= 1;
        Ok(Node {
            start,
            end: self.at,
            kind: Kind::Array(items),
        })
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let Some(&byte) = self.bytes.get(self.at) else {
                return Err(self.error("a string that never ends"));
            };
            match byte {
                b'"' => {
                    self.at += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let escape = self.bytes.get(self.at + 1).copied();
                    self.at += 2;
                    match escape {
                        Some(b'"') => out.push('"'),
                        Some(b'\\') => out.push('\\'),
                        Some(b'/') => out.push('/'),
                        Some(b'b') => out.push('\u{8}'),
                        Some(b'f') => out.push('\u{c}'),
                        Some(b'n') => out.push('\n'),
                        Some(b'r') => out.push('\r'),
                        Some(b't') => out.push('\t'),
                        Some(b'u') => {
                            let unit = self.hex4()?;
                            // A high surrogate pairs with a low one that
                            // follows it; any other escape after it is read
                            // on its own, and the lone half is U+FFFD.
                            let mut code = unit;
                            if (0xD800..0xDC00).contains(&unit)
                                && self.text[self.at..].starts_with("\\u")
                            {
                                let back = self.at;
                                self.at += 2;
                                let low = self.hex4()?;
                                if (0xDC00..0xE000).contains(&low) {
                                    code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                } else {
                                    self.at = back;
                                }
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(self.error("an unknown escape in a string")),
                    }
                }
                _ => {
                    let rest = &self.text[self.at..];
                    let next = rest.chars().next().expect("a byte is there");
                    out.push(next);
                    self.at += next.len_utf8();
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .text
            .get(self.at..self.at + 4)
            .ok_or_else(|| self.error("a \\u escape is cut short"))?;
        // Four hex digits: no sign, which the radix parse would take.
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(self.error("a \\u escape is not hex"));
        }
        let unit =
            u32::from_str_radix(digits, 16).map_err(|_| self.error("a \\u escape is not hex"))?;
        self.at += 4;
        Ok(unit)
    }
}

fn number(word: &str) -> Option<Value> {
    let valid = {
        let digits = word.strip_prefix('-').unwrap_or(word);
        !digits.is_empty()
            && digits.starts_with(|c: char| c.is_ascii_digit())
            && digits
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    };
    if !valid {
        return None;
    }
    if let Ok(integer) = word.parse::<i64>() {
        return Some(Value::Integer(integer));
    }
    word.parse::<f64>().ok().map(Value::Float)
}

/// A string as JSON spells it.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A scalar as JSON spells it; a date-time is a string.
fn scalar(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => float_text(*number),
        Value::String(text) | Value::Datetime(text) => quote(text),
        Value::Array(_) | Value::Object(_) => unreachable!("not a scalar"),
    }
}

/// How a rendering lays values out.
#[derive(Clone, Debug)]
pub struct Layout {
    /// One level of indentation.
    pub unit: String,
    /// The line break.
    pub newline: String,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout {
            unit: "  ".to_owned(),
            newline: "\n".to_owned(),
        }
    }
}

/// `value` rendered as a whole document, a line break at the end.
pub fn render(value: &Value, layout: &Layout) -> String {
    let mut out = String::new();
    write_value(&mut out, value, layout, "");
    out.push_str(&layout.newline);
    out
}

/// `value` rendered where a line indented by `indent` holds it: nested
/// lines one unit deeper; empty containers and scalars on one line.
pub fn render_at(value: &Value, layout: &Layout, indent: &str) -> String {
    let mut out = String::new();
    write_value(&mut out, value, layout, indent);
    out
}

fn write_value(out: &mut String, value: &Value, layout: &Layout, indent: &str) {
    match value {
        Value::Array(items) if items.is_empty() => out.push_str("[]"),
        Value::Object(members) if members.is_empty() => out.push_str("{}"),
        Value::Array(items) => {
            let inner = format!("{indent}{}", layout.unit);
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                out.push_str(&layout.newline);
                out.push_str(&inner);
                write_value(out, item, layout, &inner);
            }
            out.push_str(&layout.newline);
            out.push_str(indent);
            out.push(']');
        }
        Value::Object(members) => {
            let inner = format!("{indent}{}", layout.unit);
            out.push('{');
            for (at, (key, item)) in members.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                out.push_str(&layout.newline);
                out.push_str(&inner);
                out.push_str(&quote(key));
                out.push_str(": ");
                write_value(out, item, layout, &inner);
            }
            out.push_str(&layout.newline);
            out.push_str(indent);
            out.push('}');
        }
        scalar_value => out.push_str(&scalar(scalar_value)),
    }
}

/// `value` on one line: `{ "a": 1 }`, `[1, 2]`.
fn render_inline(value: &Value) -> String {
    match value {
        Value::Array(items) if items.is_empty() => "[]".to_owned(),
        Value::Object(members) if members.is_empty() => "{}".to_owned(),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(render_inline)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(members) => format!(
            "{{ {} }}",
            members
                .iter()
                .map(|(key, value)| format!("{}: {}", quote(key), render_inline(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => scalar(other),
    }
}

/// The layout a document already uses: the indentation of its first
/// indented line and its line break.
pub fn layout_of(text: &str) -> Layout {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let unit = text
        .lines()
        .map(|line| {
            let width = line.len() - line.trim_start_matches([' ', '\t']).len();
            &line[..width]
        })
        .find(|indent| !indent.is_empty())
        .unwrap_or("  ")
        .to_owned();
    Layout {
        unit,
        newline: newline.to_owned(),
    }
}

/// `text` changed to hold `wanted`: members that differ are replaced,
/// added after the member before them or removed in their place; every
/// other byte, comments and blank lines included, stays.
pub fn edit(text: &str, wanted: &Value) -> Result<String, String> {
    let root = parse(text)?;
    let layout = layout_of(text);
    let editor = Editor {
        text,
        layout: &layout,
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..root.start]);
    out.push_str(&editor.rewrite(&root, wanted));
    out.push_str(&text[root.end..]);
    Ok(out)
}

struct Editor<'a> {
    text: &'a str,
    layout: &'a Layout,
}

impl Editor<'_> {
    /// The indentation of the line `at` lies on.
    fn indent_at(&self, at: usize) -> &str {
        let start = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
        let line = &self.text[start..];
        let width = line.len() - line.trim_start_matches([' ', '\t']).len();
        &line[..width]
    }

    fn multiline(&self, node: &Node) -> bool {
        self.text[node.start..node.end].contains('\n')
    }

    /// The new text of `node`'s span.
    fn rewrite(&self, node: &Node, wanted: &Value) -> String {
        let original = &self.text[node.start..node.end];
        if node.value().same(wanted) {
            return original.to_owned();
        }
        match (&node.kind, wanted) {
            (Kind::Object(members), Value::Object(target))
                if !members.is_empty() && !target.is_empty() =>
            {
                self.object(node, members, target)
            }
            (Kind::Array(items), Value::Array(target)) => self.array(node, items, target),
            _ => self.fresh(node, wanted),
        }
    }

    /// `wanted` written in place of `node`: on its lines when the node
    /// spans several or is a container too long for one line.
    fn fresh(&self, node: &Node, wanted: &Value) -> String {
        match wanted {
            Value::Array(_) | Value::Object(_) => {
                let inline = render_inline(wanted);
                let short = !self.multiline(node)
                    && inline.len() <= 60
                    && !matches!(node.kind, Kind::Scalar(_));
                if short {
                    inline
                } else {
                    render_at(wanted, self.layout, self.indent_at(node.start))
                }
            }
            scalar_value => scalar(scalar_value),
        }
    }

    /// Splices the rewrites of `parts` (spans in order) into the text
    /// of `node`.
    fn splice(&self, node: &Node, parts: Vec<(usize, usize, String)>) -> String {
        let mut out = String::new();
        let mut at = node.start;
        for (start, end, with) in parts {
            out.push_str(&self.text[at..start]);
            out.push_str(&with);
            at = end;
        }
        out.push_str(&self.text[at..node.end]);
        out
    }

    fn object(&self, node: &Node, members: &[Member], target: &[(String, Value)]) -> String {
        // Of repeated keys only the last one counts; earlier ones go.
        let counted = |at: usize| {
            !members[at + 1..]
                .iter()
                .any(|later| later.key == members[at].key)
        };
        let same_keys =
            members.iter().enumerate().all(|(at, member)| {
                !counted(at) || target.iter().any(|(key, _)| *key == member.key)
            }) && target
                .iter()
                .all(|(key, _)| members.iter().any(|member| member.key == *key))
                && (0..members.len()).all(counted);
        if same_keys {
            let parts = members
                .iter()
                .map(|member| {
                    let value = &target
                        .iter()
                        .find(|(key, _)| *key == member.key)
                        .expect("the keys are the same")
                        .1;
                    (
                        member.value.start,
                        member.value.end,
                        self.rewrite(&member.value, value),
                    )
                })
                .collect();
            return self.splice(node, parts);
        }
        // The members that stay, in their order, each with the new
        // members that follow it in the wanted order.
        let kept: Vec<usize> = (0..members.len())
            .filter(|&at| counted(at) && target.iter().any(|(key, _)| *key == members[at].key))
            .collect();
        let mut leading: Vec<(String, Value)> = Vec::new();
        let mut after: Vec<Vec<(String, Value)>> = vec![Vec::new(); kept.len()];
        let mut current: Option<usize> = None;
        for (key, value) in target {
            if let Some(slot) = kept.iter().position(|&at| members[at].key == *key) {
                current = Some(slot);
            } else {
                match current {
                    Some(slot) => after[slot].push((key.clone(), value.clone())),
                    None => leading.push((key.clone(), value.clone())),
                }
            }
        }
        if kept.is_empty() {
            return self.fresh(node, &Value::Object(target.to_vec()));
        }
        if !self.multiline(node) {
            let mut parts: Vec<String> = leading
                .iter()
                .map(|(key, value)| format!("{}: {}", quote(key), render_inline(value)))
                .collect();
            for (slot, &at) in kept.iter().enumerate() {
                let member = &members[at];
                let value = &target
                    .iter()
                    .find(|(key, _)| *key == member.key)
                    .expect("kept")
                    .1;
                parts.push(format!(
                    "{}{}",
                    &self.text[member.key_start..member.value.start],
                    self.rewrite(&member.value, value)
                ));
                for (key, value) in &after[slot] {
                    parts.push(format!("{}: {}", quote(key), render_inline(value)));
                }
            }
            let padded = self.text[node.start + 1..].starts_with(' ');
            return if padded {
                format!("{{ {} }}", parts.join(", "))
            } else {
                format!("{{{}}}", parts.join(", "))
            };
        }
        let first = &members[0];
        let last = members.last().expect("not empty");
        let indent = self.indent_at(members[kept[0]].key_start).to_owned();
        let trailing_comma = self.comma_after(last.value.end).is_some();
        let fresh_block = |key: &str, value: &Value| {
            format!(
                "{indent}{}: {}",
                quote(key),
                render_at(value, self.layout, &indent)
            )
        };
        // (block text, trailing comment of its line)
        let mut blocks: Vec<(String, String)> = Vec::new();
        for (key, value) in &leading {
            blocks.push((fresh_block(key, value), String::new()));
        }
        for (slot, &at) in kept.iter().enumerate() {
            let member = &members[at];
            let value = &target
                .iter()
                .find(|(key, _)| *key == member.key)
                .expect("kept")
                .1;
            let lead = self.lead_start(member, node);
            blocks.push((
                format!(
                    "{}{}",
                    &self.text[lead..member.value.start],
                    self.rewrite(&member.value, value)
                ),
                self.line_comment(member),
            ));
            for (key, value) in &after[slot] {
                blocks.push((fresh_block(key, value), String::new()));
            }
        }
        let mut out = String::new();
        out.push_str(&self.text[node.start..self.lead_start(first, node)]);
        let count = blocks.len();
        for (at, (block, comment)) in blocks.into_iter().enumerate() {
            out.push_str(&block);
            if at + 1 < count || trailing_comma {
                out.push(',');
            }
            out.push_str(&comment);
            if at + 1 < count {
                out.push_str(&self.layout.newline);
            }
        }
        out.push_str(&self.text[self.line_end(last)..node.end]);
        out
    }

    /// The comma after a value, skipping whitespace and comments.
    fn comma_after(&self, end: usize) -> Option<usize> {
        let bytes = self.text.as_bytes();
        let mut at = end;
        loop {
            match bytes.get(at) {
                Some(b' ' | b'\t' | b'\n' | b'\r') => at += 1,
                Some(b'/') if bytes.get(at + 1) == Some(&b'/') => {
                    while at < bytes.len() && bytes[at] != b'\n' {
                        at += 1;
                    }
                }
                Some(b'/') if bytes.get(at + 1) == Some(&b'*') => {
                    at = self.text[at + 2..]
                        .find("*/")
                        .map_or(bytes.len(), |i| at + 2 + i + 2);
                }
                Some(b',') => return Some(at),
                _ => return None,
            }
        }
    }

    /// Where a member's block starts: the start of its line when only
    /// whitespace precedes the key there, with the comment and blank
    /// lines right above it (never before the object's own line); else
    /// the key itself.
    fn lead_start(&self, member: &Member, object: &Node) -> usize {
        let line_start = self.text[..member.key_start]
            .rfind('\n')
            .map_or(0, |i| i + 1);
        if line_start <= object.start || !self.text[line_start..member.key_start].trim().is_empty()
        {
            return member.key_start;
        }
        let floor = self.text[object.start..]
            .find('\n')
            .map_or(object.end, |i| object.start + i + 1);
        let mut start = line_start;
        while start > floor {
            let previous = self.text[..start - 1].rfind('\n').map_or(0, |i| i + 1);
            if previous < floor {
                break;
            }
            let line = self.text[previous..start - 1].trim();
            let comment =
                line.starts_with("//") || (line.starts_with("/*") && line.ends_with("*/"));
            if comment || line.is_empty() {
                start = previous;
            } else {
                break;
            }
        }
        start
    }

    /// The comment on the rest of a member's line, after its comma.
    fn line_comment(&self, member: &Member) -> String {
        let from = self
            .comma_after(member.value.end)
            .map_or(member.value.end, |comma| comma + 1);
        let end = self.text[from..]
            .find('\n')
            .map_or(self.text.len(), |i| from + i);
        let rest = &self.text[from..end];
        let trimmed = rest.trim();
        if trimmed.starts_with("//") || (trimmed.starts_with("/*") && trimmed.ends_with("*/")) {
            rest.trim_end_matches('\r').to_owned()
        } else {
            String::new()
        }
    }

    /// Where the line of a member ends: the line break after its value,
    /// comma and comment, or right after them when more follows on the
    /// line.
    fn line_end(&self, member: &Member) -> usize {
        let from = self
            .comma_after(member.value.end)
            .map_or(member.value.end, |comma| comma + 1);
        let end = self.text[from..]
            .find('\n')
            .map_or(self.text.len(), |i| from + i);
        let rest = self.text[from..end].trim();
        if rest.is_empty()
            || rest.starts_with("//")
            || (rest.starts_with("/*") && rest.ends_with("*/"))
        {
            // Before the line break, without a carriage return.
            if end > from && self.text.as_bytes()[end - 1] == b'\r' {
                end - 1
            } else {
                end
            }
        } else {
            from
        }
    }

    fn array(&self, node: &Node, items: &[Node], target: &[Value]) -> String {
        let values: Vec<Value> = items.iter().map(Node::value).collect();
        if items.len() == target.len() {
            let parts = items
                .iter()
                .zip(target)
                .map(|(item, value)| (item.start, item.end, self.rewrite(item, value)))
                .collect();
            return self.splice(node, parts);
        }
        if !items.is_empty()
            && target.len() > items.len()
            && values.iter().zip(target).all(|(a, b)| a.same(b))
        {
            let last = items.last().expect("not empty");
            let multiline = self.multiline(node);
            let indent = self.indent_at(last.start).to_owned();
            let mut with = String::new();
            for value in &target[items.len()..] {
                if multiline {
                    with.push(',');
                    with.push_str(&self.layout.newline);
                    with.push_str(&indent);
                    with.push_str(&render_at(value, self.layout, &indent));
                } else {
                    with.push_str(", ");
                    with.push_str(&render_inline(value));
                }
            }
            return self.splice(node, vec![(last.end, last.end, with)]);
        }
        self.fresh(node, &Value::Array(target.to_vec()))
    }
}
