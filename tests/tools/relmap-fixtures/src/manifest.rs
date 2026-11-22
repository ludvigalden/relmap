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
    /// Stdout does not contain this text.
    StdoutLacks(String),
    /// Stderr does not contain this text.
    StderrLacks(String),
    /// The `error[CODE]` lines of stderr name exactly these codes, sorted.
    Errors(Vec<String>),
    NoNode {
        file: String,
        node: String,
    },
    /// Stdout is one JSON document equal to the one in this file of the
    /// composed tree: objects compare as maps, arrays in order.
    Json(String),
    /// Stdout is one JSON document equal to the one in this file of the
    /// committed fixture, read before composition, so a scenario's
    /// `expected/` directory, which composition drops, is reachable.
    JsonFixture(String),
    /// The value one JSON pointer selects in stdout equals the value
    /// the same pointer selects in this file of the composed tree.
    JsonAt {
        file: String,
        pointer: String,
    },
    /// The run wrote `file` in the composed tree, and it equals
    /// `oracle` of the committed fixture, read before composition: a
    /// `.json` oracle compares as `json` does, any other byte for byte.
    Written {
        file: String,
        oracle: String,
    },
    /// Stdout equals this file of the committed fixture, read before
    /// composition, byte for byte: a `.json` oracle compares as `json`
    /// does first, so a content difference names its JSON pointer.
    StdoutBytes(String),
    /// Stdout is JSON lines equal, record by record, to the lines of
    /// this file of the committed fixture, once what differs from run
    /// to run is levelled.
    Records(String),
    /// A file of the composed tree holds this text after the run.
    FileHolds {
        file: String,
        text: String,
    },
    /// A file of the composed tree does not hold this text after the
    /// run.
    FileLacks {
        file: String,
        text: String,
    },
    /// Nothing exists at this path of the composed tree after the run.
    NoFile(String),
    /// No file lies at or below this path after the run; directories
    /// may.
    NoFilesBelow(String),
    /// The most `start` lines of this file not yet followed by their
    /// `end` line, at any point, is this number: how many of the
    /// commands that logged there ran at once.
    Overlap {
        file: String,
        most: usize,
    },
}

/// A command run in the composed tree before the case's own.
#[derive(Debug)]
pub(crate) struct Step {
    /// The program and its arguments.
    pub(crate) command: Vec<String>,
    /// Whether the step must exit 0 for the case to go on.
    pub(crate) must_pass: bool,
}

/// A layer: a directory under tests/fixtures, and where in the composed
/// tree it lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layer {
    pub(crate) dir: String,
    /// A directory of the composed tree; absent, its root.
    pub(crate) at: Option<String>,
}

/// What a case's remote holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RemoteTags {
    /// A tab-separated file of the composed tree: tag, fixture commit,
    /// identity.
    pub(crate) file: String,
    /// Whether the work tree holds the tags too, as after a fetch.
    pub(crate) fetched: bool,
}

#[derive(Debug)]
pub(crate) struct Case {
    pub(crate) name: String,
    /// The line of the manifest its `case NAME` stands on, from 1.
    pub(crate) line: usize,
    pub(crate) kind: Kind,
    pub(crate) fixture: String,
    pub(crate) overlay: Option<String>,
    /// Directories under tests/fixtures copied over the fixture in the
    /// order written, each at the root of the composed tree or at the
    /// directory its `at=` names.
    pub(crate) layers: Vec<Layer>,
    /// Programs the case's PATH must not resolve.
    pub(crate) path_without: Vec<String>,
    /// Files of the composed tree removed before the case runs.
    pub(crate) remove: Vec<String>,
    /// Files of the composed tree moved before the case runs, as
    /// `(from, to)`: how a fixture ships a `.gitignore` or a `.git/`
    /// file, which this repository could not hold under that name.
    pub(crate) renames: Vec<(String, String)>,
    /// Symbolic links made in the composed tree before the case runs,
    /// as `(link, target)`, the target as the link holds it: a fixture
    /// is plain files, so a link exists only where a case makes one.
    pub(crate) symlinks: Vec<(String, String)>,
    /// A directory of the fixture tree copied to the case's config home
    /// (`$XDG_CONFIG_HOME`): the place a case's global git configuration
    /// and default excludes file come from, outside the walked tree.
    pub(crate) config_home: Option<String>,
    /// Run inside the fixture's materialised history: `Some(None)` at
    /// the main branch, `Some(Some(hash))` with HEAD at that fixture
    /// commit.
    pub(crate) in_history: Option<Option<String>>,
    /// Serve a remote for an in-history case: a bare repository with
    /// the mapped commits and one annotated tag per row of the file, as
    /// the work tree's `origin`; unfetched tags exist only there.
    pub(crate) remote_tags: Option<RemoteTags>,
    /// Make the materialised history a shallow checkout: every branch
    /// and HEAD cut at this many commits, the objects behind the cut
    /// absent, as `git clone --depth` leaves them.
    pub(crate) shallow: Option<u32>,
    /// Commands run in the composed tree, in order, before the case's.
    pub(crate) steps: Vec<Step>,
    /// Variables set for the steps and the case's command.
    pub(crate) env: Vec<(String, String)>,
    /// Variables removed for the steps and the case's command.
    pub(crate) unset: Vec<String>,
    /// The directory of the composed tree the case's command runs in.
    pub(crate) cwd: Option<String>,
    /// A signal sent to the case's command once a file of the composed
    /// tree exists, as `(signal, file)`.
    pub(crate) signal: Option<(String, String)>,
    /// Seconds the harness waits after the case's command ends before
    /// it checks the expectations: room for anything the command left
    /// running to show itself.
    pub(crate) settle: Option<f64>,
    pub(crate) command: Vec<String>,
    pub(crate) expects: Vec<Expect>,
}

struct Draft {
    line: usize,
    name: String,
    kind: Option<Kind>,
    fixture: Option<String>,
    overlay: Option<String>,
    layers: Vec<Layer>,
    path_without: Vec<String>,
    remove: Vec<String>,
    renames: Vec<(String, String)>,
    symlinks: Vec<(String, String)>,
    config_home: Option<String>,
    in_history: Option<Option<String>>,
    remote_tags: Option<RemoteTags>,
    shallow: Option<u32>,
    steps: Vec<Step>,
    env: Vec<(String, String)>,
    unset: Vec<String>,
    cwd: Option<String>,
    signal: Option<(String, String)>,
    settle: Option<f64>,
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
        if kind != Kind::Relmap && self.in_history.is_some() {
            return Err(at("only a relmap case runs in history"));
        }
        if self.remote_tags.is_some() && self.in_history.is_none() {
            return Err(at(
                "`remote-tags` needs `in-history`: it serves the materialised history",
            ));
        }
        if self.shallow.is_some() && self.in_history.is_none() {
            return Err(at(
                "`shallow` needs `in-history`: it cuts the materialised history",
            ));
        }
        if self.shallow.is_some() && self.remote_tags.is_some() {
            return Err(at(
                "`shallow` and `remote-tags` do not combine: the shallow checkout keeps no remote",
            ));
        }
        if self.config_home.is_some()
            && (self.kind != Some(Kind::Relmap) || self.in_history.is_some())
        {
            return Err(at(
                "`config-home` needs a relmap case outside history: the materialised \
                 history fences the global git configuration away",
            ));
        }
        Ok(Case {
            name: self.name,
            line: self.line,
            kind,
            fixture,
            overlay: self.overlay,
            layers: self.layers,
            path_without: self.path_without,
            remove: self.remove,
            renames: self.renames,
            symlinks: self.symlinks,
            config_home: self.config_home,
            in_history: self.in_history,
            remote_tags: self.remote_tags,
            shallow: self.shallow,
            steps: self.steps,
            env: self.env,
            unset: self.unset,
            cwd: self.cwd,
            signal: self.signal,
            settle: self.settle,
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
                layers: Vec::new(),
                path_without: Vec::new(),
                remove: Vec::new(),
                renames: Vec::new(),
                symlinks: Vec::new(),
                config_home: None,
                in_history: None,
                remote_tags: None,
                shallow: None,
                steps: Vec::new(),
                env: Vec::new(),
                unset: Vec::new(),
                cwd: None,
                signal: None,
                settle: None,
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
            "layer" => {
                let value = need("a directory")?;
                let mut words = value.split_whitespace();
                let dir = safe_relative(line, words.next().unwrap_or_default())?;
                let at = match words.next() {
                    None => None,
                    Some(word) => match word.strip_prefix("at=") {
                        Some(at) => Some(safe_relative(line, at)?),
                        None => {
                            return Err(format!(
                                "line {line}: `layer` takes a directory and an optional at=DIR, not {word}"
                            ));
                        }
                    },
                };
                if words.next().is_some() {
                    return Err(format!(
                        "line {line}: `layer` takes a directory and an optional at=DIR"
                    ));
                }
                current.layers.push(Layer { dir, at });
            }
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
            "remove" => current.remove.push(safe_relative(line, &need("a file")?)?),
            "rename" => {
                let value = need("a `from` and a `to` path")?;
                let mut words = value.split_whitespace();
                let from = safe_relative(line, words.next().unwrap_or_default())?;
                let to = safe_relative(line, words.next().unwrap_or_default())?;
                if words.next().is_some() {
                    return Err(format!("line {line}: `rename` takes two paths"));
                }
                current.renames.push((from, to));
            }
            "symlink" => {
                let value = need("a link path and a target")?;
                let mut words = value.split_whitespace();
                let link = safe_relative(line, words.next().unwrap_or_default())?;
                let target = safe_relative(line, words.next().unwrap_or_default())?;
                if words.next().is_some() {
                    return Err(format!("line {line}: `symlink` takes two paths"));
                }
                current.symlinks.push((link, target));
            }
            "config-home" => {
                if current.config_home.is_some() {
                    return Err(format!("line {line}: `config-home` is given twice"));
                }
                current.config_home = Some(safe_relative(line, &need("a directory")?)?);
            }
            "in-history" => {
                if current.in_history.is_some() {
                    return Err(format!("line {line}: `in-history` is given twice"));
                }
                current.in_history = Some(if rest.is_empty() {
                    None
                } else if rest.len() == 40 && rest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    Some(rest.to_owned())
                } else {
                    return Err(format!(
                        "line {line}: `in-history` takes nothing or a 40-hex fixture hash"
                    ));
                });
            }
            "remote-tags" => {
                if current.remote_tags.is_some() {
                    return Err(format!("line {line}: `remote-tags` is given twice"));
                }
                let value = need("a file and an optional mode")?;
                let mut words = value.split_whitespace();
                let file = safe_relative(line, words.next().unwrap_or_default())?;
                let fetched = match words.next() {
                    None => true,
                    Some("unfetched") => false,
                    Some(other) => {
                        return Err(format!(
                            "line {line}: `remote-tags` takes `unfetched`, not {other}"
                        ));
                    }
                };
                if words.next().is_some() {
                    return Err(format!(
                        "line {line}: `remote-tags` takes a file and one mode"
                    ));
                }
                current.remote_tags = Some(RemoteTags { file, fetched });
            }
            "shallow" => {
                if current.shallow.is_some() {
                    return Err(format!("line {line}: `shallow` is given twice"));
                }
                current.shallow = Some(
                    need("a depth")?
                        .parse()
                        .ok()
                        .filter(|depth| *depth > 0)
                        .ok_or_else(|| {
                            format!("line {line}: `shallow` takes a depth of 1 or more")
                        })?,
                );
            }
            "step" | "try" => {
                current.steps.push(Step {
                    command: need("a program and its arguments")?
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                    must_pass: key == "step",
                });
            }
            "env" => {
                let value = need("a name and a value")?;
                let (name, value) = value.split_once(' ').unwrap_or((value.as_str(), ""));
                current.env.push((name.to_owned(), value.trim().to_owned()));
            }
            "unset" => current.unset.extend(
                need("variable names")?
                    .split_whitespace()
                    .map(str::to_owned),
            ),
            "cwd" => current.cwd = Some(safe_relative(line, &need("a directory")?)?),
            "signal" => {
                let value = need("a signal name and a file")?;
                let mut words = value.split_whitespace();
                let (Some(signal), Some(file), None) = (words.next(), words.next(), words.next())
                else {
                    return Err(format!(
                        "line {line}: `signal` needs a signal name and a file"
                    ));
                };
                current.signal = Some((signal.to_owned(), safe_relative(line, file)?));
            }
            "settle" => {
                let value = need("a number of seconds")?;
                let seconds: f64 = value
                    .trim()
                    .parse()
                    .ok()
                    .filter(|seconds: &f64| (0.0..=30.0).contains(seconds))
                    .ok_or_else(|| format!("line {line}: `settle` needs seconds from 0 to 30"))?;
                current.settle = Some(seconds);
            }
            "records" => current
                .expects
                .push(Expect::Records(safe_relative(line, &need("a file")?)?)),
            "file-holds" | "file-lacks" => {
                let value = need("a file and a text")?;
                let (file, text) = value
                    .split_once(' ')
                    .ok_or_else(|| format!("line {line}: `{key}` needs a file and a text"))?;
                let file = after_run(line, file)?;
                // `\n` in the text is a line break.
                let text = text.trim().replace("\\n", "\n");
                current.expects.push(if key == "file-holds" {
                    Expect::FileHolds { file, text }
                } else {
                    Expect::FileLacks { file, text }
                });
            }
            "no-file" => current
                .expects
                .push(Expect::NoFile(after_run(line, &need("a path")?)?)),
            "overlap" => {
                let value = need("a file and a number")?;
                let mut words = value.split_whitespace();
                let (Some(file), Some(most), None) = (words.next(), words.next(), words.next())
                else {
                    return Err(format!("line {line}: `overlap` needs a file and a number"));
                };
                current.expects.push(Expect::Overlap {
                    file: after_run(line, file)?,
                    most: most
                        .parse()
                        .map_err(|_| format!("line {line}: {most} is not a number"))?,
                });
            }
            "no-files-below" => {
                // The case's own directory is a place to look too: the
                // temporary files of a run lie there.
                let path = after_run(line, &need("a path")?)?;
                current.expects.push(Expect::NoFilesBelow(path));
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
            "stdout-lacks" => current.expects.push(Expect::StdoutLacks(need("text")?)),
            "stderr-lacks" => current.expects.push(Expect::StderrLacks(need("text")?)),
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
            "json-fixture" => current
                .expects
                .push(Expect::JsonFixture(safe_relative(line, &need("a file")?)?)),
            "stdout-bytes" => current.expects.push(Expect::StdoutBytes(safe_relative(
                line,
                &need("an oracle")?,
            )?)),
            "json-at" => {
                let value = need("a file and a JSON pointer")?;
                let (file, pointer) = value.split_once(' ').ok_or_else(|| {
                    format!("line {line}: `json-at` needs a file and a JSON pointer")
                })?;
                let pointer = pointer.trim().to_owned();
                if !pointer.starts_with('/') {
                    return Err(format!(
                        "line {line}: the JSON pointer {pointer} must start with /"
                    ));
                }
                current.expects.push(Expect::JsonAt {
                    file: safe_relative(line, file)?,
                    pointer,
                });
            }
            "written" => {
                let value = need("a written file and an oracle")?;
                let mut words = value.split_whitespace();
                let (Some(file), Some(oracle), None) = (words.next(), words.next(), words.next())
                else {
                    return Err(format!(
                        "line {line}: `written` needs a written file and an oracle"
                    ));
                };
                current.expects.push(Expect::Written {
                    file: after_run(line, file)?,
                    oracle: safe_relative(line, oracle)?,
                });
            }
            other => return Err(format!("line {line}: unknown field {other}")),
        }
    }
    if let Some(done) = draft.take() {
        cases.push(done.finish()?);
    }
    Ok(cases)
}

/// A path an expectation looks at after the run: in the composed tree,
/// or, written `%case%/PATH`, in the case's own directory.
fn after_run(line: usize, path: &str) -> Result<String, String> {
    safe_relative(line, path.strip_prefix("%case%/").unwrap_or(path))?;
    Ok(path.to_owned())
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
