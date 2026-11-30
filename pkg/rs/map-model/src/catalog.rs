//! The kinds and classes classification draws on: every declaration of
//! the built-in profile library, by profile, and the map's own. Which
//! profiles take part is decided against the file tree.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{Class, Identity, Inference, InferenceDef, Kind, Marker};
use map_kdl::{Item, Reading, TypedItem};

use crate::Site;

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
    /// The classes a file of the class also answers to (`inherits`).
    pub(crate) inherits: Vec<String>,
    pub(crate) tags: BTreeSet<String>,
    /// An expression the head of a file must match for the class to
    /// claim it.
    pub(crate) content: Option<String>,
    /// The attributes the class sets (`set NAME VALUE`), in name order.
    pub(crate) attributes: Vec<(String, map_kdl::Value)>,
    /// The KDL schema the class's files are read under: a path from the
    /// repository root, or `$relmap/…` for one relmap carries.
    pub(crate) schema: Option<String>,
    pub(crate) site: Site,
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
    pub(crate) tags: BTreeSet<String>,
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
    /// Every tag a facet declares.
    tags: BTreeSet<String>,
}

impl Catalog {
    /// The catalog of a reading of the whole library (`library`) and of
    /// the map (`map`). Library declarations come from `library` alone,
    /// so a profile the map never imports is still known; the map adds
    /// its own classes and kinds, which outweigh any profile's.
    pub fn new(library: &Reading<Item>, map: &Reading<Item>) -> Self {
        let mut catalog = Self::default();
        for (value, site) in declarations(library) {
            if let Some(profile) = library_profile(site.path()).map(str::to_owned) {
                catalog.add(value, Some(&profile), site);
                catalog.profiles.insert(profile);
            }
        }
        for (value, site) in declarations(map) {
            if library_profile(site.path()).is_none() {
                catalog.add(value, None, site);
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

    /// Whether `name` is the base profile: the library every map
    /// builds on, which stands for no one ecosystem.
    pub fn is_base_profile(&self, name: &str) -> bool {
        name == BASE_PROFILE
    }

    /// The library profile that declares the class, if one does.
    pub fn class_profile(&self, name: &str) -> Option<&str> {
        self.classes.get(name)?.profile.as_deref()
    }

    /// The language of the class: the library profile that declares
    /// it, else that of the nearest class it inherits that a library
    /// declares.
    pub fn class_language(&self, name: &str) -> Option<&str> {
        self.class_lineage(name)
            .into_iter()
            .find_map(|class| self.class_profile(class))
    }

    /// Whether every glob of the class is read from one directory
    /// (`in-dir`): a convention of a tree's layout, not of a file.
    pub fn class_in_dir(&self, name: &str) -> bool {
        self.classes.get(name).is_some_and(|class| {
            !class.globs.is_empty() && class.globs.iter().all(|(_, dir)| dir.is_some())
        })
    }

    /// The class's globs as patterns from the root: a glob read from a
    /// directory (`in-dir`) as `DIR/**/GLOB`. Empty for a class the map
    /// and its libraries do not declare.
    pub fn class_globs(&self, name: &str) -> Vec<String> {
        let Some(class) = self.classes.get(name) else {
            return Vec::new();
        };
        class
            .globs
            .iter()
            .flat_map(|(patterns, dir)| {
                patterns.iter().map(move |pattern| match dir {
                    Some(dir) => format!("{}/**/{pattern}", dir.trim_end_matches('/')),
                    None => pattern.clone(),
                })
            })
            .collect()
    }

    /// Every class, by name: the library's and the map's.
    pub fn class_names(&self) -> impl Iterator<Item = &str> {
        self.classes.keys().map(String::as_str)
    }

    /// The attributes the class sets (`set NAME VALUE`), in name order.
    pub fn class_attributes(&self, name: &str) -> &[(String, map_kdl::Value)] {
        self.classes
            .get(name)
            .map(|class| class.attributes.as_slice())
            .unwrap_or_default()
    }

    /// The class the class overrides, if it names one.
    pub fn class_overrides(&self, name: &str) -> Option<&str> {
        self.classes.get(name)?.overrides.as_deref()
    }

    /// The class and every class it inherits, directly or through the
    /// classes it inherits, nearest first: every name a declaration may
    /// use for a file of the class. Just the name for a class the map
    /// and its libraries do not declare.
    pub fn class_lineage<'c>(&'c self, name: &'c str) -> Vec<&'c str> {
        let mut lineage = vec![name];
        let mut at = 0;
        while let Some(name) = lineage.get(at).copied() {
            for inherited in self
                .classes
                .get(name)
                .into_iter()
                .flat_map(|class| &class.inherits)
            {
                if !lineage.contains(&inherited.as_str()) {
                    lineage.push(inherited);
                }
            }
            at += 1;
        }
        lineage
    }

    /// Whether the class claims a file by its content as well as by a
    /// glob.
    pub fn class_by_content(&self, name: &str) -> bool {
        self.classes
            .get(name)
            .is_some_and(|class| class.content.is_some())
    }

    /// Where the class is declared.
    pub fn class_site(&self, name: &str) -> Option<&Site> {
        self.classes.get(name).map(|class| &class.site)
    }

    /// The library profile that declares the kind, if one does.
    pub fn kind_profile(&self, name: &str) -> Option<&str> {
        self.kinds.get(name)?.profile.as_deref()
    }

    /// Every file name a unit can be found or read by: the marker
    /// files of every kind, and the files their identities and
    /// inferences read from the unit's directory.
    pub fn anchor_names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for kind in self.kinds.values() {
            // A marker written as a pattern names no one file to look
            // for above an area.
            names.extend(
                kind.markers
                    .iter()
                    .filter(|marker| !marker.file.contains('*'))
                    .map(|marker| marker.file.clone()),
            );
            let identity = kind.identity.iter().flat_map(|identity| {
                [
                    &identity.id,
                    &identity.name,
                    &identity.version,
                    &identity.binary,
                    &identity.private,
                ]
                .into_iter()
                .flatten()
                .filter_map(|extractor| extractor.operands.first())
            });
            let inferred = kind
                .infers
                .iter()
                .filter_map(|inference| inference.operands.first());
            names.extend(
                identity
                    .chain(inferred)
                    .filter(|name| !name.contains('/') && !name.contains('*'))
                    .cloned(),
            );
        }
        names
    }

    /// Whether a file named `name` marks a unit or a workspace of some
    /// kind: the name a marker writes, or one a marker written as a
    /// pattern matches.
    pub fn is_marker_name(&self, name: &str) -> bool {
        self.kinds.values().any(|kind| {
            kind.markers
                .iter()
                .any(|marker| crate::classify::marks(marker, name))
        })
    }

    /// The classes a kind names as its manifests.
    pub fn kind_manifests(&self, name: &str) -> BTreeSet<String> {
        self.kinds
            .get(name)
            .map(|kind| kind.manifests.clone())
            .unwrap_or_default()
    }

    /// Every kind's name.
    pub fn kind_names(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }

    /// The files whose presence marks a directory as a unit or
    /// workspace of the kind `name`.
    pub fn kind_markers(&self, name: &str) -> BTreeSet<String> {
        self.kinds
            .get(name)
            .map(|kind| {
                kind.markers
                    .iter()
                    .map(|marker| marker.file.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The tags of the class `name`, each with the tags it descends
    /// from.
    pub fn class_tags(&self, name: &str) -> BTreeSet<String> {
        self.classes
            .get(name)
            .map(|class| self.with_parents(&class.tags))
            .unwrap_or_default()
    }

    /// The KDL schema the files of the class `name` are read under: its
    /// own, else that of the first class it inherits that names one.
    pub fn class_schema(&self, name: &str) -> Option<String> {
        let class = self.classes.get(name)?;
        class.schema.clone().or_else(|| {
            class.inherits.iter().find_map(|parent| {
                self.classes
                    .get(parent)
                    .and_then(|parent| parent.schema.clone())
            })
        })
    }

    /// The tags of the kind `name`, each with the tags it descends
    /// from.
    pub fn kind_tags(&self, name: &str) -> BTreeSet<String> {
        self.kinds
            .get(name)
            .map(|kind| self.with_parents(&kind.tags))
            .unwrap_or_default()
    }

    /// Whether `name` is a workspace kind.
    pub fn is_workspace_kind(&self, name: &str) -> bool {
        self.kinds
            .get(name)
            .is_some_and(|kind| kind.role == Role::Workspace)
    }

    /// Whether `name` is a component kind.
    pub fn is_component_kind(&self, name: &str) -> bool {
        self.kinds
            .get(name)
            .is_some_and(|kind| kind.role == Role::Component)
    }

    /// Whether a facet of the library or of the map declares the tag.
    pub fn has_tag(&self, name: &str) -> bool {
        self.tags.contains(name)
    }

    /// `tags` with every tag one of them descends from.
    pub fn with_parents(&self, tags: &BTreeSet<String>) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for tag in tags {
            let mut next = Some(tag.as_str());
            while let Some(tag) = next.filter(|tag| all.insert((*tag).to_owned())) {
                next = self.tag_parents.get(tag).map(String::as_str);
            }
        }
        all
    }

    fn add(&mut self, value: &Item, profile: Option<&str>, site: Site) {
        let tier = match profile {
            None => Tier::Repository,
            Some(BASE_PROFILE) => Tier::Base,
            Some(_) => Tier::Profile,
        };
        match value {
            Item::Class(class) => {
                self.classes.insert(
                    class.name.as_str().to_owned(),
                    class_decl(class, tier, profile, site),
                );
            }
            Item::WorkspaceDeclaration(kind) => self.kind(kind, Role::Workspace, profile),
            Item::Component(kind) => self.kind(kind, Role::Component, profile),
            Item::Part(kind) => self.kind(kind, Role::Part, profile),
            Item::Tag(tag) => {
                self.tags.insert(tag.name.as_str().to_owned());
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
        let names = |refs: &Option<Vec<map_kdl::types::ClassRef>>| -> BTreeSet<String> {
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
                tags: kind
                    .tags
                    .iter()
                    .map(|tag| tag.written().to_owned())
                    .collect(),
            },
        );
    }
}

fn class_decl(class: &Class, tier: Tier, profile: Option<&str>, site: Site) -> ClassDecl {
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
        inherits: class
            .inherits
            .iter()
            .map(|class| class.written().to_owned())
            .collect(),
        tags: class
            .tags
            .iter()
            .map(|tag| tag.written().to_owned())
            .collect(),
        content: class
            .content
            .as_ref()
            .map(|content| content.as_str().to_owned()),
        attributes: class
            .attributes
            .iter()
            .map(|(name, attribute)| (name.clone(), attribute.value.clone()))
            .collect(),
        schema: class
            .schema
            .as_ref()
            .map(|schema| schema.as_str().to_owned()),
        site,
    }
}

/// Each declaration of a reading with where it was written.
fn declarations(reading: &Reading<Item>) -> impl Iterator<Item = (&Item, Site)> {
    reading.items().iter().filter_map(|item| match item {
        TypedItem::Declaration {
            value,
            origin,
            site,
            ..
        } => Some((
            value,
            Site::new(
                origin.path.clone(),
                site.map(|at| (at.span.start.line, at.span.start.column)),
            ),
        )),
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
