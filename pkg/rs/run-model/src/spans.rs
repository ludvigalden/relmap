//! The comments of a text by its language, as byte spans, for the scan
//! to read a pattern in comments alone. Pure; each grammar approximated.

/// How a language writes its comments and strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// `//` and `/* */`, with quoted strings; the flags are the
    /// language's own.
    CFamily {
        line: bool,
        nested: bool,
        backtick: Backtick,
    },
    Rust,
    Python,
    Shell,
    Yaml,
    Toml,
    Kdl,
    /// `<!-- -->` in HTML and XML.
    Markup,
    /// `<!-- -->` outside code blocks and code spans.
    Markdown,
}

/// What a backtick opens in a C-family language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backtick {
    Code,
    /// Go's raw string: no escapes.
    Raw,
    /// A JavaScript template: backslash escapes.
    Template,
}

const C: Language = Language::CFamily {
    line: true,
    nested: false,
    backtick: Backtick::Code,
};

/// The extensions each language is read for.
const EXTENSIONS: [(&str, Language); 46] = [
    (
        "go",
        Language::CFamily {
            line: true,
            nested: false,
            backtick: Backtick::Raw,
        },
    ),
    ("js", JS),
    ("jsx", JS),
    ("mjs", JS),
    ("cjs", JS),
    ("ts", JS),
    ("tsx", JS),
    ("mts", JS),
    ("cts", JS),
    ("vue", JS),
    ("svelte", JS),
    ("c", C),
    ("h", C),
    ("cc", C),
    ("cxx", C),
    ("hh", C),
    ("hxx", C),
    ("cpp", C),
    ("hpp", C),
    ("java", C),
    ("kt", C),
    ("cs", C),
    ("proto", C),
    ("json", C),
    ("jsonc", C),
    ("json5", C),
    ("scss", C),
    ("less", C),
    (
        "css",
        Language::CFamily {
            line: false,
            nested: false,
            backtick: Backtick::Code,
        },
    ),
    (
        "swift",
        Language::CFamily {
            line: true,
            nested: true,
            backtick: Backtick::Code,
        },
    ),
    ("rs", Language::Rust),
    ("py", Language::Python),
    ("sh", Language::Shell),
    ("bash", Language::Shell),
    ("zsh", Language::Shell),
    ("ksh", Language::Shell),
    ("yaml", Language::Yaml),
    ("yml", Language::Yaml),
    ("toml", Language::Toml),
    ("kdl", Language::Kdl),
    ("html", Language::Markup),
    ("htm", Language::Markup),
    ("xml", Language::Markup),
    ("svg", Language::Markup),
    ("md", Language::Markdown),
    ("mdx", Language::Markdown),
];

const JS: Language = Language::CFamily {
    line: true,
    nested: false,
    backtick: Backtick::Template,
};

/// The extensions of prose documents: all of their text is for a
/// reader, as a comment is.
const PROSE: [&str; 3] = ["md", "mdx", "markdown"];

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
}

/// The language the file at `path` is read as, by its extension.
pub fn language(path: &str) -> Option<Language> {
    let extension = extension(path)?;
    if extension == "markdown" {
        return Some(Language::Markdown);
    }
    EXTENSIONS
        .iter()
        .find(|(name, _)| *name == extension)
        .map(|(_, language)| *language)
}

/// Whether the file at `path` is a prose document.
pub fn prose(path: &str) -> bool {
    extension(path).is_some_and(|extension| PROSE.contains(&extension.as_str()))
}

/// One comment: its bytes, delimiters included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// Every comment of `text` read as `language`, in order.
pub fn comments(text: &str, language: Language) -> Vec<Span> {
    let mut lexer = Lexer {
        b: text.as_bytes(),
        at: 0,
        found: Vec::new(),
    };
    match language {
        Language::CFamily {
            line,
            nested,
            backtick,
        } => lexer.cfamily(line, nested, backtick),
        Language::Rust => lexer.rust(),
        Language::Python => lexer.python(),
        Language::Shell => lexer.shell(),
        Language::Yaml => lexer.yaml(),
        Language::Toml => lexer.toml(),
        Language::Kdl => lexer.kdl(),
        Language::Markup => lexer.markup(false),
        Language::Markdown => lexer.markup(true),
    }
    lexer.found
}

fn ident(byte: u8) -> bool {
    byte == b'_' || byte.is_ascii_alphanumeric()
}

struct Lexer<'t> {
    b: &'t [u8],
    at: usize,
    found: Vec<Span>,
}

impl Lexer<'_> {
    fn peek(&self, offset: usize) -> Option<u8> {
        self.b.get(self.at + offset).copied()
    }

    fn starts(&self, with: &str) -> bool {
        self.b[self.at..].starts_with(with.as_bytes())
    }

    fn before(&self) -> Option<u8> {
        self.at.checked_sub(1).map(|at| self.b[at])
    }

    /// A comment from here to the end of the line, the break left out.
    fn line_comment(&mut self) {
        let start = self.at;
        while self.at < self.b.len() && self.b[self.at] != b'\n' {
            self.at += 1;
        }
        self.found.push(Span {
            start,
            end: self.at,
        });
    }

    /// A comment from here to `close`, nesting where `open` is given.
    fn block_comment(&mut self, open: &str, close: &str, nests: bool) {
        let start = self.at;
        self.at += open.len();
        let mut depth = 1;
        while self.at < self.b.len() {
            if nests && self.starts(open) {
                depth += 1;
                self.at += open.len();
            } else if self.starts(close) {
                depth -= 1;
                self.at += close.len();
                if depth == 0 {
                    break;
                }
            } else {
                self.at += 1;
            }
        }
        self.found.push(Span {
            start,
            end: self.at.min(self.b.len()),
        });
    }

    /// Past a string the quote here opens: a backslash escapes the
    /// next byte where `escapes`; one that may not span lines ends at
    /// the break.
    fn string(&mut self, quote: u8, escapes: bool, lines: bool) {
        self.at += 1;
        while self.at < self.b.len() {
            let byte = self.b[self.at];
            if escapes && byte == b'\\' {
                self.at += 2;
                continue;
            }
            if byte == b'\n' && !lines {
                return;
            }
            self.at += 1;
            if byte == quote {
                return;
            }
        }
    }

    /// Past everything up to and including `close`.
    fn until(&mut self, close: &str, escapes: bool) {
        while self.at < self.b.len() {
            if escapes && self.b[self.at] == b'\\' {
                self.at += 2;
                continue;
            }
            if self.starts(close) {
                self.at += close.len();
                return;
            }
            self.at += 1;
        }
    }

    fn cfamily(&mut self, line: bool, nested: bool, backtick: Backtick) {
        while self.at < self.b.len() {
            match self.b[self.at] {
                b'/' if line && self.peek(1) == Some(b'/') => self.line_comment(),
                b'/' if self.peek(1) == Some(b'*') => self.block_comment("/*", "*/", nested),
                quote @ (b'"' | b'\'') => self.string(quote, true, false),
                b'`' if backtick == Backtick::Raw => self.string(b'`', false, true),
                b'`' if backtick == Backtick::Template => self.string(b'`', true, true),
                _ => self.at += 1,
            }
        }
    }

    /// A raw string here (`r`, `br` or `cr`, fences of `#`): past it,
    /// or `false` with nothing read.
    fn rust_raw(&mut self) -> bool {
        let mut at = self.at;
        if matches!(self.b[at], b'b' | b'c') {
            at += 1;
        }
        if self.b.get(at) != Some(&b'r') {
            return false;
        }
        at += 1;
        let fences = self.b[at..]
            .iter()
            .take_while(|byte| **byte == b'#')
            .count();
        at += fences;
        if self.b.get(at) != Some(&b'"') {
            return false;
        }
        let close = format!("\"{}", "#".repeat(fences));
        self.at = at + 1;
        self.until(&close, false);
        true
    }

    /// A character literal here, or a lifetime, which is code.
    fn rust_char(&mut self) {
        if self.peek(1) == Some(b'\\') {
            self.at += 2;
            while self.at < self.b.len() && !matches!(self.b[self.at], b'\'' | b'\n') {
                self.at += 1;
            }
            self.at += 1;
            return;
        }
        let rest = &self.b[self.at + 1..];
        let width = match rest.first() {
            Some(byte) if *byte < 0x80 => 1,
            Some(byte) if *byte >= 0xf0 => 4,
            Some(byte) if *byte >= 0xe0 => 3,
            Some(_) => 2,
            None => 0,
        };
        self.at += 1;
        if width > 0 && rest.get(width) == Some(&b'\'') {
            self.at += width + 1;
        }
    }

    fn rust(&mut self) {
        while self.at < self.b.len() {
            let byte = self.b[self.at];
            match byte {
                b'/' if self.peek(1) == Some(b'/') => self.line_comment(),
                b'/' if self.peek(1) == Some(b'*') => self.block_comment("/*", "*/", true),
                b'"' => self.string(b'"', true, true),
                b'\'' => self.rust_char(),
                b'b' | b'c' | b'r' if !self.before().is_some_and(ident) => {
                    if !self.rust_raw() {
                        self.at += 1;
                    }
                }
                _ => self.at += 1,
            }
        }
    }

    fn python(&mut self) {
        while self.at < self.b.len() {
            let byte = self.b[self.at];
            match byte {
                b'#' => self.line_comment(),
                b'"' | b'\'' => {
                    let triple = if byte == b'"' { "\"\"\"" } else { "'''" };
                    if self.starts(triple) {
                        self.at += 3;
                        self.until(triple, true);
                    } else {
                        self.string(byte, true, false);
                    }
                }
                // A prefix (`r`, `b`, `f`, `u`, two of them) joins the
                // string it stands before.
                _ if ident(byte) => {
                    let start = self.at;
                    while self.at < self.b.len() && ident(self.b[self.at]) {
                        self.at += 1;
                    }
                    let word = &self.b[start..self.at];
                    let prefix =
                        word.len() <= 2 && word.iter().all(|byte| b"rRbBfFuU".contains(byte));
                    if !prefix {
                        continue;
                    }
                }
                _ => self.at += 1,
            }
        }
    }

    /// Where a shell word may start a comment: at the start of a line,
    /// after a blank, or after an operator.
    fn shell_word_start(&self) -> bool {
        self.before()
            .is_none_or(|byte| b" \t\n;&|()<>".contains(&byte))
    }

    /// The delimiter of a here-document opened here (`<<WORD`,
    /// `<<-'WORD'`), past it; whether its lines may be indented by tabs.
    fn heredoc(&mut self) -> Option<(String, bool)> {
        let mut at = self.at + 2;
        if self.b.get(at) == Some(&b'<') {
            return None;
        }
        let tabs = self.b.get(at) == Some(&b'-');
        if tabs {
            at += 1;
        }
        while matches!(self.b.get(at), Some(b' ' | b'\t')) {
            at += 1;
        }
        let quote = match self.b.get(at) {
            Some(quote @ (b'\'' | b'"')) => {
                at += 1;
                Some(*quote)
            }
            Some(b'\\') => {
                at += 1;
                None
            }
            _ => None,
        };
        let start = at;
        while at < self.b.len() && (ident(self.b[at]) || self.b[at] == b'-') {
            at += 1;
        }
        if at == start {
            return None;
        }
        let word = String::from_utf8_lossy(&self.b[start..at]).into_owned();
        if quote.is_some() && self.b.get(at) == quote.as_ref() {
            at += 1;
        }
        self.at = at;
        Some((word, tabs))
    }

    /// Past the bodies of the here-documents the line just ended opened.
    fn heredoc_bodies(&mut self, pending: &mut Vec<(String, bool)>) {
        for (word, tabs) in pending.drain(..) {
            while self.at < self.b.len() {
                let end = self.b[self.at..]
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(self.b.len(), |at| self.at + at);
                let mut line = &self.b[self.at..end];
                if tabs {
                    while line.first() == Some(&b'\t') {
                        line = &line[1..];
                    }
                }
                self.at = (end + 1).min(self.b.len());
                if line == word.as_bytes() {
                    break;
                }
            }
        }
    }

    fn shell(&mut self) {
        let mut pending: Vec<(String, bool)> = Vec::new();
        while self.at < self.b.len() {
            let byte = self.b[self.at];
            match byte {
                b'\n' => {
                    self.at += 1;
                    self.heredoc_bodies(&mut pending);
                }
                b'#' if self.shell_word_start() => self.line_comment(),
                b'\\' => self.at += 2,
                b'\'' if self.before() == Some(b'$') => self.string(b'\'', true, true),
                b'\'' => self.string(b'\'', false, true),
                b'"' | b'`' => self.string(byte, true, true),
                b'<' if self.peek(1) == Some(b'<') => match self.heredoc() {
                    Some(opened) => pending.push(opened),
                    None => self.at += 3,
                },
                _ => self.at += 1,
            }
        }
    }

    /// Whether a quote here starts a YAML scalar: first on its line, or
    /// after an indicator that a value or an item follows.
    fn yaml_scalar_start(&self) -> bool {
        let before = self.b[..self.at]
            .iter()
            .rev()
            .find(|byte| !matches!(byte, b' ' | b'\t'));
        before.is_none_or(|byte| b"\n:-[{,?".contains(byte))
    }

    fn yaml(&mut self) {
        while self.at < self.b.len() {
            let byte = self.b[self.at];
            match byte {
                b'#' if self.before().is_none_or(|byte| b" \t\n".contains(&byte)) => {
                    self.line_comment();
                }
                b'"' if self.yaml_scalar_start() => self.string(b'"', true, true),
                b'\'' if self.yaml_scalar_start() => self.string(b'\'', false, true),
                _ => self.at += 1,
            }
        }
    }

    fn toml(&mut self) {
        while self.at < self.b.len() {
            match self.b[self.at] {
                b'#' => self.line_comment(),
                b'"' if self.starts("\"\"\"") => {
                    self.at += 3;
                    self.until("\"\"\"", true);
                }
                b'\'' if self.starts("'''") => {
                    self.at += 3;
                    self.until("'''", false);
                }
                b'"' => self.string(b'"', true, false),
                b'\'' => self.string(b'\'', false, false),
                _ => self.at += 1,
            }
        }
    }

    fn kdl(&mut self) {
        while self.at < self.b.len() {
            match self.b[self.at] {
                b'/' if self.peek(1) == Some(b'/') => self.line_comment(),
                b'/' if self.peek(1) == Some(b'*') => self.block_comment("/*", "*/", true),
                b'"' if self.starts("\"\"\"") => {
                    self.at += 3;
                    self.until("\"\"\"", true);
                }
                b'"' => self.string(b'"', true, true),
                b'#' | b'r' => {
                    let start = self.at + usize::from(self.b[self.at] == b'r');
                    let fences = self.b[start..]
                        .iter()
                        .take_while(|byte| **byte == b'#')
                        .count();
                    let open = start + fences;
                    if self.b.get(open) != Some(&b'"') || (fences == 0 && start == self.at) {
                        self.at += 1;
                        continue;
                    }
                    let quotes = if self.b[open..].starts_with(b"\"\"\"") {
                        3
                    } else {
                        1
                    };
                    let close = format!("{}{}", "\"".repeat(quotes), "#".repeat(fences));
                    self.at = open + quotes;
                    self.until(&close, false);
                }
                _ => self.at += 1,
            }
        }
    }

    /// HTML comments; in Markdown, none inside a fenced code block or a
    /// code span.
    fn markup(&mut self, markdown: bool) {
        let mut fence: Option<(u8, usize)> = None;
        let mut line_start = true;
        while self.at < self.b.len() {
            let byte = self.b[self.at];
            if markdown && line_start {
                line_start = false;
                let indent = self.b[self.at..]
                    .iter()
                    .take_while(|byte| **byte == b' ')
                    .count();
                let mark = self.b.get(self.at + indent).copied();
                let run = mark.map_or(0, |mark| {
                    self.b[self.at + indent..]
                        .iter()
                        .take_while(|byte| **byte == mark)
                        .count()
                });
                let opens = indent < 4 && matches!(mark, Some(b'`' | b'~')) && run >= 3;
                match (fence, mark) {
                    (Some((open, length)), Some(mark))
                        if opens && mark == open && run >= length =>
                    {
                        fence = None;
                    }
                    (None, Some(mark)) if opens => fence = Some((mark, run)),
                    _ => {}
                }
            }
            match byte {
                b'\n' => {
                    line_start = true;
                    self.at += 1;
                }
                _ if fence.is_some() => self.at += 1,
                b'`' if markdown => {
                    let run = self.b[self.at..]
                        .iter()
                        .take_while(|byte| **byte == b'`')
                        .count();
                    let ticks = "`".repeat(run);
                    let close = self.b[self.at + run..]
                        .windows(run)
                        .position(|window| window == ticks.as_bytes());
                    let line_end = self.b[self.at + run..]
                        .iter()
                        .position(|byte| *byte == b'\n')
                        .unwrap_or(usize::MAX);
                    self.at += run;
                    if let Some(close) = close.filter(|close| *close < line_end) {
                        self.at += close + run;
                    }
                }
                b'<' if self.starts("<!--") => {
                    let before = self.found.len();
                    self.block_comment("<!--", "-->", false);
                    let ends = self.found[before..].last().map(|span| span.end);
                    line_start = ends.is_some_and(|end| end > 0 && self.b[end - 1] == b'\n');
                }
                _ => self.at += 1,
            }
        }
    }
}
