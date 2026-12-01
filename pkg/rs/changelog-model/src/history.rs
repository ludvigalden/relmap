//! The engine's git reads beside ref resolution: what coverage's
//! commits changed (`diff-tree --stdin`), which merges are clean
//! (`merge-tree --stdin`), and the files a past commit held
//! (`ls-tree`).

use std::collections::BTreeMap;
use std::path::Path;

use crate::resolve::{GitError, Probe, git, utc};

/// What one commit is and changed, as `diff-tree` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub subject: String,
    /// The committer date in UTC, `YYYY-MM-DD`.
    pub date: String,
    pub tree: String,
    /// Every path the commit changes against its first parent (every
    /// path it holds, for a root commit), sorted.
    pub paths: Vec<String>,
}

/// What each of `hashes` changed: one `git diff-tree --stdin` for all
/// of them, never one process per commit. A merge's paths are its
/// changes against its first parent.
pub fn changed(
    root: &Path,
    hashes: &[String],
) -> Result<(BTreeMap<String, Changed>, Option<Probe>), GitError> {
    const DIFF_TREE: &str = "diff-tree --stdin";
    if hashes.is_empty() {
        return Ok((BTreeMap::new(), None));
    }
    let mut input = String::new();
    for hash in hashes {
        input.push_str(hash);
        input.push('\n');
    }
    let output = git(
        root,
        &[
            "diff-tree",
            "--stdin",
            "-r",
            "--root",
            "--always",
            "--no-renames",
            "--diff-merges=first-parent",
            "--name-only",
            "-z",
            "--format=%x01%H%x00%T%x00%ct%x00%s%x00",
        ],
        input.as_bytes(),
    )?;
    let unreadable = |detail: String| GitError::Output {
        command: DIFF_TREE.to_owned(),
        detail,
    };
    // A path or subject that is not UTF-8 is read with its bytes
    // replaced, never refused: the separators are ASCII, and one odd
    // name must not stop every later coverage.
    let text = String::from_utf8_lossy(&output);
    let mut found = BTreeMap::new();
    for record in text.split('\u{1}').filter(|record| !record.is_empty()) {
        let mut fields = record.split('\0');
        let (Some(hash), Some(tree), Some(epoch), Some(subject)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(unreadable(format!(
                "a record without its header: {record:?}"
            )));
        };
        let epoch: i64 = epoch
            .parse()
            .map_err(|_| unreadable(format!("{hash}: a committer date {epoch:?}")))?;
        let mut paths: Vec<String> = fields
            .map(|path| path.trim_start_matches('\n'))
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        paths.sort();
        paths.dedup();
        let mut date = utc(epoch);
        date.truncate(10);
        found.insert(
            hash.to_owned(),
            Changed {
                subject: subject.to_owned(),
                date,
                tree: tree.to_owned(),
                paths,
            },
        );
    }
    if let Some(missing) = hashes.iter().find(|hash| !found.contains_key(*hash)) {
        return Err(unreadable(format!("no record for {missing}")));
    }
    Ok((found, Some(Probe::new(DIFF_TREE, hashes.len()))))
}

/// One two-parent merge to check: the merge, its tree, and its parents.
pub struct Merge<'a> {
    pub hash: &'a str,
    pub tree: &'a str,
    pub parents: [&'a str; 2],
}

/// The merges of `merges` whose tree is the clean merge of their
/// parents: one `git merge-tree --write-tree --stdin` for all of them.
/// A merge whose parents conflict is not clean.
pub fn clean_merges(
    root: &Path,
    merges: &[Merge<'_>],
) -> Result<(Vec<String>, Option<Probe>), GitError> {
    const MERGE_TREE: &str = "merge-tree --write-tree --stdin";
    if merges.is_empty() {
        return Ok((Vec::new(), None));
    }
    let mut input = String::new();
    for merge in merges {
        input.push_str(&format!("{} {}\n", merge.parents[0], merge.parents[1]));
    }
    let output = git(
        root,
        &[
            "merge-tree",
            "--write-tree",
            "--stdin",
            "-z",
            "--name-only",
            "--no-messages",
            "--allow-unrelated-histories",
        ],
        input.as_bytes(),
    )?;
    let unreadable = |detail: &str| GitError::Output {
        command: MERGE_TREE.to_owned(),
        detail: detail.to_owned(),
    };
    let text = String::from_utf8(output).map_err(|_| unreadable("non-UTF-8 output"))?;
    // Each answer: the status (1 clean, 0 conflicted), the tree, the
    // conflicted paths, then an empty field.
    let mut fields = text.split('\0');
    let mut clean = Vec::new();
    for merge in merges {
        let (Some(status), Some(merged)) = (fields.next(), fields.next()) else {
            return Err(unreadable("fewer answers than merges"));
        };
        for conflicted in fields.by_ref() {
            if conflicted.is_empty() {
                break;
            }
        }
        let merged = match status {
            "1" => Some(merged),
            "0" => None,
            other => return Err(unreadable(&format!("a merge status {other:?}"))),
        };
        if crate::exempt::clean_merge(merge.tree, merged) {
            clean.push(merge.hash.to_owned());
        }
    }
    Ok((clean, Some(Probe::new(MERGE_TREE, merges.len()))))
}

/// Every file the tree of `commit` (any revision) holds below `root`,
/// relative to it, sorted: one `git ls-tree`. A released change is
/// judged against these once the map at HEAD no longer claims a path.
pub fn tree_files(root: &Path, commit: &str) -> Result<Vec<String>, GitError> {
    const LS_TREE: &str = "ls-tree -r";
    let output = git(
        root,
        &["ls-tree", "-r", "-z", "--name-only", commit, "--"],
        &[],
    )?;
    let text = String::from_utf8(output).map_err(|_| GitError::Output {
        command: LS_TREE.to_owned(),
        detail: format!("{commit}: a path that is not UTF-8"),
    })?;
    let mut files: Vec<String> = text
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    files.sort();
    Ok(files)
}

/// The text of the file at `path`, relative to `root`, in the tree of
/// `commit` (any revision): one `git cat-file`. Bytes that are not UTF-8
/// are replaced.
pub fn tree_text(root: &Path, commit: &str, path: &str) -> Result<String, GitError> {
    let output = git(
        root,
        &["cat-file", "blob", &format!("{commit}:./{path}")],
        &[],
    )?;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

/// The bytes of each file of `paths`, relative to `root`, in the tree of
/// `commit` (any revision): one `git cat-file --batch`. A path the tree
/// does not hold as a file is left out.
pub fn tree_blobs(
    root: &Path,
    commit: &str,
    paths: &[String],
) -> Result<Vec<(String, Vec<u8>)>, GitError> {
    const BATCH: &str = "cat-file --batch";
    let paths: Vec<&String> = paths.iter().filter(|path| !path.contains('\n')).collect();
    let mut input = String::new();
    for path in &paths {
        input.push_str(&format!("{commit}:./{path}\n"));
    }
    let output = git(root, &["cat-file", "--batch"], input.as_bytes())?;
    let unreadable = |detail: String| GitError::Output {
        command: BATCH.to_owned(),
        detail,
    };
    let mut blobs = Vec::new();
    let mut rest = output.as_slice();
    for path in paths {
        let end = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or_else(|| unreadable(format!("no answer for {path}")))?;
        let header = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        // `<oid> <type> <size>`, or `<name> missing` and no content.
        let fields: Vec<&str> = header.split(' ').collect();
        let [_, kind, size] = fields.as_slice() else {
            continue;
        };
        let size: usize = size
            .parse()
            .map_err(|_| unreadable(format!("{path}: a size {size:?}")))?;
        if rest.len() < size + 1 {
            return Err(unreadable(format!("{path}: fewer bytes than {size}")));
        }
        if *kind == "blob" {
            blobs.push((path.clone(), rest[..size].to_vec()));
        }
        rest = &rest[size + 1..];
    }
    Ok(blobs)
}
