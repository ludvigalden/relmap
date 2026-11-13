//! `{name}` placeholders, bound in two stages: what is known when a
//! recipe is normalised, and what is only known while it runs.

#[derive(Clone, Debug, PartialEq, Eq)]
enum Seg {
    Lit(String),
    Var(String),
}

/// A parsed template string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Template(Vec<Seg>);

impl Template {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut segs = Vec::new();
        let mut lit = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    lit.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    lit.push('}');
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) if c.is_ascii_alphanumeric() || "._-".contains(c) => {
                                name.push(c);
                            }
                            _ => {
                                return Err(format!("`{text}`: unclosed or malformed placeholder"));
                            }
                        }
                    }
                    if name.is_empty() {
                        return Err(format!("`{text}`: empty placeholder"));
                    }
                    if !lit.is_empty() {
                        segs.push(Seg::Lit(std::mem::take(&mut lit)));
                    }
                    segs.push(Seg::Var(name));
                }
                '}' => return Err(format!("`{text}`: a literal `}}` is written `}}}}`")),
                c => lit.push(c),
            }
        }
        if !lit.is_empty() {
            segs.push(Seg::Lit(lit));
        }
        Ok(Self(segs))
    }

    /// Replaces every placeholder `lookup` knows; the rest stay.
    pub(crate) fn bind(mut self, lookup: &dyn Fn(&str) -> Option<String>) -> Self {
        for seg in &mut self.0 {
            if let Seg::Var(name) = seg
                && let Some(value) = lookup(name)
            {
                *seg = Seg::Lit(value);
            }
        }
        self
    }

    /// The placeholders still unbound.
    pub(crate) fn vars(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|seg| match seg {
            Seg::Var(name) => Some(name.as_str()),
            Seg::Lit(_) => None,
        })
    }

    /// The template written back, as hashed into an entry key.
    pub(crate) fn canonical(&self) -> String {
        let mut out = String::new();
        for seg in &self.0 {
            match seg {
                Seg::Lit(text) => out.push_str(&text.replace('{', "{{").replace('}', "}}")),
                Seg::Var(name) => {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                }
            }
        }
        out
    }

    /// The final string; a placeholder `lookup` does not know is an error.
    pub(crate) fn finish(&self, lookup: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
        let mut out = String::new();
        for seg in &self.0 {
            match seg {
                Seg::Lit(text) => out.push_str(text),
                Seg::Var(name) => match lookup(name) {
                    Some(value) => out.push_str(&value),
                    None => return Err(format!("unknown placeholder `{{{name}}}`")),
                },
            }
        }
        Ok(out)
    }
}
