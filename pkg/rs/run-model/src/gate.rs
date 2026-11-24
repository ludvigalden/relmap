//! Gate decisions: which members a finished gating task withholds.
//! A finding blocks its file, directory or unit tree at the blocked
//! action's granularity, and units built from it; a tool failure blocks
//! nothing.

use std::collections::{BTreeMap, BTreeSet};

use crate::glob::{parent, under};
use crate::index::{self, Index};
use crate::model::{ActionKind, Decls, On, Severity};
use crate::outcome::TaskResult;
use crate::plan::{Task, gate_applies};
use crate::record::BlockedMember;
use crate::status::{Cause, TaskStatus};

/// What a gating finding withholds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Region {
    /// One file.
    File(String),
    /// The files directly in a directory.
    Dir(String),
    /// Everything under a unit's root.
    Tree(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Block {
    library: String,
    kind: ActionKind,
    region: Region,
    /// Where the finding that blocks lies.
    origin: String,
    /// The gating action: it does not block its own tasks.
    action: String,
    /// The finding's severity, when it is among the reported ones.
    reported: Option<Severity>,
    /// The options the gating task was given: it blocks only a task
    /// given the same.
    options: BTreeMap<String, String>,
}

/// What the gating tasks finished so far have blocked.
#[derive(Clone, Debug, Default)]
pub struct GateState {
    blocks: BTreeSet<Block>,
}

/// What a gate leaves of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Narrowing {
    /// Nothing is withheld.
    Unblocked,
    /// Some members are withheld; the task runs over the rest
    /// ([`crate::plan::with_members`]).
    Narrowed {
        members: Vec<String>,
        blocked: Vec<BlockedMember>,
    },
    /// Nothing is left to run: the task is skipped with `blocked-by`.
    Blocked {
        blocked: Vec<BlockedMember>,
        evidence: String,
    },
}

fn nearest_member<'a>(task: &'a Task, path: &str) -> Option<&'a String> {
    task.members
        .iter()
        .filter(|member| under(path, member))
        .max_by_key(|member| member.len())
}

fn region_for(index: &dyn Index, task: &Task, path: &str) -> Region {
    let unit_tree =
        || index::unit_of(index, path, None).map(|unit| Region::Tree(unit.root.clone()));
    match task.on {
        On::Files => Region::File(path.to_string()),
        On::Dirs => match nearest_member(task, path) {
            Some(member) => Region::Dir(member.clone()),
            None if index.is_dir(path) => Region::Dir(path.to_string()),
            None => Region::Dir(parent(path).to_string()),
        },
        On::Units | On::Workspaces => nearest_member(task, path)
            .map(|member| Region::Tree(member.clone()))
            .or_else(unit_tree)
            .unwrap_or_else(|| Region::File(path.to_string())),
        On::Repo | On::Commits => unit_tree().unwrap_or_else(|| Region::File(path.to_string())),
    }
}

/// Whether a file or directory belongs to a blocked unit's tree: it lies
/// under the root, and no nearer unit of the root's kinds holds it (a
/// unit nested in a blocked one is not blocked by containment alone).
fn in_tree(index: &dyn Index, member: &str, root: &str) -> bool {
    if !under(member, root) {
        return false;
    }
    let Some(blocked) = index::unit_at(index, root) else {
        return true;
    };
    let nearest = index
        .units()
        .iter()
        .filter(|unit| {
            under(member, &unit.root) && unit.kinds.iter().any(|kind| blocked.kinds.contains(kind))
        })
        .max_by_key(|unit| unit.root.len());
    nearest.is_none_or(|unit| unit.root == root)
}

fn hits(index: &dyn Index, region: &Region, task: &Task, member: &str) -> bool {
    match (task.on, region) {
        (On::Files, Region::File(path)) => member == path,
        (On::Files, Region::Dir(dir)) => parent(member) == dir,
        (On::Files | On::Dirs, Region::Tree(root)) => in_tree(index, member, root),
        (On::Dirs, Region::File(path)) => parent(path) == member,
        (On::Dirs, Region::Dir(dir)) => member == dir,
        (On::Units, Region::Tree(root)) => member == root,
        (On::Workspaces, Region::Tree(root)) => under(root, member) || under(member, root),
        (On::Units | On::Workspaces, Region::File(path) | Region::Dir(path)) => under(path, member),
        (On::Repo, Region::Tree(root)) => task.cover.contains(root),
        (On::Repo, Region::File(path) | Region::Dir(path)) => {
            index::unit_of(index, path, None).is_some_and(|unit| task.cover.contains(&unit.root))
        }
        (On::Commits, _) => false,
    }
}

impl GateState {
    pub fn new() -> GateState {
        GateState::default()
    }

    /// Records what a finished task blocks. The unfiltered findings are
    /// read: an error outside the request still blocks its member.
    pub fn learn(&mut self, decls: &Decls, index: &dyn Index, task: &Task, result: &TaskResult) {
        let judged = match result.status {
            TaskStatus::Clean | TaskStatus::Findings => true,
            // The tool ran and failed on something outside the request.
            TaskStatus::Unverified => result.cause == Some(Cause::OutsideRequest),
            TaskStatus::Changed | TaskStatus::Error | TaskStatus::Skipped => false,
        };
        if !judged {
            return;
        }
        for (library, kind) in &task.gate_keys {
            let Some(gate) = decls.gate(library, *kind) else {
                continue;
            };
            for finding in result
                .all_findings
                .iter()
                .filter(|finding| finding.severity >= gate.level)
            {
                let reported = result
                    .findings
                    .iter()
                    .any(|kept| kept.identity() == finding.identity())
                    .then_some(finding.severity);
                let mut regions: Vec<(Region, String)> = Vec::new();
                match &finding.path {
                    Some(path) => regions.push((region_for(index, task, path), path.clone())),
                    // A blocking finding that names no place: nothing the
                    // task was given can be vouched for.
                    None if task.on == On::Repo => {
                        regions.extend(
                            task.cover
                                .iter()
                                .map(|unit| (Region::Tree(unit.clone()), task.id.clone())),
                        );
                    }
                    None => {
                        for member in &task.members {
                            regions.push((region_for(index, task, member), task.id.clone()));
                        }
                    }
                }
                for (region, origin) in regions {
                    if let Region::Tree(root) = &region {
                        // What is built from a blocked unit is blocked with it.
                        let start: BTreeSet<String> = [root.clone()].into();
                        for dependent in index::dependents(index, &start) {
                            if &dependent != root && !dependent.starts_with("input:") {
                                self.blocks.insert(Block {
                                    library: library.clone(),
                                    kind: *kind,
                                    region: Region::Tree(dependent),
                                    origin: root.clone(),
                                    action: task.action.clone(),
                                    reported,
                                    options: task.options.clone(),
                                });
                            }
                        }
                    }
                    let origin = match &region {
                        Region::Tree(root) => root.clone(),
                        _ => origin,
                    };
                    self.blocks.insert(Block {
                        library: library.clone(),
                        kind: *kind,
                        region,
                        origin,
                        action: task.action.clone(),
                        reported,
                        options: task.options.clone(),
                    });
                }
            }
        }
    }

    /// The members of a task that are withheld, and by what. For a
    /// repository-level task the one entry names the task's group.
    pub fn blocked(&self, decls: &Decls, index: &dyn Index, task: &Task) -> Vec<BlockedMember> {
        let applicable: Vec<&Block> = self
            .blocks
            .iter()
            .filter(|block| block.action != task.action)
            .filter(|block| {
                block
                    .options
                    .iter()
                    .all(|(name, value)| task.options.get(name) == Some(value))
            })
            .filter(|block| {
                decls
                    .gate(&block.library, block.kind)
                    .is_some_and(|gate| gate_applies(gate, task))
            })
            .collect();
        if applicable.is_empty() {
            return Vec::new();
        }
        let describe = |blocks: Vec<&&Block>| {
            let mut reasons: Vec<String> = blocks
                .iter()
                .map(|block| format!("{} of {}", block.kind.as_str(), block.origin))
                .collect();
            reasons.sort();
            reasons.dedup();
            reasons.join(", ")
        };
        let members: Vec<&str> = if task.on == On::Repo {
            vec![task.group.as_str()]
        } else {
            task.members.iter().map(String::as_str).collect()
        };
        let mut out = Vec::new();
        for member in members {
            let by: Vec<&&Block> = applicable
                .iter()
                .filter(|block| hits(index, &block.region, task, member))
                .collect();
            if !by.is_empty() {
                // The member is no loss to the verdict when one finding
                // that blocks it fails the run itself: the most severe
                // reported one decides.
                let reported = by.iter().filter_map(|block| block.reported).max();
                out.push(BlockedMember {
                    member: member.to_string(),
                    by: describe(by),
                    reported,
                });
            }
        }
        out
    }

    /// What the gates leave of a task about to run.
    pub fn narrow(&self, decls: &Decls, index: &dyn Index, task: &Task) -> Narrowing {
        let blocked = self.blocked(decls, index, task);
        if blocked.is_empty() {
            return Narrowing::Unblocked;
        }
        let withheld: BTreeSet<&str> = blocked.iter().map(|entry| entry.member.as_str()).collect();
        let members: Vec<String> = task
            .members
            .iter()
            .filter(|member| !withheld.contains(member.as_str()))
            .cloned()
            .collect();
        if task.on == On::Repo || members.is_empty() {
            let mut reasons: Vec<&str> = blocked
                .iter()
                .flat_map(|entry| entry.by.split(", "))
                .collect();
            reasons.sort();
            reasons.dedup();
            return Narrowing::Blocked {
                evidence: reasons.join(", "),
                blocked,
            };
        }
        Narrowing::Narrowed { members, blocked }
    }
}
