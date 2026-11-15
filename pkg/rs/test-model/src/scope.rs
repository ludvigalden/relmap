//! What a suite's cases may depend on, and what every one of them does
//! depend on. The engine scope is what the engine is made of: a change
//! there reaches every case. The material scope is what cases read: a
//! change there reaches a case through that case's own relations.

use std::collections::BTreeSet;

use run_model::glob::{Glob, GlobSet, under};
use run_model::index::{self, Index};
use run_model::model::Decls;

use crate::model::Suite;
use crate::vet::is_glob;

/// The two scopes of one suite.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    /// The suite's roots.
    pub roots: Vec<String>,
    /// The action's `inputs` and the suite's own `uses`.
    material: Vec<String>,
    material_set: GlobSet,
    /// The suite's `engine` patterns.
    engine: Vec<String>,
    engine_set: GlobSet,
    /// The units the action is attached to and what they are built
    /// from.
    pub cover: BTreeSet<String>,
    /// What the suite says every case exercises, as written.
    exercised: Vec<String>,
}

/// Whether one of the patterns reaches `path`: matches it, or names
/// something below it when it is a directory or a pattern itself.
fn reaches(written: &[String], set: &GlobSet, path: &str) -> bool {
    if set.matches(path) {
        return true;
    }
    let prefix = Glob::new(path).prefix().to_owned();
    let dir = if is_glob(path) { prefix.as_str() } else { path };
    let inside = format!("{dir}/x");
    set.globs().iter().zip(written).any(|(glob, pattern)| {
        glob.matches(&inside)
            || (!is_glob(pattern) && under(dir, pattern))
            || (is_glob(path) && glob.prefix() != "." && under(dir, glob.prefix()))
    })
}

impl Scope {
    /// The scope of `suite`, whose action is read from `decls` and
    /// whose attach cover from `index`.
    pub fn of(decls: &Decls, index: &dyn Index, suite: &Suite) -> Scope {
        let mut scope = Scope {
            roots: suite.roots.clone(),
            engine: suite.engine.clone(),
            engine_set: GlobSet::new(&suite.engine),
            exercised: suite.exercises.clone(),
            ..Scope::default()
        };
        scope.material.extend(suite.uses.iter().cloned());
        if let Some(action) = decls.action(&suite.action) {
            scope.material.extend(action.inputs.iter().cloned());
            for attach in &action.attach {
                let pattern = GlobSet::new(std::slice::from_ref(&attach.pattern));
                let matched: BTreeSet<String> = index
                    .units()
                    .iter()
                    .filter(|unit| pattern.matches(&unit.root))
                    .map(|unit| unit.root.clone())
                    .collect();
                if attach.deps {
                    scope.cover.extend(index::dependencies(index, &matched));
                } else {
                    scope.cover.extend(matched);
                }
            }
        }
        scope.material_set = GlobSet::new(&scope.material);
        scope
    }

    /// Whether a changed path is part of the engine: a file of a unit
    /// the action is attached to, an input of the cover, or a file the
    /// suite's `engine` patterns name.
    pub fn in_engine(&self, index: &dyn Index, path: &str) -> bool {
        self.engine_set.matches(path)
            || self
                .cover
                .iter()
                .any(|unit| !unit.starts_with("input:") && unit != "." && under(path, unit))
            || index
                .file(path)
                .is_some_and(|file| file.units.iter().any(|unit| self.cover.contains(unit)))
            || index
                .inputs_at(path)
                .iter()
                .any(|input| self.cover.contains(input))
    }

    /// Whether a changed path is test material of the suite: under a
    /// root, or named by the action's `inputs` or the suite's `uses`.
    pub fn in_material(&self, path: &str) -> bool {
        self.roots.iter().any(|root| under(path, root)) || self.material_set.matches(path)
    }

    /// Whether a changed path, or something below a changed directory,
    /// is part of the engine.
    pub fn engine_touched(&self, index: &dyn Index, path: &str) -> bool {
        if self.in_engine(index, path) {
            return true;
        }
        if !index.is_dir(path) {
            return false;
        }
        self.cover
            .iter()
            .any(|unit| !unit.starts_with("input:") && under(unit, path))
            || reaches(&self.engine, &self.engine_set, path)
            || index
                .files()
                .iter()
                .any(|file| under(&file.path, path) && self.in_engine(index, &file.path))
    }

    /// Whether a changed path, or something below a changed directory,
    /// is test material of the suite.
    pub fn material_touched(&self, index: &dyn Index, path: &str) -> bool {
        if self.in_material(path) {
            return true;
        }
        index.is_dir(path)
            && (self.roots.iter().any(|root| under(root, path))
                || reaches(&self.material, &self.material_set, path))
    }

    /// Whether a requested path reaches the suite at all: a file of its
    /// engine or of its material, or a directory that holds one.
    pub fn touched(&self, index: &dyn Index, path: &str) -> bool {
        self.engine_touched(index, path) || self.material_touched(index, path)
    }

    /// Whether a dependency a case reports lies inside what the suite
    /// declares its cases may depend on.
    pub fn holds(&self, path: &str) -> bool {
        let plain = path.strip_prefix("input:").is_some();
        let dir = if is_glob(path) {
            Glob::new(path).prefix().to_owned()
        } else {
            path.to_owned()
        };
        self.cover.contains(path)
            || self.exercised.iter().any(|written| written == path)
            || (!plain
                && (self.roots.iter().any(|root| under(&dir, root))
                    || self
                        .cover
                        .iter()
                        .any(|unit| !unit.starts_with("input:") && under(&dir, unit))
                    || self
                        .exercised
                        .iter()
                        .any(|written| !is_glob(written) && under(&dir, written))
                    || reaches(&self.material, &self.material_set, path)
                    || reaches(&self.engine, &self.engine_set, path)))
    }
}
