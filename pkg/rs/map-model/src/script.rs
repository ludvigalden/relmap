//! TypeScript and JavaScript, read as far as finding imports needs. What
//! stands before a `/` says if it divides. JSX text is read as code, so
//! a quote, a backtick or a slash in it can hide what follows.

use crate::imports::{Blanked, Literal, block_end};

/// A bracket not closed yet.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    /// `(`; the head of an `if`, `for`, `while` or `with` ends before a
    /// statement, any other before what follows a value.
    Paren {
        head: bool,
    },
    Bracket,
    /// The `{` of statements or of a class.
    Block,
    /// The `{` of an object literal, or of a JSX expression.
    Object,
    /// The `${` of a template, whose text goes on past its `}`.
    Hole,
}

/// What the last token leaves the next one to be.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    /// A statement may start: `/` opens a regular expression, `{` a
    /// block.
    Statement,
    /// A value must follow: `/` opens a regular expression, `{` an
    /// object.
    Operator,
    /// A value ended: `/` divides, `{` opens a block.
    Value,
    /// The `.` or `#` before a name, which is no keyword then.
    Member,
}

struct Reader<'t> {
    text: &'t str,
    bytes: &'t [u8],
    code: Vec<u8>,
    literals: Vec<Literal>,
    open: Vec<Open>,
    last: Last,
    /// The last token when it is a word, and the word before it.
    words: [&'t str; 2],
    /// Whether a line break stands before the token being read.
    broken: bool,
    /// How many brackets were open at a `case` or `default` whose `:`
    /// has not come.
    case: Option<usize>,
    /// The end of a line on which a `/` was found to open nothing. No
    /// later one on it is tried, so no line is read again and again.
    unclosed: usize,
}

/// Blank the comments and the contents of strings, templates and
/// regular expressions; the code in a template's `${…}` stays. An
/// unterminated comment or template runs to the end of the text, and a
/// string to the end of its line.
pub(crate) fn blank(text: &str) -> Blanked {
    let mut reader = Reader {
        text,
        bytes: text.as_bytes(),
        code: text.as_bytes().to_vec(),
        literals: Vec::new(),
        open: Vec::new(),
        last: Last::Statement,
        words: ["", ""],
        broken: false,
        case: None,
        unclosed: 0,
    };
    reader.read();
    Blanked {
        code: String::from_utf8(reader.code).unwrap_or_default(),
        literals: reader.literals,
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$' | b'\\') || !byte.is_ascii()
}

impl<'t> Reader<'t> {
    fn read(&mut self) {
        let mut at = 0;
        if self.text.starts_with("#!") {
            at = self.line_end(0);
            self.clear(0, at);
        }
        while let Some(&byte) = self.bytes.get(at) {
            let next = self.bytes.get(at + 1).copied();
            match byte {
                b'\n' | b'\r' => {
                    self.broken = true;
                    at += 1;
                }
                _ if byte.is_ascii_whitespace() || byte == b'\x0b' => at += 1,
                b'/' if next == Some(b'/') => {
                    let end = self.line_end(at);
                    self.clear(at, end);
                    at = end;
                }
                b'/' if next == Some(b'*') => {
                    let end = block_end(self.bytes, at + 2, false);
                    self.clear(at, end);
                    at = end;
                }
                _ if is_word(byte)
                    || (byte == b'.' && next.is_some_and(|b| b.is_ascii_digit())) =>
                {
                    at = self.word(at);
                }
                _ => {
                    let words = std::mem::take(&mut self.words);
                    at = self.sign(at, byte, next, words);
                    self.broken = false;
                }
            }
        }
    }

    /// Read the word or number at `from`; its end.
    fn word(&mut self, from: usize) -> usize {
        if !self.bytes[from].is_ascii()
            && let Some(first) = self.text[from..].chars().next()
            && (first.is_whitespace() || first == '\u{feff}')
        {
            return from + first.len_utf8();
        }
        let number = self.bytes[from].is_ascii_digit() || self.bytes[from] == b'.';
        let end = self.bytes[from..]
            .iter()
            .position(|&byte| !(is_word(byte) || (number && byte == b'.')))
            .map_or(self.bytes.len(), |length| from + length);
        let word = &self.text[from..end];
        let name = self.last == Last::Member;
        self.last = match word {
            _ if name => Last::Value,
            "else" | "do" => Last::Statement,
            "return" | "typeof" | "instanceof" | "in" | "new" | "delete" | "void" | "throw"
            | "await" | "yield" => Last::Operator,
            "of" if self.open.last() == Some(&Open::Paren { head: true }) => Last::Operator,
            "case" | "default" => {
                if self.words[1] != "export" && matches!(self.open.last(), None | Some(Open::Block))
                {
                    self.case = Some(self.open.len());
                }
                Last::Operator
            }
            _ => Last::Value,
        };
        self.words = [self.words[1], if name { "" } else { word }];
        self.broken = false;
        end
    }

    /// Read the string, template, regular expression, bracket or
    /// operator at `at`, after `words`; its end.
    fn sign(&mut self, at: usize, byte: u8, next: Option<u8>, words: [&str; 2]) -> usize {
        let after = self.last;
        self.last = Last::Operator;
        match byte {
            b'"' | b'\'' => return self.string(at, byte),
            b'`' => return self.template(at + 1),
            b'/' => match after {
                Last::Value => {}
                _ if at < self.unclosed => {}
                // The text after a JSX tag, `<b>a</b>/`; a value is hardly
                // ever compared with a regular expression.
                Last::Operator if self.follows(at, b'>') => {}
                // The end of a JSX tag, `<A {...props} />`.
                _ if next == Some(b'>') && self.follows(at, b'}') => {}
                _ => {
                    if let Some(end) = self.regex_end(at + 1) {
                        self.clear(at + 1, end);
                        self.last = Last::Value;
                        let flags = self.bytes[end + 1..].iter().take_while(|&&b| is_word(b));
                        return end + 1 + flags.count();
                    }
                }
            },
            // The start of a closing JSX tag, `</a>`.
            b'<' if next == Some(b'/') && !matches!(self.bytes.get(at + 2), Some(b'/' | b'*')) => {
                return at + 2;
            }
            b'(' => {
                let head = matches!(words[1], "if" | "for" | "while" | "with")
                    || words == ["for", "await"];
                self.open.push(Open::Paren { head });
            }
            b'[' => self.open.push(Open::Bracket),
            b'{' => {
                self.open.push(match after {
                    Last::Operator | Last::Member => Open::Object,
                    Last::Statement | Last::Value => Open::Block,
                });
                if self.open.last() == Some(&Open::Block) {
                    self.last = Last::Statement;
                }
            }
            b')' => {
                self.last = Last::Value;
                if let Some(Open::Paren { head }) = self.open.last().copied() {
                    self.open.pop();
                    if head {
                        self.last = Last::Statement;
                    }
                }
            }
            b']' => {
                self.last = Last::Value;
                if self.open.last() == Some(&Open::Bracket) {
                    self.open.pop();
                }
            }
            b'}' => {
                // A `(` or `[` still open here was no code, but JSX text.
                while let Some(Open::Paren { .. } | Open::Bracket) = self.open.last() {
                    self.open.pop();
                }
                match self.open.pop() {
                    Some(Open::Hole) => return self.template(at + 1),
                    Some(Open::Object) => self.last = Last::Value,
                    _ => self.last = Last::Statement,
                }
            }
            b';' => self.last = Last::Statement,
            b':' if self.case == Some(self.open.len()) => {
                self.case = None;
                self.last = Last::Statement;
            }
            b'=' if next == Some(b'>') => {
                self.last = Last::Statement;
                return at + 2;
            }
            b'.' if self.bytes[at..].starts_with(b"...") => return at + 3,
            b'.' | b'#' => self.last = Last::Member,
            // After a value on the same line, `x++`, `x--` and `x!` are
            // still values.
            b'+' | b'-' if next == Some(byte) => {
                if after == Last::Value && !self.broken {
                    self.last = Last::Value;
                }
                return at + 2;
            }
            b'!' if next != Some(b'=') && after == Last::Value && !self.broken => {
                self.last = Last::Value;
            }
            _ => {}
        }
        at + 1
    }

    /// Read the string whose quote is at `at`; its end.
    fn string(&mut self, at: usize, quote: u8) -> usize {
        self.last = Last::Value;
        let from = at + 1;
        let line = line_quoted_end(self.bytes, from, quote);
        // A JSX attribute's value, `a="…"`, may hold line breaks, and has
        // no escapes.
        let attribute = || {
            let named = at >= 2 && self.bytes[at - 1] == b'=' && is_word(self.bytes[at - 2]);
            let end = self.bytes[from..].iter().position(|&byte| byte == quote);
            end.filter(|_| named).map(|length| from + length)
        };
        match line.or_else(|_| attribute().ok_or(line.unwrap_or_else(|end| end))) {
            Ok(end) => {
                self.literals.push(Literal {
                    start: from,
                    text: self.text[from..end].to_owned(),
                });
                self.clear(from, end);
                end + 1
            }
            Err(end) => {
                self.clear(from, end);
                end
            }
        }
    }

    /// Read a template's text from `from` to its closing backtick or its
    /// next `${`; the end of that.
    fn template(&mut self, from: usize) -> usize {
        let mut at = from;
        while let Some(&byte) = self.bytes.get(at) {
            match byte {
                b'\\' => at += 2,
                b'`' => {
                    self.clear(from, at);
                    self.last = Last::Value;
                    return at + 1;
                }
                b'$' if self.bytes.get(at + 1) == Some(&b'{') => {
                    self.clear(from, at);
                    self.open.push(Open::Hole);
                    self.last = Last::Operator;
                    return at + 2;
                }
                _ => at += 1,
            }
        }
        self.clear(from, self.bytes.len());
        self.bytes.len()
    }

    /// The offset of the `/` closing a regular expression whose body
    /// starts at `from`; none when its line ends first.
    fn regex_end(&mut self, from: usize) -> Option<usize> {
        let mut class = false;
        let mut at = from;
        loop {
            match self.bytes.get(at).copied() {
                None | Some(b'\n' | b'\r') => {
                    self.unclosed = at;
                    return None;
                }
                Some(b'\\') if !matches!(self.bytes.get(at + 1), Some(b'\n' | b'\r')) => at += 1,
                Some(b'[') => class = true,
                Some(b']') => class = false,
                Some(b'/') if !class => return Some(at),
                _ => {}
            }
            at += 1;
        }
    }

    /// Whether the last byte of code before `at` is `sign`.
    fn follows(&self, at: usize, sign: u8) -> bool {
        self.code[..at]
            .iter()
            .rfind(|byte| !byte.is_ascii_whitespace())
            .is_some_and(|&byte| byte == sign)
    }

    fn line_end(&self, from: usize) -> usize {
        self.bytes[from..]
            .iter()
            .position(|&byte| matches!(byte, b'\n' | b'\r'))
            .map_or(self.bytes.len(), |length| from + length)
    }

    fn clear(&mut self, from: usize, to: usize) {
        for byte in &mut self.code[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
}

/// The offset of the closing `quote` of a string whose contents start at
/// `from`, past backslash escapes; as an error, the unescaped line break
/// or the end of the text that comes first.
fn line_quoted_end(bytes: &[u8], from: usize, quote: u8) -> Result<usize, usize> {
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' if bytes[at + 1..].starts_with(b"\r\n") => at += 3,
            b'\\' => at += 2,
            b'\n' | b'\r' => return Err(at),
            _ if byte == quote => return Ok(at),
            _ => at += 1,
        }
    }
    Err(bytes.len())
}
