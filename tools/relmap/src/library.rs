//! The schemas and the built-in profile library, compiled into the
//! binary as the `$relmap` source, so relmap runs with no relmap source
//! tree beside it; and `relmap library check`, which compares those
//! bytes with a tree.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kdlith_engine::{Source, SourceTree};

use crate::Exit;
use crate::paths;

/// The name maps and the schemas address the library by.
pub(crate) const SOURCE: &str = "relmap";

/// Each file of `pkg/kdl`, keyed by its path under it.
macro_rules! embed {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../../pkg/kdl/", $path)))),*]
    };
}

const FILES: &[(&str, &str)] = embed![
    "profiles/api/profile.kdl",
    "profiles/api/tools.kdl",
    "profiles/apple/profile.kdl",
    "profiles/apple/tools.kdl",
    "profiles/build/profile.kdl",
    "profiles/build/tools.kdl",
    "profiles/bun/tools.kdl",
    "profiles/cloud/awscli.asc",
    "profiles/cloud/profile.kdl",
    "profiles/cloud/tools.kdl",
    "profiles/cloudflare/profile.kdl",
    "profiles/cloudflare/tools.kdl",
    "profiles/config/profile.kdl",
    "profiles/config/tools.kdl",
    "profiles/containers/profile.kdl",
    "profiles/containers/tools.kdl",
    "profiles/content-site/profile.kdl",
    "profiles/core/changelog.kdl",
    "profiles/core/parsers.kdl",
    "profiles/core/patterns.kdl",
    "profiles/core/files.kdl",
    "profiles/core/git.kdl",
    "profiles/core/profile.kdl",
    "profiles/core/style.kdl",
    "profiles/core/tools.kdl",
    "profiles/ctxmod/profile.kdl",
    "profiles/ctxmod/tools.kdl",
    "profiles/dart/profile.kdl",
    "profiles/dart/tools.kdl",
    "profiles/deno/profile.kdl",
    "profiles/deno/tools.kdl",
    "profiles/docs/profile.kdl",
    "profiles/docs/tools.kdl",
    "profiles/dotnet/profile.kdl",
    "profiles/dotnet/tools.kdl",
    "profiles/git/profile.kdl",
    "profiles/git/tools.kdl",
    "profiles/github/tools.kdl",
    "profiles/gleam/profile.kdl",
    "profiles/gleam/tools.kdl",
    "profiles/go/files.kdl",
    "profiles/go/profile.kdl",
    "profiles/go/tools.kdl",
    "profiles/interactive/tools.kdl",
    "profiles/jvm/profile.kdl",
    "profiles/jvm/tools.kdl",
    "profiles/kdl/profile.kdl",
    "profiles/kdl/tools.kdl",
    "profiles/kubernetes/profile.kdl",
    "profiles/kubernetes/tools.kdl",
    "profiles/node/files.kdl",
    "profiles/node/profile.kdl",
    "profiles/node/tools.kdl",
    "profiles/ocaml/profile.kdl",
    "profiles/ocaml/tools.kdl",
    "profiles/php/profile.kdl",
    "profiles/php/tools.kdl",
    "profiles/playwright/tools.kdl",
    "profiles/python/files.kdl",
    "profiles/python/profile.kdl",
    "profiles/python/tools.kdl",
    "profiles/relmap/tools.kdl",
    "profiles/ruby/profile.kdl",
    "profiles/ruby/tools.kdl",
    "profiles/rust/files.kdl",
    "profiles/rust/profile.kdl",
    "profiles/rust/tools.kdl",
    "profiles/security/profile.kdl",
    "profiles/security/tools.kdl",
    "profiles/services/profile.kdl",
    "profiles/services/tools.kdl",
    "profiles/sql/profile.kdl",
    "profiles/sql/tools.kdl",
    "profiles/swift/keys.asc",
    "profiles/swift/profile.kdl",
    "profiles/swift/tools.kdl",
    "profiles/terraform/profile.kdl",
    "profiles/terraform/tools.kdl",
    "profiles/utilities/tools.kdl",
    "profiles/webprobe/tools.kdl",
    "profiles/wasm/profile.kdl",
    "profiles/wasm/tools.kdl",
    "profiles/zig/profile.kdl",
    "profiles/zig/tools.kdl",
    "schemas/cases/root.kdl",
    "schemas/changelog/changes.kdl",
    "schemas/changelog/config.kdl",
    "schemas/changelog/releases.kdl",
    "schemas/changelog/rewrites.kdl",
    "schemas/changelog/root.kdl",
    "schemas/map/artifacts.kdl",
    "schemas/map/choice.kdl",
    "schemas/map/comments.kdl",
    "schemas/map/committed.kdl",
    "schemas/map/edges.kdl",
    "schemas/map/files.kdl",
    "schemas/map/git.kdl",
    "schemas/map/inputs.kdl",
    "schemas/map/lines.kdl",
    "schemas/map/parsers.kdl",
    "schemas/map/profiles.kdl",
    "schemas/map/root.kdl",
    "schemas/map/rules.kdl",
    "schemas/map/run.kdl",
    "schemas/map/scan.kdl",
    "schemas/map/secrets.kdl",
    "schemas/map/tests.kdl",
    "schemas/map/work.kdl",
    "schemas/map/workspace.kdl",
    "schemas/tools/root.kdl",
];

/// The text of an embedded file, by its path under the library.
pub(crate) fn file(path: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|(known, _)| *known == path)
        .map(|(_, text)| *text)
}

/// The embedded library written out as files, for a tool a task runs
/// that reads one of relmap's own documents (kdlith, formatting a map
/// under `$relmap/schemas/map/root.kdl`): `<store>/library/<digest>`,
/// where the digest is that of the embedded bytes, so each build of
/// relmap has its own copy and a copy is never rewritten. Written once,
/// beside it and renamed into place, so a reader never sees half of one.
pub(crate) fn written(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let store = tool_store::location(None, env).ok()?;
    let mut hasher = blake3::Hasher::new();
    for (path, text) in FILES {
        hasher.update(path.as_bytes());
        hasher.update(&[0]);
        hasher.update(&(text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    }
    let digest = hasher.finalize().to_hex();
    let dir = store.join("library").join(&digest.as_str()[..16]);
    if dir.is_dir() {
        return Some(dir);
    }
    let staged = store.join("library").join(format!(
        ".{}.{}",
        &digest.as_str()[..16],
        std::process::id()
    ));
    let write = || -> std::io::Result<()> {
        for (path, text) in FILES {
            let file = staged.join(path);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(file, text)?;
        }
        std::fs::rename(&staged, &dir)
    };
    match write() {
        Ok(()) => Some(dir),
        Err(_) => {
            let _ = std::fs::remove_dir_all(&staged);
            // Another relmap may have renamed its copy into place first.
            dir.is_dir().then_some(dir)
        }
    }
}

/// The library layer a version file records as evidence: the digest of
/// the core changelog layer this relmap embeds, which supplies the
/// categories, channels and limits a record is judged by.
pub(crate) fn evidence() -> serde_json::Value {
    let text = file("profiles/core/changelog.kdl").unwrap_or_default();
    serde_json::json!({
        "core-changelog": format!("blake3:{}", blake3::hash(text.as_bytes()).to_hex()),
    })
}

/// The embedded library as a named source tree.
pub(crate) fn tree() -> SourceTree {
    SourceTree::embedded(FILES.iter().copied())
}

/// The entry a schema loads from: a document held in memory that
/// declares the schema the generated reader was built for and imports
/// its root from the embedded library. An in-memory document reaches
/// files only through a named source, so the root cannot be the entry.
pub(crate) fn schema_entry(family: &str, name: &str, version: &str) -> Source {
    Source::new(
        format!("{family}.kdl"),
        format!(
            "schema {name} version=\"{version}\" {{\n    import \"${SOURCE}/schemas/{family}/root.kdl\"\n}}\n"
        ),
    )
}

/// A document held in memory that imports every profile of the
/// library, read under the map schema's `library` profile: the catalog
/// classification draws on, whichever profiles a map imports.
pub(crate) fn profiles_entry() -> Source {
    let imports: String = FILES
        .iter()
        .filter_map(|(path, _)| path.strip_prefix("profiles/"))
        .filter(|path| path.ends_with("/profile.kdl"))
        .map(|path| format!("    import \"${SOURCE}/profiles/{path}\" repeated=coalesce\n"))
        .collect();
    Source::new(
        "profiles.kdl",
        format!("profile relmap-library {{\n{imports}}}\n"),
    )
}

/// The names of the built-in profiles, and whether each declares a run
/// library beside its profile document.
pub(crate) fn profile_names() -> Vec<(&'static str, bool)> {
    FILES
        .iter()
        .filter_map(|(path, _)| path.strip_prefix("profiles/")?.strip_suffix("/profile.kdl"))
        .map(|name| (name, file(&format!("profiles/{name}/tools.kdl")).is_some()))
        .collect()
}

/// A map held in memory, at `path`, that imports every built-in
/// profile and reads the whole repository: what `relmap map suggest`
/// surveys a repository with before it has a map of its own.
pub(crate) fn draft_map_entry(path: &str) -> Source {
    let imports: String = profile_names()
        .iter()
        .map(|(name, _)| {
            format!("    import \"${SOURCE}/profiles/{name}/profile.kdl\" repeated=coalesce\n")
        })
        .collect();
    Source::new(
        path,
        format!("repo draft {{\n{imports}    area \".\"\n}}\n"),
    )
}

/// The library's run library of the profile `name`, by its import
/// path: its `tools.kdl` where it has one, else its `profile.kdl`; none
/// for a name the library does not hold.
pub(crate) fn library_import(name: &str) -> Option<String> {
    ["tools.kdl", "profile.kdl"]
        .into_iter()
        .map(|document| format!("profiles/{name}/{document}"))
        .find(|path| file(path).is_some())
        .map(|path| format!("${SOURCE}/{path}"))
}

/// The import path of the profile `name`'s `profile.kdl`, where the
/// library holds one.
pub(crate) fn profile_import(name: &str) -> Option<String> {
    let path = format!("profiles/{name}/profile.kdl");
    file(&path).map(|_| format!("${SOURCE}/{path}"))
}

/// A map document held in memory, at `map/suggest.kdl`, of the
/// repository `name`: the `imports` (import paths), each coalesced, and
/// one area that is the whole tree.
pub(crate) fn draft_entry(name: &str, imports: &[String]) -> Source {
    let imports: String = imports
        .iter()
        .map(|path| format!("    import \"{path}\" repeated=coalesce\n"))
        .collect();
    Source::new(
        "map/suggest.kdl",
        format!("repo {name} {{\n{imports}    area \".\"\n}}\n"),
    )
}

/// A changelog configuration held in memory, at `path`, that adds
/// nothing to the built-in core layer: what a repository without its
/// own configuration is read under.
pub(crate) fn core_changelog_entry(path: &str) -> Source {
    Source::new(
        path,
        format!("changelog {{\n    import \"${SOURCE}/profiles/core/changelog.kdl\"\n}}\n"),
    )
}

/// Compare the embedded library with the files under `dir`, printing
/// each difference; findings when any file differs, is missing from the
/// binary, or is missing from the tree.
pub(crate) fn check(dir: &Path) -> Exit {
    let mut tree: BTreeMap<String, PathBuf> = BTreeMap::new();
    if let Err(error) = walk(dir, dir, &mut tree) {
        eprintln!("relmap: cannot read {}: {error}", dir.display());
        return Exit::Usage;
    }
    let embedded: BTreeMap<&str, &str> = FILES.iter().copied().collect();
    let mut drift = 0usize;
    for (path, text) in &embedded {
        match tree.get(*path).map(std::fs::read) {
            None => {
                drift += 1;
                outln!("drift {path}: in the binary, not in the tree");
            }
            Some(Err(error)) => {
                drift += 1;
                outln!("drift {path}: unreadable in the tree: {error}");
            }
            Some(Ok(bytes)) if bytes != text.as_bytes() => {
                drift += 1;
                outln!("drift {path}: the tree's bytes differ from the binary's");
            }
            Some(Ok(_)) => {}
        }
    }
    for path in tree
        .keys()
        .filter(|path| !embedded.contains_key(path.as_str()))
    {
        drift += 1;
        outln!("drift {path}: in the tree, not in the binary");
    }
    if drift == 0 {
        outln!("ok: library check files={}", embedded.len());
        Exit::Clean
    } else {
        outln!(
            "failed: library check files={} drift={drift}",
            embedded.len()
        );
        Exit::Findings
    }
}

/// Every file under `dir`, keyed by its `/`-separated path under `root`.
fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            walk(root, &path, found)?;
        } else {
            found.insert(paths::shown(root, &path), path);
        }
    }
    Ok(())
}
