//! The line-oriented case manifest; its grammar is documented in the
//! header of `tests/fixtures/cases.txt`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Relmap,
    Kdlith,
    History,
    /// The first `run` word is a program resolved through the case's
    /// PATH; used to show what a case environment can and cannot run.
    Program,
}

#[derive(Debug)]
pub(crate) enum Expect {
    Exit(i32),
    Stdout(String),
    Stderr(String),
    /// The `error[CODE]` lines of stderr name exactly these codes, sorted.
    Errors(Vec<String>),
    NoNode {
        file: String,
        node: String,
    },
    /// Stdout is one JSON document equal to the one in this file of the
    /// composed tree: objects compare as maps, arrays in order.
    Json(String),
}

#[derive(Debug)]
pub(crate) struct Case {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) fixture: String,
    pub(crate) overlay: Option<String>,
    pub(crate) layer: Option<String>,
    /// Programs the case's PATH must not resolve.
    pub(crate) path_without: Vec<String>,
    pub(crate) command: Vec<String>,
    pub(crate) expects: Vec<Expect>,
}

struct Draft {
    line: usize,
    name: String,
    kind: Option<Kind>,
    fixture: Option<String>,
    overlay: Option<String>,
    layer: Option<String>,
    path_without: Vec<String>,
    command: Vec<String>,
    expects: Vec<Expect>,
}

impl Draft {
    fn finish(self) -> Result<Case, String> {
        let at = |what: &str| format!("case {} (line {}): {what}", self.name, self.line);
        let kind = self.kind.ok_or_else(|| at("no kind"))?;
        let fixture = self.fixture.ok_or_else(|| at("no fixture"))?;
        if self.expects.is_empty() {
            return Err(at(
                "no expectation; a case that checks nothing proves nothing",
            ));
        }
        if kind != Kind::History && self.command.is_empty() {
            return Err(at("no run line"));
        }
        if kind == Kind::History && !self.command.is_empty() {
            return Err(at("a history case takes no run line"));
        }
        if kind == Kind::History && !self.path_without.is_empty() {
            return Err(at("a history case needs git; it takes no path-without"));
        }
        Ok(Case {
            name: self.name,
            kind,
            fixture,
            overlay: self.overlay,
            layer: self.layer,
            path_without: self.path_without,
            command: self.command,
            expects: self.expects,
        })
    }
}

pub(crate) fn parse(text: &str) -> Result<Vec<Case>, String> {
    let mut cases: Vec<Case> = Vec::new();
    let mut draft: Option<Draft> = None;
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (key, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
        let rest = rest.trim();
        if !raw.starts_with([' ', '\t']) {
            if key != "case" || rest.is_empty() || rest.contains(' ') {
                return Err(format!("line {line}: expected `case NAME`"));
            }
            if let Some(done) = draft.take() {
                cases.push(done.finish()?);
            }
            if cases.iter().any(|case| case.name == rest) {
                return Err(format!("line {line}: case {rest} is declared twice"));
            }
            draft = Some(Draft {
                line,
                name: rest.to_owned(),
                kind: None,
                fixture: None,
                overlay: None,
                layer: None,
                path_without: Vec::new(),
                command: Vec::new(),
                expects: Vec::new(),
            });
            continue;
        }
        let current = draft
            .as_mut()
            .ok_or_else(|| format!("line {line}: a field before any case"))?;
        let need = |what: &str| {
            if rest.is_empty() {
                Err(format!("line {line}: `{key}` needs {what}"))
            } else {
                Ok(rest.to_owned())
            }
        };
        match key {
            "kind" => {
                current.kind = Some(match rest {
                    "relmap" => Kind::Relmap,
                    "kdlith" => Kind::Kdlith,
                    "history" => Kind::History,
                    "program" => Kind::Program,
                    other => return Err(format!("line {line}: unknown kind {other}")),
                });
            }
            "fixture" => current.fixture = Some(safe_relative(line, &need("a directory")?)?),
            "overlay" => current.overlay = Some(safe_relative(line, &need("a name")?)?),
            "layer" => current.layer = Some(safe_relative(line, &need("a directory")?)?),
            "path-without" => {
                for program in need("program names")?.split_whitespace() {
                    if program.contains('/') {
                        return Err(format!(
                            "line {line}: {program} must be a bare program name"
                        ));
                    }
                    current.path_without.push(program.to_owned());
                }
            }
            "run" => {
                current.command = need("arguments")?
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
            }
            "exit" => {
                let code = need("a code")?;
                let code = code
                    .parse()
                    .map_err(|_| format!("line {line}: exit code {code} is not an integer"))?;
                current.expects.push(Expect::Exit(code));
            }
            "stdout" => current.expects.push(Expect::Stdout(need("text")?)),
            "stderr" => current.expects.push(Expect::Stderr(need("text")?)),
            "errors" => {
                // No codes asserts a run without any error line.
                let mut codes: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
                codes.sort();
                current.expects.push(Expect::Errors(codes));
            }
            "absent" => {
                let value = need("a file and a node name")?;
                let (file, node) = value
                    .split_once(' ')
                    .ok_or_else(|| format!("line {line}: `absent` needs a file and a node name"))?;
                current.expects.push(Expect::NoNode {
                    file: safe_relative(line, file)?,
                    node: node.trim().to_owned(),
                });
            }
            "json" => current
                .expects
                .push(Expect::Json(safe_relative(line, &need("a file")?)?)),
            other => return Err(format!("line {line}: unknown field {other}")),
        }
    }
    if let Some(done) = draft.take() {
        cases.push(done.finish()?);
    }
    Ok(cases)
}

/// A manifest path names a place inside the fixture tree: relative, and
/// with no parent step.
fn safe_relative(line: usize, path: &str) -> Result<String, String> {
    let escapes =
        path.starts_with('/') || path.split('/').any(|part| part == ".." || part.is_empty());
    if escapes {
        Err(format!(
            "line {line}: {path} must be a relative path inside the fixture"
        ))
    } else {
        Ok(path.to_owned())
    }
}
