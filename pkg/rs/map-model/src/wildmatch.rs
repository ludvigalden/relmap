//! Git's `wildmatch` with its pathname flag, which git's config
//! conditions use: `*`, `?` and `[...]` never match `/`, and `**` spans
//! directories between slashes or at an end. A port of git's matcher.

/// How a pattern is matched.
#[derive(Clone, Copy)]
pub(crate) struct Mode {
    /// Whether ASCII letters match regardless of case.
    pub(crate) fold: bool,
}

/// Whether `text` matches `pattern`.
pub(crate) fn matches(pattern: &str, text: &str, mode: Mode) -> bool {
    wild(pattern.as_bytes(), text.as_bytes(), mode) == Outcome::Match
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Match,
    NoMatch,
    /// No later start can match either: the text ran out.
    AbortAll,
    /// Only a `**` further out can still match.
    AbortToStarStar,
}

fn fold_byte(c: u8, mode: Mode) -> u8 {
    if mode.fold { c.to_ascii_lowercase() } else { c }
}

fn is_glob_special(c: u8) -> bool {
    matches!(c, b'*' | b'?' | b'[' | b'\\')
}

/// Git's `dowild`. A byte past either end reads as 0, as the C string
/// terminator does, so the control flow stays the original's.
fn wild(pattern: &[u8], text: &[u8], mode: Mode) -> Outcome {
    let pat = |i: usize| pattern.get(i).copied().unwrap_or(0);
    let txt = |i: usize| text.get(i).copied().unwrap_or(0);
    let mut p = 0;
    let mut t = 0;
    while pat(p) != 0 {
        let mut p_ch = pat(p);
        let mut t_ch = txt(t);
        if t_ch == 0 && p_ch != b'*' {
            return Outcome::AbortAll;
        }
        t_ch = fold_byte(t_ch, mode);
        p_ch = fold_byte(p_ch, mode);
        match p_ch {
            b'?' => {
                if t_ch == b'/' {
                    return Outcome::NoMatch;
                }
            }
            b'*' => {
                let star = p;
                p += 1;
                let match_slash = if pat(p) == b'*' {
                    while pat(p) == b'*' {
                        p += 1;
                    }
                    let opens = star == 0 || pattern[star - 1] == b'/';
                    let closes =
                        pat(p) == 0 || pat(p) == b'/' || (pat(p) == b'\\' && pat(p + 1) == b'/');
                    if opens && closes {
                        // `a/**/b` also matches `a/b`: try `**/` as nothing.
                        if pat(p) == b'/'
                            && wild(&pattern[p + 1..], &text[t..], mode) == Outcome::Match
                        {
                            return Outcome::Match;
                        }
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if pat(p) == 0 {
                    if !match_slash && text[t..].contains(&b'/') {
                        return Outcome::AbortToStarStar;
                    }
                    return Outcome::Match;
                }
                if !match_slash && pat(p) == b'/' {
                    let Some(slash) = text[t..].iter().position(|&c| c == b'/') else {
                        return Outcome::AbortAll;
                    };
                    t += slash + 1;
                    p += 1;
                    continue;
                }
                loop {
                    if t_ch == 0 {
                        break;
                    }
                    if !is_glob_special(pat(p)) {
                        let literal = fold_byte(pat(p), mode);
                        loop {
                            t_ch = txt(t);
                            if t_ch == 0 || (!match_slash && t_ch == b'/') {
                                break;
                            }
                            t_ch = fold_byte(t_ch, mode);
                            if t_ch == literal {
                                break;
                            }
                            t += 1;
                        }
                        if t_ch != literal {
                            return Outcome::NoMatch;
                        }
                    }
                    let matched = wild(&pattern[p..], &text[t..], mode);
                    if matched != Outcome::NoMatch {
                        if !match_slash || matched != Outcome::AbortToStarStar {
                            return matched;
                        }
                    } else if !match_slash && t_ch == b'/' {
                        return Outcome::AbortToStarStar;
                    }
                    t += 1;
                    t_ch = txt(t);
                }
                return Outcome::AbortAll;
            }
            b'[' => {
                let Some(next) = class(pattern, &mut p, t_ch, mode) else {
                    return Outcome::AbortAll;
                };
                if !next {
                    return Outcome::NoMatch;
                }
            }
            b'\\' => {
                p += 1;
                if t_ch != pat(p) {
                    return Outcome::NoMatch;
                }
            }
            _ => {
                if t_ch != p_ch {
                    return Outcome::NoMatch;
                }
            }
        }
        p += 1;
        t += 1;
    }
    if t < text.len() {
        Outcome::NoMatch
    } else {
        Outcome::Match
    }
}

/// The bracket expression opening at `*p`: whether `t_ch` matches it,
/// with `*p` left on its closing `]`; `None` for a malformed one, which
/// matches nothing.
fn class(pattern: &[u8], p: &mut usize, t_ch: u8, mode: Mode) -> Option<bool> {
    let pat = |i: usize| pattern.get(i).copied().unwrap_or(0);
    *p += 1;
    let mut p_ch = pat(*p);
    if p_ch == b'^' {
        p_ch = b'!';
    }
    let negated = p_ch == b'!';
    if negated {
        *p += 1;
        p_ch = pat(*p);
    }
    let mut prev_ch = 0;
    let mut matched = false;
    loop {
        if p_ch == 0 {
            return None;
        }
        if p_ch == b'\\' {
            *p += 1;
            p_ch = pat(*p);
            if p_ch == 0 {
                return None;
            }
            if t_ch == p_ch {
                matched = true;
            }
        } else if p_ch == b'-' && prev_ch != 0 && pat(*p + 1) != 0 && pat(*p + 1) != b']' {
            *p += 1;
            p_ch = pat(*p);
            if p_ch == b'\\' {
                *p += 1;
                p_ch = pat(*p);
                if p_ch == 0 {
                    return None;
                }
            }
            if (prev_ch..=p_ch).contains(&t_ch)
                || (mode.fold
                    && t_ch.is_ascii_lowercase()
                    && (prev_ch..=p_ch).contains(&t_ch.to_ascii_uppercase()))
            {
                matched = true;
            }
            p_ch = 0;
        } else if p_ch == b'[' && pat(*p + 1) == b':' {
            let start = *p + 2;
            let mut end = start;
            while pat(end) != 0 && pat(end) != b']' {
                end += 1;
            }
            if pat(end) == 0 {
                return None;
            }
            if end == start || pat(end - 1) != b':' {
                // No `:]`: the `[` is an ordinary member.
                *p = start - 2;
                p_ch = b'[';
                if t_ch == p_ch {
                    matched = true;
                }
            } else {
                if named_class(&pattern[start..end - 1], t_ch, mode)? {
                    matched = true;
                }
                *p = end;
                p_ch = 0;
            }
        } else if t_ch == p_ch {
            matched = true;
        }
        prev_ch = p_ch;
        *p += 1;
        p_ch = pat(*p);
        if p_ch == b']' {
            break;
        }
    }
    Some(matched != negated && t_ch != b'/')
}

/// Whether `c` is in the POSIX class `name`, by git's ASCII classes;
/// `None` for an unknown name.
fn named_class(name: &[u8], c: u8, mode: Mode) -> Option<bool> {
    Some(match name {
        b"alnum" => c.is_ascii_alphanumeric(),
        b"alpha" => c.is_ascii_alphabetic(),
        b"blank" => c == b' ' || c == b'\t',
        b"cntrl" => c.is_ascii_control(),
        b"digit" => c.is_ascii_digit(),
        b"graph" => c.is_ascii_graphic(),
        b"lower" => c.is_ascii_lowercase(),
        b"print" => c.is_ascii_graphic() || c == b' ',
        b"punct" => c.is_ascii_punctuation(),
        b"space" => matches!(c, b' ' | b'\t' | b'\n' | b'\r'),
        b"upper" => c.is_ascii_uppercase() || (mode.fold && c.is_ascii_lowercase()),
        b"xdigit" => c.is_ascii_hexdigit(),
        _ => return None,
    })
}
