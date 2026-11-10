//! The kinds and classes classification draws on: every declaration of
//! the built-in profile library, by profile, and the map's own. Which
//! profiles take part is decided against the file tree.

use std::collections::{BTreeMap, BTreeSet};

use map_proc::types::{Class, Identity, Inference, InferenceDef, Kind, Marker};
use map_proc::{Item, Reading, TypedItem};

/// Where the built-in library's profiles are addressed from.
pub(crate) const LIBRARY_PROFILES: &str = "$relmap/profiles/";

/// The profile every other one builds on; always in effect.
pub(crate) const BASE_PROFILE: &str = "core";

/// The content tag of test sources and fixtures: a class carrying it,
/// directly or through a tag's parents, claims fixture data.
pub(crate) const TEST_TAG: &str = "test";

/// How much a class's claim on a file weighs when several match and no
/// `overrides` orders them: the repository's own declarations over any
/// profile's, any profile's over the base profile's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tier {
    Base,
    Profile,
    Repository,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Workspace,
    Component,
    Part,
}

#[derive(Clone, Debug)]
pub(crate) struct ClassDecl {
    pub(crate) tier: Tier,
    pub(crate) profile: Option<String>,
    /// Each glob's patterns and the directory they are read from.
    pub(crate) globs: Vec<(Vec<String>, Option<String>)>,
    pub(crate) overrides: Option<String>,
    pub(crate) tags: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct KindDecl {
    pub(crate) role: Role,
    pub(crate) profile: Option<String>,
    pub(crate) markers: Vec<Marker>,
    pub(crate) within: Option<String>,
    pub(crate) contains: BTreeSet<String>,
    pub(crate) manifests: BTreeSet<String>,
    /// Whether each source file is its own part (a module per file), as
    /// a part identity naming `{module-path}` implies; otherwise a part
    /// is a directory.
    pub(crate) per_file: bool,
    pub(crate) identity: Option<Identity>,
    /// The edges the kind infers from its manifests.
    pub(crate) infers: Vec<Inference>,
}

/// The declarations classification can use.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub(crate) classes: BTreeMap<String, ClassDecl>,
    pub(crate) kinds: BTreeMap<String, KindDecl>,
    pub(crate) profiles: BTreeSet<String>,
    /// Each named inference an input may invoke, by name.
    pub(crate) inferences: BTreeMap<String, InferenceDef>,
    /// Each tag's parent tag, by tag name.
    tag_parents: BTreeMap<String, String>,
}

impl Catalog {
    /// The catalog of a reading of the whole library (`library`) and of
    /// the map (`map`). Library declarations come from `library` alone,
    /// so a profile the map never imports is still known; the map adds
    /// its own classes and kinds, which outweigh any profile's.
    pub fn new(library: &Reading<Item>, map: &Reading<Item>) -> Self {
        let mut catalog = Self::default();
        for (value, origin) in declarations(library) {
            if let Some(profile) = library_profile(origin) {
                catalog.profiles.insert(profile.to_owned());
                catalog.add(value, Some(profile));
            }
        }
        for (value, origin) in declarations(map) {
            if library_profile(origin).is_none() {
                catalog.add(value, None);
            }
        }
        catalog
    }

    /// The identity dimension a kind's identifiers belong to: the
    /// library profile declaring it, which stands for one registry, or
    /// the kind itself when the repository declares it.
    pub(crate) fn dimension(&self, kind: &str) -> String {
        self.kinds
            .get(kind)
            .and_then(|decl| decl.profile.clone())
            .unwrap_or_else(|| kind.to_owned())
    }

    /// Whether the class `name` claims test sources or fixtures: one of
    /// its tags is the test tag or descends from it.
    pub(crate) fn tests(&self, name: &str) -> bool {
        self.classes.get(name).is_some_and(|class| {
            class.tags.iter().any(|tag| {
                let mut seen = BTreeSet::new();
                let mut next = Some(tag.as_str());
                while let Some(tag) = next.filter(|tag| seen.insert(*tag)) {
                    if tag == TEST_TAG {
                        return true;
                    }
                    next = self.tag_parents.get(tag).map(String::as_str);
                }
                false
            })
        })
    }

    /// The library profiles, by name.
    pub fn profiles(&self) -> impl Iterator<Item = &str> {
        self.profiles.iter().map(String::as_str)
    }

    fn add(&mut self, value: &Item, profile: Option<&str>) {
        let tier = match profile {
            None => Tier::Repository,
            Some(BASE_PROFILE) => Tier::Base,
            Some(_) => Tier::Profile,
        };
        match value {
            Item::Class(class) => {
                self.classes.insert(
                    class.name.as_str().to_owned(),
                    class_decl(class, tier, profile),
                );
            }
            Item::WorkspaceDeclaration(kind) => self.kind(kind, Role::Workspace, profile),
            Item::Component(kind) => self.kind(kind, Role::Component, profile),
            Item::Part(kind) => self.kind(kind, Role::Part, profile),
            Item::Tag(tag) => {
                if let Some(parent) = &tag.parent {
                    self.tag_parents
                        .insert(tag.name.as_str().to_owned(), parent.written().to_owned());
                }
            }
            Item::InferenceDef(inference) => {
                self.inferences
                    .insert(inference.name.as_str().to_owned(), inference.clone());
            }
            _ => {}
        }
    }

    fn kind(&mut self, kind: &Kind, role: Role, profile: Option<&str>) {
        let names = |refs: &Option<Vec<map_proc::types::ClassRef>>| -> BTreeSet<String> {
            refs.iter()
                .flatten()
                .map(|class| class.written().to_owned())
                .collect()
        };
        let per_file = kind.identity.as_ref().is_some_and(|identity| {
            identity
                .id
                .iter()
                .filter_map(|extractor| extractor.template.as_ref())
                .any(|template| template.as_str().contains("{module-path"))
        });
        self.kinds.insert(
            kind.name.as_str().to_owned(),
            KindDecl {
                role,
                profile: profile.map(str::to_owned),
                markers: kind.markers.clone().unwrap_or_default(),
                within: kind
                    .within
                    .as_ref()
                    .map(|within| within.written().to_owned()),
                contains: names(&kind.contains),
                manifests: names(&kind.manifests),
                per_file,
                identity: kind.identity.clone(),
                infers: kind.infers.clone().unwrap_or_default(),
            },
        );
    }
}

fn class_decl(class: &Class, tier: Tier, profile: Option<&str>) -> ClassDecl {
    ClassDecl {
        tier,
        profile: profile.map(str::to_owned),
        globs: class
            .globs
            .iter()
            .map(|glob| {
                (
                    glob.patterns.clone(),
                    glob.in_dir.as_ref().map(|dir| dir.as_str().to_owned()),
                )
            })
            .collect(),
        overrides: class
            .overrides
            .as_ref()
            .map(|class| class.written().to_owned()),
        tags: class
            .tags
            .iter()
            .map(|tag| tag.written().to_owned())
            .collect(),
    }
}

/// Each declaration of a reading with the path of the document that
/// declared it.
fn declarations(reading: &Reading<Item>) -> impl Iterator<Item = (&Item, &str)> {
    reading.items().iter().filter_map(|item| match item {
        TypedItem::Declaration { value, origin, .. } => Some((value, origin.path.as_str())),
        _ => None,
    })
}

/// The library profile a document belongs to, by its directory under
/// the library's `profiles/`.
pub(crate) fn library_profile(path: &str) -> Option<&str> {
    path.strip_prefix(LIBRARY_PROFILES)?
        .split_once('/')
        .map(|(profile, _)| profile)
}
