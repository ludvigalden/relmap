//! A small non-validating XML reader for JUnit reports. Comments,
//! processing instructions and doctypes are skipped; no external entity
//! is read.

/// An element with its attributes, child elements and own text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
    /// The text directly inside the element, CDATA included.
    pub text: String,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The name without a namespace prefix.
    pub fn local_name(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or(&self.name)
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children
            .iter()
            .find(|child| child.local_name() == name)
    }

    /// Every descendant with the given local name, in document order.
    pub fn descendants<'a>(&'a self, name: &str, out: &mut Vec<&'a Element>) {
        for child in &self.children {
            if child.local_name() == name {
                out.push(child);
            }
            child.descendants(name, out);
        }
    }
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let Some(end) = tail.find(';').filter(|end| *end <= 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| entity.strip_prefix('#').map(|dec| dec.parse::<u32>()))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn skip_whitespace(&mut self) {
        let trimmed = self.rest().trim_start();
        self.at = self.text.len() - trimmed.len();
    }

    fn skip_past(&mut self, end: &str) -> Result<(), String> {
        match self.rest().find(end) {
            Some(found) => {
                self.at += found + end.len();
                Ok(())
            }
            None => Err(format!("no {end:?} closes what opens at byte {}", self.at)),
        }
    }

    /// Skips comments, processing instructions and declarations.
    fn skip_misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_whitespace();
            let rest = self.rest();
            if rest.starts_with("<?") {
                self.skip_past("?>")?;
            } else if rest.starts_with("<!--") {
                self.skip_past("-->")?;
            } else if rest.starts_with("<!") && !rest.starts_with("<![CDATA[") {
                // A document type declaration, with or without an
                // internal subset.
                let close = rest.find('>').ok_or("an unclosed declaration")?;
                match rest[..close].find('[') {
                    Some(_) => self.skip_past("]>")?,
                    None => self.at += close + 1,
                }
            } else {
                return Ok(());
            }
        }
    }

    fn name(&mut self) -> Result<String, String> {
        let rest = self.rest();
        let end = rest
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '>' | '/' | '='))
            .unwrap_or(rest.len());
        if end == 0 {
            return Err(format!("a name is expected at byte {}", self.at));
        }
        self.at += end;
        Ok(rest[..end].to_string())
    }

    fn element(&mut self, depth: usize) -> Result<Element, String> {
        if depth > 256 {
            return Err("elements nest too deeply".to_string());
        }
        self.at += 1; // '<'
        let mut element = Element {
            name: self.name()?,
            ..Element::default()
        };
        loop {
            self.skip_whitespace();
            let rest = self.rest();
            if let Some(after) = rest.strip_prefix("/>") {
                self.at = self.text.len() - after.len();
                return Ok(element);
            }
            if rest.starts_with('>') {
                self.at += 1;
                break;
            }
            if rest.is_empty() {
                return Err(format!("<{}> is not closed", element.name));
            }
            let key = self.name()?;
            self.skip_whitespace();
            if !self.rest().starts_with('=') {
                return Err(format!(
                    "attribute {key} of <{}> has no value",
                    element.name
                ));
            }
            self.at += 1;
            self.skip_whitespace();
            let quote = self
                .rest()
                .chars()
                .next()
                .filter(|ch| matches!(ch, '"' | '\''))
                .ok_or("an unquoted attribute value")?;
            self.at += 1;
            let end = self
                .rest()
                .find(quote)
                .ok_or("an unclosed attribute value")?;
            element
                .attributes
                .push((key, unescape(&self.rest()[..end])));
            self.at += end + 1;
        }
        loop {
            let rest = self.rest();
            let Some(open) = rest.find('<') else {
                return Err(format!("<{}> is not closed", element.name));
            };
            element.text.push_str(&unescape(&rest[..open]));
            self.at += open;
            let rest = self.rest();
            if let Some(after) = rest.strip_prefix("<![CDATA[") {
                let end = after.find("]]>").ok_or("an unclosed CDATA section")?;
                element.text.push_str(&after[..end]);
                self.at += 9 + end + 3;
            } else if rest.starts_with("</") {
                self.skip_past(">")?;
                return Ok(element);
            } else if rest.starts_with("<!--") {
                self.skip_past("-->")?;
            } else if rest.starts_with("<?") {
                self.skip_past("?>")?;
            } else {
                element.children.push(self.element(depth + 1)?);
            }
        }
    }
}

/// Reads the document's root element.
pub fn parse(text: &str) -> Result<Element, String> {
    let mut reader = Reader { text, at: 0 };
    reader.skip_misc()?;
    if !reader.rest().starts_with('<') {
        return Err("no XML element in the output".to_string());
    }
    reader.element(0)
}

/// Every document of a text that holds several one after another, as a
/// tool that writes one report per test class gives them when they are
/// printed together: each document's own declaration is skipped, and
/// text between documents that is not markup ends the reading.
pub fn parse_all(text: &str) -> Result<Vec<Element>, String> {
    let mut reader = Reader { text, at: 0 };
    let mut out = Vec::new();
    loop {
        reader.skip_misc()?;
        if !reader.rest().starts_with('<') {
            break;
        }
        out.push(reader.element(0)?);
    }
    if out.is_empty() {
        return Err("no XML element in the output".to_string());
    }
    Ok(out)
}
