//! The public identifiers of every component and part, read by their
//! kinds' identity rules and overridden by the map. An identifier is
//! exclusive only within its dimension, so a unit may carry several.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::Extractor;

use crate::catalog::{Catalog, Role};
use crate::classify::{Classification, Home};
use crate::template::{self, Vars};
use crate::{Finding, Model, Site, Tree, glob};

/// The identifiers of every component and part of a classified map.
#[derive(Clone, Debug, Default)]
pub struct Identities {
    units: BTreeMap<String, UnitIdentity>,
    parts: BTreeMap<String, PartIdentity>,
    findings: Vec<Finding>,
}

/// One component's identifiers: what the map declares for it and what
/// each of its kinds reads, by dimension.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitIdentity {
    pub key: Option<String>,
    pub declared: Option<String>,
    pub name: Option<String>,
    /// The binary names the map declares, over every name a kind reads.
    pub declared_binaries: Option<Vec<String>>,
    /// The further names the map declares the unit is deployed under,
    /// which a stack's bindings may name it by; none is an identifier.
    pub aliases: Vec<String>,
    pub claims: Vec<Claim>,
}

/// What one kind placed at a component reads as its identifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub dimension: String,
    pub kind: String,
    pub id: Option<String>,
    pub binaries: Vec<String>,
}

/// One part's identifier, in the dimension of its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartIdentity {
    pub kind: String,
    pub dimension: String,
    pub id: Option<String>,
}

/// Where a unit's identifier comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The map declares it, over whatever the kinds read.
    Declared,
    /// Every dimension that reads one reads the same value.
    Inferred,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Declared => "declared",
            Source::Inferred => "inferred",
        }
    }
}

impl UnitIdentity {
    /// Every name a stack's bindings may name the unit by: the declared
    /// identifier, each one a kind reads, and each alias.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.declared
            .iter()
            .chain(self.claims.iter().filter_map(|claim| claim.id.as_ref()))
            .chain(&self.aliases)
            .map(String::as_str)
    }

    /// The unit's one identifier and where it comes from: the declared
    /// one, else the value every claim agrees on; none when claims in
    /// different dimensions differ, since each is right in its own.
    pub fn id(&self) -> Option<(&str, Source)> {
        if let Some(declared) = &self.declared {
            return Some((declared, Source::Declared));
        }
        let read: BTreeSet<&str> = self.claims.iter().filter_map(|c| c.id.as_deref()).collect();
        match read.into_iter().collect::<Vec<_>>().as_slice() {
            [only] => Some((only, Source::Inferred)),
            _ => None,
        }
    }

    /// The unit's binary names and where they come from: the declared
    /// ones, else every name its kinds read, sorted and without repeats.
    pub fn binaries(&self) -> (Vec<&str>, Source) {
        if let Some(declared) = &self.declared_binaries {
            return (
                declared.iter().map(String::as_str).collect(),
                Source::Declared,
            );
        }
        let read: BTreeSet<&str> = self
            .claims
            .iter()
            .flat_map(|claim| claim.binaries.iter().map(String::as_str))
            .collect();
        (read.into_iter().collect(), Source::Inferred)
    }
}

impl Identities {
    /// Every component's identifiers, by path.
    pub fn units(&self) -> impl Iterator<Item = (&str, &UnitIdentity)> {
        self.units.iter().map(|(path, unit)| (path.as_str(), unit))
    }

    /// The identifiers of the component at `path`.
    pub fn unit(&self, path: &str) -> Option<&UnitIdentity> {
        self.units.get(path)
    }

    /// Every part's identifier, by part path.
    pub fn parts(&self) -> impl Iterator<Item = (&str, &PartIdentity)> {
        self.parts.iter().map(|(path, part)| (path.as_str(), part))
    }

    /// The identifier of the part at `path`.
    pub fn part(&self, path: &str) -> Option<&PartIdentity> {
        self.parts.get(path)
    }

    /// Every finding, ordered by site.
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
}

/// Resolve the identifiers of every component and part `classified`
/// holds.
pub fn identify(
    model: &Model,
    catalog: &Catalog,
    tree: &Tree,
    classified: &Classification,
) -> Identities {
    let mut reader = Reader {
        model,
        catalog,
        tree,
        classified,
        ids: BTreeMap::new(),
        bad_templates: BTreeSet::new(),
        findings: Vec::new(),
    };
    // Shallow components first: a kind sitting within another reads its
    // enclosing component's identifier.
    let mut paths: Vec<&str> = classified.components().map(|(path, _)| path).collect();
    paths.sort_by_key(|path| (glob::depth(path), *path));
    let mut units = BTreeMap::new();
    for path in paths {
        units.insert(path.to_owned(), reader.unit(path));
    }
    let parts = classified
        .homes
        .iter()
        .map(|(part, home)| (part.clone(), reader.part(part, home)))
        .collect();
    let mut findings = reader.findings;
    for (path, unit) in &units {
        conflicts(path, unit, &mut findings);
    }
    taken_aliases(&units, &mut findings);
    findings.sort();
    findings.dedup();
    Identities {
        units,
        parts,
        findings,
    }
}

/// Report each dimension in which `unit` reads several identifiers when
/// the map declares none.
fn conflicts(path: &str, unit: &UnitIdentity, findings: &mut Vec<Finding>) {
    if unit.declared.is_some() {
        return;
    }
    let mut by_dimension: BTreeMap<&str, Vec<&Claim>> = BTreeMap::new();
    for claim in &unit.claims {
        by_dimension
            .entry(&claim.dimension)
            .or_default()
            .push(claim);
    }
    for (dimension, claims) in by_dimension {
        let ids: BTreeSet<&str> = claims.iter().filter_map(|c| c.id.as_deref()).collect();
        if ids.len() < 2 {
            continue;
        }
        let kinds: Vec<&str> = claims.iter().map(|c| c.kind.as_str()).collect();
        let ids: Vec<&str> = ids.into_iter().collect();
        findings.push(Finding::new(
            &diagnostics::IDENTITY_CONFLICT,
            format!(
                "{path} reads ids {} in dimension {dimension} (kinds {}); declare its id in a unit override",
                ids.join(" and "),
                kinds.join(" and ")
            ),
            Site::new(path.to_owned(), None),
        ));
    }
}

/// Report each alias another unit is also known by, through an
/// identifier or an alias of its own: a binding naming it could not
/// tell the two apart.
fn taken_aliases(units: &BTreeMap<String, UnitIdentity>, findings: &mut Vec<Finding>) {
    let mut known: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (path, unit) in units {
        for name in unit.names() {
            known.entry(name).or_default().insert(path);
        }
    }
    for (path, unit) in units {
        for alias in &unit.aliases {
            let others: Vec<&str> = known
                .get(alias.as_str())
                .into_iter()
                .flatten()
                .copied()
                .filter(|other| *other != path)
                .collect();
            if others.is_empty() {
                continue;
            }
            findings.push(Finding::new(
                &diagnostics::ALIAS_TAKEN,
                format!(
                    "{path} declares alias {alias}, which {} is also known by; a binding naming it would bind both",
                    others.join(" and ")
                ),
                Site::new(path.clone(), None),
            ));
        }
    }
}

struct Reader<'a> {
    model: &'a Model,
    catalog: &'a Catalog,
    tree: &'a Tree,
    classified: &'a Classification,
    /// The identifier each (component, kind) resolved to, declared
    /// overrides applied.
    ids: BTreeMap<(String, String), String>,
    bad_templates: BTreeSet<String>,
    findings: Vec<Finding>,
}

impl Reader<'_> {
    fn unit(&mut self, path: &str) -> UnitIdentity {
        let declared = self
            .model
            .units
            .get(path)
            .map(|(unit, _)| unit)
            .filter(|_| !path.contains('*'));
        let mut unit = UnitIdentity {
            key: declared.and_then(|u| u.key.as_ref().map(|key| key.as_str().to_owned())),
            declared: declared.and_then(|u| u.id.as_ref().map(|id| id.as_str().to_owned())),
            name: declared.and_then(|u| u.name.as_ref().map(|name| name.as_str().to_owned())),
            declared_binaries: declared.and_then(|u| {
                u.binaries
                    .as_ref()
                    .map(|names| names.iter().map(|name| name.as_str().to_owned()).collect())
            }),
            aliases: declared
                .map(|u| {
                    u.aliases
                        .iter()
                        .map(|name| name.as_str().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            claims: Vec::new(),
        };
        let kinds: Vec<String> = self
            .classified
            .components
            .get(path)
            .map(|component| component.kinds().map(str::to_owned).collect())
            .unwrap_or_default();
        for kind in kinds {
            let Some(rules) = self
                .catalog
                .kinds
                .get(&kind)
                .and_then(|decl| decl.identity.clone())
            else {
                continue;
            };
            let vars = self.component_vars(path, &kind);
            let id = self
                .first(&rules.id, path, &vars, None)
                .map(|id| self.scoped(path, &kind, id));
            let binaries = self.all(&rules.binary, path, &vars, id.as_deref());
            if let Some(resolved) = unit.declared.clone().or_else(|| id.clone()) {
                self.ids.insert((path.to_owned(), kind.clone()), resolved);
            }
            unit.claims.push(Claim {
                dimension: self.catalog.dimension(&kind),
                kind,
                id,
                binaries,
            });
        }
        unit
    }

    fn part(&mut self, part: &str, home: &Home) -> PartIdentity {
        let dimension = self.catalog.dimension(&home.kind);
        let decl = self.catalog.kinds.get(&home.kind);
        let within = decl.and_then(|decl| decl.within.clone());
        let mut vars = Vars::new();
        if let Some(within) = &within
            && let Some(id) = self.ids.get(&(home.component.clone(), within.clone()))
        {
            vars.set("component.id", id.clone());
        }
        let relative = relative(part, &home.component);
        vars.set("module-path", module_path(relative));
        vars.set("path", relative.to_owned());
        let id = match self.part_template(&home.kind, &home.component, within.as_deref()) {
            Some((template, site)) => self.expand(&template, site, &vars),
            None => decl
                .and_then(|decl| decl.identity.clone())
                .and_then(|rules| self.first(&rules.id, part, &vars, None)),
        };
        PartIdentity {
            kind: home.kind.clone(),
            dimension,
            id,
        }
    }

    /// The variables a component's own templates read: the identifier
    /// of the component its kind sits within and its path from there.
    /// A kind within a workspace kind has no enclosing identifier.
    fn component_vars(&self, path: &str, kind: &str) -> Vars {
        let mut vars = Vars::new();
        let within = self
            .catalog
            .kinds
            .get(kind)
            .and_then(|decl| decl.within.as_deref())
            .filter(|within| {
                self.catalog
                    .kinds
                    .get(*within)
                    .is_some_and(|decl| decl.role == Role::Component)
            });
        let enclosing = within.and_then(|within| {
            self.classified
                .components
                .iter()
                .filter(|(at, component)| {
                    at.as_str() != path
                        && glob::at_or_below(path, at)
                        && component.kinds().any(|k| k == within)
                })
                .max_by_key(|(at, _)| glob::depth(at))
                .map(|(at, _)| (at.clone(), within.to_owned()))
        });
        match enclosing {
            Some(key) => {
                if let Some(id) = self.ids.get(&key) {
                    vars.set("component.id", id.clone());
                }
                vars.set("path", relative(path, &key.0).to_owned());
            }
            None => vars.set("path", path.to_owned()),
        }
        vars
    }

    /// The part template a workspace override sets for parts of `kind`
    /// whose component lies in that workspace; the deepest such
    /// workspace wins. With the site of the override that sets it.
    fn part_template(
        &self,
        kind: &str,
        home: &str,
        within: Option<&str>,
    ) -> Option<(String, Site)> {
        let home_workspace = within
            .and_then(|within| self.catalog.kinds.get(within))
            .and_then(|decl| decl.within.as_deref())?;
        self.model
            .workspaces
            .iter()
            .filter(|((path, workspace_kind), _)| {
                workspace_kind == home_workspace && glob::at_or_below(home, path)
            })
            .filter_map(|((path, _), (workspace, site))| {
                workspace
                    .parts
                    .iter()
                    .find(|part| part.kind.written() == kind)
                    .and_then(|part| part.id_template.as_ref())
                    .map(|template| (glob::depth(path), template.as_str().to_owned(), site))
            })
            .max_by_key(|(depth, _, _)| *depth)
            .map(|(_, template, site)| (template, site.clone()))
    }

    /// `id` under the npm scope a workspace's `default-scope` gives the
    /// members it names, when the id carries no scope of its own.
    fn scoped(&self, path: &str, kind: &str, id: String) -> String {
        let Some(workspace_kind) = self
            .catalog
            .kinds
            .get(kind)
            .and_then(|decl| decl.within.as_deref())
        else {
            return id;
        };
        if id.starts_with('@') {
            return id;
        }
        let scope = self
            .model
            .workspaces
            .iter()
            .filter(|((at, wk), _)| wk == workspace_kind && glob::at_or_below(path, at))
            .filter_map(|(_, (workspace, _))| workspace.default_scope.as_ref())
            .find(|scope| scope.members.iter().any(|member| glob::unit(member, path)));
        match scope {
            Some(scope) => format!("{}/{id}", scope.scope.as_str()),
            None => id,
        }
    }

    /// The first value the first yielding extractor reads.
    fn first(
        &mut self,
        extractors: &[Extractor],
        at: &str,
        vars: &Vars,
        id: Option<&str>,
    ) -> Option<String> {
        self.all(extractors, at, vars, id).into_iter().next()
    }

    /// Every value the first yielding extractor reads; an extractor
    /// that reads nothing falls back to its `default`, where `id` names
    /// the identifier already read.
    fn all(
        &mut self,
        extractors: &[Extractor],
        at: &str,
        vars: &Vars,
        id: Option<&str>,
    ) -> Vec<String> {
        for extractor in extractors {
            let mut values = self.extract(extractor, at, vars);
            if values.is_empty()
                && let Some(default) = &extractor.default
            {
                match (default.as_str(), id) {
                    ("id", Some(id)) => values.push(id.to_owned()),
                    ("id", None) => {}
                    (literal, _) => values.push(literal.to_owned()),
                }
            }
            if !values.is_empty() {
                return values;
            }
        }
        Vec::new()
    }

    fn extract(&mut self, extractor: &Extractor, at: &str, vars: &Vars) -> Vec<String> {
        let Some(method) = extractor.method else {
            return extractor
                .template
                .as_ref()
                .and_then(|template| {
                    self.expand(template.as_str(), Site::new(at.to_owned(), None), vars)
                })
                .into_iter()
                .collect();
        };
        let (Some(file), Some(query)) = (extractor.operands.first(), extractor.operands.get(1))
        else {
            return Vec::new();
        };
        let path = glob::join(at, file);
        if !self.tree.has(&path) {
            return Vec::new();
        }
        let read = match self.tree.text(&path) {
            Ok(text) => source::read(
                method,
                &text,
                query,
                extractor.keys == Some(true),
                extractor.capture.as_deref(),
            ),
            Err(error) => Err(error.to_string()),
        };
        read.unwrap_or_else(|why| {
            self.findings.push(Finding::new(
                &diagnostics::UNREADABLE_IDENTITY_SOURCE,
                format!("{path} cannot be read for its identity: {why}"),
                Site::new(path, None),
            ));
            Vec::new()
        })
    }

    /// `template` expanded; a template that cannot be is reported once,
    /// at `site`, the first time it is used.
    fn expand(&mut self, template: &str, site: Site, vars: &Vars) -> Option<String> {
        match template::expand(template, vars) {
            Ok(value) => value,
            Err(why) => {
                if self.bad_templates.insert(template.to_owned()) {
                    self.findings.push(Finding::new(
                        &diagnostics::BAD_TEMPLATE,
                        format!("identity template \"{template}\": {why}"),
                        site,
                    ));
                }
                None
            }
        }
    }
}

/// `path` relative to the component at `base`; the component's own path
/// is the empty path.
fn relative<'p>(path: &'p str, base: &str) -> &'p str {
    if path == base {
        ""
    } else {
        glob::below(path, base).unwrap_or(path)
    }
}

/// The module path a part spells from its component: source-root and
/// extension dropped, a directory's `mod` file and the crate-root files
/// naming their directory, segments joined by `::`.
fn module_path(relative: &str) -> String {
    let relative = relative.strip_prefix("src/").unwrap_or(relative);
    let stem = relative
        .rsplit_once('.')
        .filter(|(_, ext)| !ext.contains('/'))
        .map_or(relative, |(stem, _)| stem);
    let mut segments: Vec<&str> = stem.split('/').filter(|s| !s.is_empty()).collect();
    match segments.as_slice() {
        [.., "mod"] => {
            segments.pop();
        }
        ["lib" | "main"] => segments.clear(),
        _ => {}
    }
    segments.join("::")
}

/// Every string value `query` selects in the manifest text `text`, read
/// as `method` says: a dotted TOML key, a JSON or YAML pointer, or a
/// regular expression over the lines, whose group `capture` (the whole
/// match when it names none) is the value. An inherited value reads
/// nothing here.
pub fn extract(
    method: map_kdl::types::ExtractMethod,
    text: &str,
    query: &str,
    capture: Option<&str>,
) -> Result<Vec<String>, String> {
    source::read(method, text, query, false, capture)
}

/// A TOML or YAML document as a JSON value, for readers that walk the
/// whole of it: TOML tables and arrays as objects and arrays, YAML as
/// the first document's mappings, sequences and scalar texts.
pub fn document(
    method: map_kdl::types::ExtractMethod,
    text: &str,
) -> Result<serde_json::Value, String> {
    use map_kdl::types::ExtractMethod;
    match method {
        ExtractMethod::Toml => {
            let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
            serde_json::to_value(table).map_err(|e| e.to_string())
        }
        ExtractMethod::Yaml => source::yaml(text),
        ExtractMethod::Json => {
            serde_json::from_str(&source::json_of_jsonc(text)).map_err(|e| e.to_string())
        }
        _ => Err("no document reader for this method".to_owned()),
    }
}

pub(crate) mod source {
    //! Reading one value set out of a manifest by an extractor.

    use map_kdl::types::ExtractMethod;

    /// Every string value `query` selects in `text`, read as `method`
    /// says: the object keys there with `keys`, and for a line the
    /// group `capture` names (the whole match when it names none).
    pub(super) fn read(
        method: ExtractMethod,
        text: &str,
        query: &str,
        keys: bool,
        capture: Option<&str>,
    ) -> Result<Vec<String>, String> {
        match method {
            ExtractMethod::Toml => {
                let table: toml::Table =
                    text.parse().map_err(|e: toml::de::Error| e.to_string())?;
                let value = serde_json::to_value(table).map_err(|e| e.to_string())?;
                Ok(select(&value, query.split('.'), keys))
            }
            ExtractMethod::Json => {
                let value: serde_json::Value =
                    serde_json::from_str(&json_of_jsonc(text)).map_err(|e| e.to_string())?;
                Ok(select(&value, pointer(query), keys))
            }
            ExtractMethod::Yaml => {
                let value = yaml(text)?;
                Ok(select(&value, pointer(query), keys))
            }
            ExtractMethod::Line => {
                let pattern = regex::Regex::new(query).map_err(|e| e.to_string())?;
                let capture = capture.unwrap_or("0");
                Ok(text
                    .lines()
                    .find_map(|line| {
                        let found = pattern.captures(line)?;
                        let value = match capture.parse::<usize>() {
                            Ok(index) => found.get(index),
                            Err(_) => found.name(capture),
                        };
                        value.map(|value| value.as_str().to_owned())
                    })
                    .into_iter()
                    .collect())
            }
            // Inherited values are versions, which identity does not read.
            _ => Ok(Vec::new()),
        }
    }

    fn pointer(query: &str) -> impl Iterator<Item = &str> {
        query.strip_prefix('/').unwrap_or(query).split('/')
    }

    /// The string values (or, with `keys`, the object keys) at a path
    /// of segments; `*` steps into every element or member.
    fn select<'q>(
        value: &serde_json::Value,
        segments: impl Iterator<Item = &'q str>,
        keys: bool,
    ) -> Vec<String> {
        let mut at = vec![value];
        for segment in segments {
            at = at
                .into_iter()
                .flat_map(|value| -> Vec<&serde_json::Value> {
                    match (segment, value) {
                        ("*", serde_json::Value::Array(items)) => items.iter().collect(),
                        ("*", serde_json::Value::Object(members)) => members.values().collect(),
                        (key, serde_json::Value::Object(members)) => {
                            members.get(key).into_iter().collect()
                        }
                        (index, serde_json::Value::Array(items)) => index
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| items.get(i))
                            .into_iter()
                            .collect(),
                        _ => Vec::new(),
                    }
                })
                .collect();
        }
        let mut found: Vec<String> = at
            .into_iter()
            .flat_map(|value| match value {
                serde_json::Value::Object(members) if keys => members.keys().cloned().collect(),
                serde_json::Value::String(text) if !keys => vec![text.clone()],
                _ => Vec::new(),
            })
            .collect();
        if keys {
            found.sort();
        }
        found
    }

    /// JSON from the JSONC a manifest may be written in: `//` and
    /// `/* */` comments, a comma before a closing bracket and a
    /// byte-order mark removed, whatever lies inside a string kept.
    pub(crate) fn json_of_jsonc(text: &str) -> String {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let bytes = text.as_bytes();
        let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
        // Where a comma was written that a closing bracket may make a
        // trailing one, with only white space or comments after it.
        let mut comma: Option<usize> = None;
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            match byte {
                b'"' => {
                    comma = None;
                    let start = at;
                    at += 1;
                    while at < bytes.len() {
                        match bytes[at] {
                            b'\\' => at += 2,
                            b'"' => {
                                at += 1;
                                break;
                            }
                            _ => at += 1,
                        }
                    }
                    out.extend_from_slice(&bytes[start..at.min(bytes.len())]);
                    continue;
                }
                b'/' if bytes.get(at + 1) == Some(&b'/') => {
                    while at < bytes.len() && bytes[at] != b'\n' {
                        at += 1;
                    }
                    continue;
                }
                b'/' if bytes.get(at + 1) == Some(&b'*') => {
                    at += 2;
                    while at < bytes.len()
                        && !(bytes[at] == b'*' && bytes.get(at + 1) == Some(&b'/'))
                    {
                        // Line breaks are kept, so positions keep their line.
                        if bytes[at] == b'\n' {
                            out.push(b'\n');
                        }
                        at += 1;
                    }
                    at = (at + 2).min(bytes.len());
                    out.push(b' ');
                    continue;
                }
                b',' => {
                    comma = Some(out.len());
                    out.push(byte);
                }
                b'}' | b']' => {
                    if let Some(at_comma) = comma.take() {
                        out[at_comma] = b' ';
                    }
                    out.push(byte);
                }
                b' ' | b'\t' | b'\r' | b'\n' => out.push(byte),
                _ => {
                    comma = None;
                    out.push(byte);
                }
            }
            at += 1;
        }
        String::from_utf8(out).unwrap_or_default()
    }

    /// The first YAML document of `text` as a JSON value: mappings with
    /// their keys' text, sequences, and scalars as their text. Anchors
    /// and aliases are refused, and nesting is bounded.
    pub(crate) fn yaml(text: &str) -> Result<serde_json::Value, String> {
        use granit_parser::{Event, Parser, options};
        use serde_json::Value;

        enum Open {
            Map(serde_json::Map<String, Value>, Option<String>),
            Seq(Vec<Value>),
        }
        fn attach(stack: &mut [Open], root: &mut Option<Value>, value: Value) {
            match stack.last_mut() {
                None => {
                    root.get_or_insert(value);
                }
                Some(Open::Seq(items)) => items.push(value),
                Some(Open::Map(members, pending)) => match pending.take() {
                    Some(key) => {
                        members.insert(key, value);
                    }
                    None => {
                        *pending = Some(match value {
                            Value::String(key) => key,
                            other => other.to_string(),
                        });
                    }
                },
            }
        }
        let options = options! {
            flow_nesting_limit: YAML_DEPTH,
            block_nesting_limit: YAML_DEPTH,
        };
        let mut stack: Vec<Open> = Vec::new();
        let mut root = None;
        for next in Parser::new_from_str_with_options(text, options) {
            let (event, _) = next.map_err(|error| error.to_string())?;
            match event {
                Event::Alias(_) => return Err("aliases are not read".to_owned()),
                Event::Scalar(_, _, anchor, _)
                | Event::SequenceStart(_, anchor, _)
                | Event::MappingStart(_, anchor, _)
                    if anchor != 0 =>
                {
                    return Err("anchors are not read".to_owned());
                }
                Event::Scalar(value, _, _, _) => {
                    attach(&mut stack, &mut root, Value::String(value.into_owned()));
                }
                Event::SequenceStart(..) => stack.push(Open::Seq(Vec::new())),
                Event::MappingStart(..) => stack.push(Open::Map(serde_json::Map::new(), None)),
                Event::SequenceEnd | Event::MappingEnd => {
                    let value = match stack.pop() {
                        Some(Open::Seq(items)) => Value::Array(items),
                        Some(Open::Map(members, _)) => Value::Object(members),
                        None => return Err("a collection closes that never opened".to_owned()),
                    };
                    attach(&mut stack, &mut root, value);
                }
                Event::DocumentEnd if root.is_some() => break,
                _ => {}
            }
        }
        Ok(root.unwrap_or(Value::Null))
    }

    /// How deep a YAML document an identity rule reads may nest.
    const YAML_DEPTH: usize = 64;
}
