//! The npm comparator form of a release's compat range: `||`-joined
//! sets of space-separated `>=`, `<` or `=` comparators. Only the form
//! is checked; nothing evaluates a range yet.

use crate::version::Version;

const OPERATORS: [&str; 3] = [">=", "<", "="];

/// Why `text` is not a range relmap accepts; `None` when it is one.
pub(crate) fn malformed(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return Some("the range is empty".to_owned());
    }
    for set in text.split("||") {
        let comparators: Vec<&str> = set.split_whitespace().collect();
        if comparators.is_empty() {
            return Some("a || alternative is empty".to_owned());
        }
        for comparator in comparators {
            if let Some(reason) = comparator_problem(comparator) {
                return Some(reason);
            }
        }
    }
    None
}

fn comparator_problem(comparator: &str) -> Option<String> {
    // `>=` is tried before `=` so the longer operator wins.
    let Some((operator, version)) = OPERATORS.iter().find_map(|operator| {
        comparator
            .strip_prefix(operator)
            .map(|rest| (*operator, rest))
    }) else {
        return Some(format!(
            "\"{comparator}\" starts with no operator relmap accepts (>=, < or =)"
        ));
    };
    if version.starts_with(['=', '<', '>']) {
        return Some(format!(
            "\"{comparator}\" has an operator relmap does not accept (>=, < or =)"
        ));
    }
    if Version::parse(version).is_none() {
        return Some(format!(
            "\"{comparator}\" does not compare against a full MAJOR.MINOR.PATCH version after {operator}"
        ));
    }
    None
}
