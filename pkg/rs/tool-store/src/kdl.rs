//! A small reader and writer for the KDL the local lock is written in.
//!
//! It reads nodes with arguments, `key=value` properties and `{ … }`
//! children; quoted, raw (`#"…"#`) and bare strings; integers; `#true`,
//! `#false`, `#null`; `//` and `/* */` comments; `;` and `\` line
//! continuation. Multi-line strings, type annotations and `/-` are not
//! read. That is the whole of what the lock uses.

use std::fmt::Write as _;

/// A KDL value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A string, however it was written.
    Str(String),
    /// An integer.
    Int(i64),
    /// `#true` or `#false`.
    Bool(bool),
    /// `#null`.
    Null,
}

impl Value {
    /// The value as text: a string's content, a number's digits.
    pub fn text(&self) -> String {
        match self {
            Self::Str(text) => text.clone(),
            Self::Int(n) => n.to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Null => String::new(),
        }
    }
}

/// A KDL node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    /// The node's name.
    pub name: String,
    /// Positional arguments.
    pub args: Vec<Value>,
    /// Properties, in source order.
    pub props: Vec<(String, Value)>,
    /// Child nodes.
    pub children: Vec<Node>,
}

impl Node {
    /// The property `key`, if written.
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    /// The property `key` as text.
    pub fn prop_text(&self, key: &str) -> Option<String> {
        self.prop(key).map(Value::text)
    }

    /// The argument at `index` as text.
    pub fn arg(&self, index: usize) -> Option<String> {
        self.args.get(index).map(Value::text)
    }

    /// Every argument as text.
    pub fn arg_texts(&self) -> Vec<String> {
        self.args.iter().map(Value::text).collect()
    }

    /// The children named `name`.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |child| child.name == name)
    }
}

/// Parses a document into its top-level nodes.
pub fn parse(text: &str) -> Result<Vec<Node>, String> {
    let mut reader = Reader {
        chars: text.chars().collect(),
        at: 0,
        line: 1,
    };
    let nodes = reader.nodes(false)?;
    Ok(nodes)
}

/// A string as a quoted KDL string.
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
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    line: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek2(&self) -> Option<char> {
        self.chars.get(self.at + 1).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn fail<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("line {}: {what}", self.line))
    }

    /// Skips spaces and comments; with `newlines`, line ends too.
    fn skip(&mut self, newlines: bool) -> Result<(), String> {
        loop {
            match (self.peek(), self.peek2()) {
                (Some(' ' | '\t' | '\u{feff}'), _) => {
                    self.bump();
                }
                (Some('\n' | '\r' | ';'), _) if newlines => {
                    self.bump();
                }
                (Some('\\'), _) => {
                    self.bump();
                    while matches!(self.peek(), Some(' ' | '\t' | '\r')) {
                        self.bump();
                    }
                    if self.peek() == Some('\n') {
                        self.bump();
                    }
                }
                (Some('/'), Some('/')) => {
                    while !matches!(self.peek(), None | Some('\n')) {
                        self.bump();
                    }
                }
                (Some('/'), Some('*')) => {
                    self.bump();
                    self.bump();
                    loop {
                        match (self.bump(), self.peek()) {
                            (Some('*'), Some('/')) => {
                                self.bump();
                                break;
                            }
                            (None, _) => return self.fail("unclosed comment"),
                            _ => {}
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn nodes(&mut self, nested: bool) -> Result<Vec<Node>, String> {
        let mut out = Vec::new();
        loop {
            self.skip(true)?;
            match self.peek() {
                None if nested => return self.fail("unclosed `{`"),
                None => return Ok(out),
                Some('}') if nested => {
                    self.bump();
                    return Ok(out);
                }
                Some('}') => return self.fail("unexpected `}`"),
                Some(_) => out.push(self.node()?),
            }
        }
    }

    fn node(&mut self) -> Result<Node, String> {
        let name = match self.value()? {
            Value::Str(name) => name,
            _ => return self.fail("a node name must be a string"),
        };
        let mut node = Node {
            name,
            ..Node::default()
        };
        loop {
            self.skip(false)?;
            match self.peek() {
                None | Some('\n' | '\r' | ';') => return Ok(node),
                Some('}') => return Ok(node),
                Some('{') => {
                    self.bump();
                    node.children = self.nodes(true)?;
                    return Ok(node);
                }
                Some(_) => {
                    let value = self.value()?;
                    if self.peek() == Some('=') {
                        self.bump();
                        let Value::Str(key) = value else {
                            return self.fail("a property name must be a string");
                        };
                        let value = self.value()?;
                        node.props.push((key, value));
                    } else {
                        node.args.push(value);
                    }
                }
            }
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.peek() {
            Some('"') => {
                self.bump();
                self.quoted().map(Value::Str)
            }
            Some('#') => {
                let mut hashes = 0;
                while self.peek() == Some('#') {
                    self.bump();
                    hashes += 1;
                }
                if self.peek() == Some('"') {
                    self.bump();
                    return self.raw(hashes).map(Value::Str);
                }
                let word = self.bare();
                match word.as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    "null" => Ok(Value::Null),
                    _ => self.fail("unknown `#` keyword"),
                }
            }
            Some(_) => {
                let word = self.bare();
                if word.is_empty() {
                    return self.fail("expected a value");
                }
                let digits = word.strip_prefix(['-', '+']).unwrap_or(&word);
                if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '_') {
                    return match word.replace('_', "").parse() {
                        Ok(n) => Ok(Value::Int(n)),
                        Err(_) => self.fail("integer out of range"),
                    };
                }
                Ok(Value::Str(word))
            }
            None => self.fail("expected a value"),
        }
    }

    fn bare(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_whitespace() || "={};\"\\".contains(c) {
                break;
            }
            out.push(c);
            self.bump();
        }
        out
    }

    fn quoted(&mut self) -> Result<String, String> {
        let mut out = String::new();
        loop {
            match self.bump() {
                None | Some('\n') => return self.fail("unclosed string"),
                Some('"') => return Ok(out),
                Some('\\') => match self.bump() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('s') => out.push(' '),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('u') => {
                        if self.bump() != Some('{') {
                            return self.fail("malformed `\\u{…}`");
                        }
                        let mut hex = String::new();
                        loop {
                            match self.bump() {
                                Some('}') => break,
                                Some(c) if c.is_ascii_hexdigit() => hex.push(c),
                                _ => return self.fail("malformed `\\u{…}`"),
                            }
                        }
                        match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            Some(c) => out.push(c),
                            None => return self.fail("malformed `\\u{…}`"),
                        }
                    }
                    _ => return self.fail("unknown escape"),
                },
                Some(c) => out.push(c),
            }
        }
    }

    fn raw(&mut self, hashes: usize) -> Result<String, String> {
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return self.fail("unclosed raw string"),
                Some('"') => {
                    let closes = (0..hashes).all(|i| self.chars.get(self.at + i) == Some(&'#'));
                    if closes {
                        self.at += hashes;
                        return Ok(out);
                    }
                    out.push('"');
                }
                Some(c) => out.push(c),
            }
        }
    }
}
