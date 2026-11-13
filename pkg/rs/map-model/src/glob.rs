//! Path matching for the selector language. Paths are `/`-separated
//! and relative to the repository root, which is `.`.

/// Whether `path` matches `pattern`, where `*` stands for any run of
/// characters and every other character for itself.
pub fn matches(pattern: &str, path: &str) -> bool {
    let Some((head, rest)) = pattern.split_once('*') else {
        return pattern == path;
    };
    let Some(mut tail) = path.strip_prefix(head) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let last = parts.pop().unwrap_or_default();
    for part in parts {
        match tail.find(part) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    tail.len() >= last.len() && tail.ends_with(last)
}

/// Whether `path` is `root` or lies below it; the root `.` holds every
/// path.
pub(crate) fn at_or_below(path: &str, root: &str) -> bool {
    root == "."
        || path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether a directory on `path` is named `name`: any segment of a
/// directory's path, every segment but the last of a file's.
pub(crate) fn has_dir(path: &str, name: &str, dir: bool) -> bool {
    let mut segments: Vec<&str> = path.split('/').collect();
    if !dir {
        segments.pop();
    }
    segments.contains(&name)
}

/// Whether a unit path matches a unit selector: the same number of
/// segments, each matching its pattern segment.
pub(crate) fn unit(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    pattern.len() == path.len()
        && pattern
            .iter()
            .zip(&path)
            .all(|(pattern, segment)| wildcard(pattern, segment))
}

/// Whether the file at `path` matches a file pattern read from the
/// repository root, as a class glob, an action's `glob` and its
/// `except` are: a pattern without `/` names the file at any depth; one
/// with `/` is matched segment by segment, where `**` spans any number
/// of segments.
pub fn selects(pattern: &str, path: &str) -> bool {
    file(pattern, ".", path)
}

/// Whether the file at `path` matches a file pattern read from `anchor`:
/// a pattern without `/` names the file at any depth below the anchor;
/// one with `/` is matched segment by segment from the anchor, where
/// `**` spans any number of segments.
pub(crate) fn file(pattern: &str, anchor: &str, path: &str) -> bool {
    let Some(relative) = below(path, anchor) else {
        return false;
    };
    if !pattern.contains('/') {
        let name = relative.rsplit('/').next().unwrap_or(relative);
        return wildcard(pattern, name);
    }
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = relative.split('/').collect();
    segments(&pattern, &path)
}

/// Whether one path segment matches one pattern segment, where `*`
/// stands for any run of characters.
pub(crate) fn segment(pattern: &str, name: &str) -> bool {
    wildcard(pattern, name)
}

/// `path` relative to `anchor`, when it lies strictly below it.
pub(crate) fn below<'p>(path: &'p str, anchor: &str) -> Option<&'p str> {
    if anchor == "." {
        return Some(path);
    }
    path.strip_prefix(anchor)?.strip_prefix('/')
}

/// The directory holding `path`; `.` for a file at the root.
pub(crate) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

/// `name` under the directory `dir`.
pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir == "." {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// The number of segments of a path; the root `.` has none.
pub(crate) fn depth(path: &str) -> usize {
    if path == "." {
        0
    } else {
        path.split('/').count()
    }
}

fn segments(pattern: &[&str], path: &[&str]) -> bool {
    match (pattern.split_first(), path.split_first()) {
        (None, None) => true,
        (Some((&"**", rest)), _) => {
            segments(rest, path)
                || path
                    .split_first()
                    .is_some_and(|(_, tail)| segments(pattern, tail))
        }
        (Some((head, rest)), Some((segment, tail))) => {
            wildcard(head, segment) && segments(rest, tail)
        }
        _ => false,
    }
}

/// Whether `text` matches `pattern`, where `*` stands for any run of
/// characters, the empty run included.
fn wildcard(pattern: &str, text: &str) -> bool {
    let Some((head, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(mut text) = text.strip_prefix(head) else {
        return false;
    };
    loop {
        if wildcard(rest, text) {
            return true;
        }
        let mut chars = text.chars();
        if chars.next().is_none() {
            return false;
        }
        text = chars.as_str();
    }
}
