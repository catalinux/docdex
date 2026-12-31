//! Manifest identities are repository paths. A package name alone is never an identity.
use super::typed::{GraphNode, ImpactGraphV3, Relation, RelationEvidence, Resolution};
use crate::libs_source_resolver::build_manifest as read;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn ancestors(file: &str) -> impl Iterator<Item = &Path> {
    Path::new(file).ancestors().skip(1)
}

fn members(v: &Value) -> Option<&Vec<Value>> {
    v.pointer("/workspaces/packages")
        .or_else(|| v.get("workspaces"))
        .or_else(|| v.pointer("/workspace/members"))?
        .as_array()
}

fn matches_member(workspace: &Value, relative: &Path) -> bool {
    let matches = |p: &Value| {
        p.as_str().is_some_and(|p| {
            let p = Path::new(p);
            p.components().count() == relative.components().count()
                && p.iter().zip(relative).all(|(a, b)| a == "*" || a == b)
        })
    };
    members(workspace).is_some_and(|m| m.iter().any(matches))
        && !workspace
            .pointer("/workspace/exclude")
            .and_then(Value::as_array)
            .is_some_and(|m| m.iter().any(matches))
}

fn nearest(root: &Path, file: &str, name: &str) -> Option<(PathBuf, Value)> {
    for dir in ancestors(file) {
        let path = dir.join(name);
        if root.join(&path).is_file() {
            return Some((path.clone(), read(root, &path)?));
        }
    }
    None
}

fn workspace(root: &Path, file: &str, name: &str) -> Option<(PathBuf, Value)> {
    for dir in ancestors(file) {
        let path = dir.join(name);
        if root.join(&path).is_file() {
            let manifest = read(root, &path)?;
            if manifest.get("workspaces").is_some()
                || manifest.get("workspace").is_some_and(Value::is_object)
            {
                return Some((path, manifest));
            }
        }
    }
    None
}

// Expand only literal segments and one-directory stars, with a bound on total work.
fn package(root: &Path, dir: &Path, manifest: &Value, name: &str) -> Option<(PathBuf, Value)> {
    let mut found = None;
    let mut budget = 4096usize;
    for pattern in members(manifest)? {
        let mut dirs = vec![dir.to_owned()];
        for part in Path::new(pattern.as_str()?).components() {
            if part == Component::CurDir {
                continue;
            }
            let Component::Normal(segment) = part else {
                return None;
            };
            let mut next = Vec::new();
            for base in dirs {
                budget = budget.checked_sub(1)?;
                if segment == "*" {
                    let abs = root.join(&base);
                    if !abs.is_dir() {
                        continue;
                    }
                    if abs.canonicalize().ok()? != abs {
                        return None;
                    }
                    for entry in std::fs::read_dir(abs).ok()? {
                        budget = budget.checked_sub(1)?;
                        let entry = entry.ok()?;
                        if entry.file_type().ok()?.is_dir() {
                            next.push(base.join(entry.file_name()));
                        }
                    }
                } else {
                    next.push(base.join(segment))
                }
            }
            dirs = next;
        }
        for base in dirs {
            let path = base.join("package.json");
            if !root.join(&path).is_file() {
                continue;
            }
            let item = read(root, &path)?;
            if item["name"] == name {
                if found
                    .as_ref()
                    .is_some_and(|(other, _): &(PathBuf, Value)| other != &base)
                {
                    return None;
                }
                found = Some((base, item));
            }
        }
    }
    found
}

fn mapping<'a>(pattern: &str, spec: &'a str) -> Option<&'a str> {
    if let Some((a, b)) = pattern.split_once('*') {
        spec.strip_prefix(a)?.strip_suffix(b)
    } else {
        (pattern == spec).then_some("")
    }
}

pub(super) fn resolve(
    root: &Path,
    file: &str,
    spec: &str,
    candidate: fn(&Path, &str, PathBuf) -> Option<String>,
) -> Option<String> {
    if spec.is_empty()
        || spec.contains([':', '\\'])
        || Path::new(spec)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let ws = workspace(&root, file, "package.json");
    let boundary = ws
        .as_ref()
        .and_then(|(p, _)| p.parent())
        .unwrap_or(Path::new(""));
    let resolve_in = |base: PathBuf, scope: &Path| {
        let dest = candidate(&root, file, base)?;
        if !Path::new(&dest).starts_with(scope)
            || workspace(&root, &dest, "package.json")
                .as_ref()
                .map(|w| &w.0)
                != ws.as_ref().map(|w| &w.0)
        {
            return None;
        }
        Some(dest)
    };
    if let Some((config, json)) =
        nearest(&root, file, "tsconfig.json").filter(|(p, _)| p.starts_with(boundary))
    {
        let opts = &json["compilerOptions"];
        let base = config
            .parent()?
            .join(opts["baseUrl"].as_str().unwrap_or("."));
        if let Some(paths) = opts["paths"].as_object() {
            let best = paths
                .iter()
                .filter_map(|(p, v)| {
                    Some((p.find('*').unwrap_or(usize::MAX), mapping(p, spec)?, v))
                })
                .max_by_key(|t| t.0);
            if let Some((_, capture, targets)) = best {
                // A wildcard alias can match a package name without supplying a file.
                if let Some(dest) = targets.as_array()?.iter().find_map(|t| {
                    resolve_in(base.join(t.as_str()?.replace('*', capture)), boundary)
                }) {
                    return Some(dest);
                }
            }
        }
        if opts["baseUrl"].is_string() {
            if let Some(dest) = resolve_in(base.join(spec), boundary) {
                return Some(dest);
            }
        }
    }
    let (_, manifest) = ws.as_ref()?;
    let owner = nearest(&root, file, "package.json")?.0;
    let relative = owner.parent()?.strip_prefix(boundary).ok()?;
    if !relative.as_os_str().is_empty() && !matches_member(manifest, relative) {
        return None;
    }
    let end = spec
        .match_indices('/')
        .nth(usize::from(spec.starts_with('@')))
        .map_or(spec.len(), |x| x.0);
    let (dir, item) = package(&root, boundary, manifest, &spec[..end])?;
    if end < spec.len() {
        return resolve_in(dir.join(&spec[end + 1..]), &dir);
    }
    for field in ["source", "module", "main", "types"] {
        if let Some(entry) = item[field].as_str() {
            if let Some(dest) = resolve_in(dir.join(entry), &dir) {
                return Some(dest);
            }
        }
    }
    resolve_in(dir.join("index"), &dir)
}

fn link(
    graph: &mut ImpactGraphV3,
    source: String,
    target: String,
    relation: Relation,
    path: &Path,
) {
    graph.relations.push(RelationEvidence {
        source,
        target,
        relation,
        path: key(path),
        range: None,
        generator: Some("manifest-v1".into()),
        generation: graph.generation.clone(),
        resolution: Resolution::Syntactic,
        confidence: None,
        legacy_kind: None,
    });
}

pub(super) fn enrich(graph: &mut ImpactGraphV3, root: &Path, file: &str) {
    let Ok(root) = root.canonicalize() else {
        return;
    };
    let cargo = file.ends_with(".rs");
    let name = if cargo { "Cargo.toml" } else { "package.json" };
    let Some((path, json)) = nearest(&root, file, name) else {
        return;
    };
    if cargo && !json["package"].is_object() {
        return;
    }
    let id = format!("package:{}", key(&path));
    // The index visits each selected file once. Emit shared edges only when
    // their package or target first appears, without rescanning all relations.
    let first_package = graph.nodes.insert(id.clone(), GraphNode::Package).is_none();
    link(
        graph,
        format!("file:{file}"),
        id.clone(),
        Relation::BelongsTo,
        &path,
    );
    let dir = path.parent().unwrap();
    if let Some((ws, v)) = first_package
        .then(|| workspace(&root, file, name))
        .flatten()
    {
        if ws != path
            && dir
                .strip_prefix(ws.parent().unwrap())
                .is_ok_and(|rel| matches_member(&v, rel))
        {
            let parent = format!("package:{}", key(&ws));
            graph.nodes.insert(parent.clone(), GraphNode::Package);
            link(graph, id.clone(), parent, Relation::BelongsTo, &ws);
        }
    }
    if !cargo {
        return;
    }
    let mut targets = Vec::new();
    if json["lib"].is_object() || json["package"]["autolib"] != false {
        targets.push(("lib", json["lib"]["path"].as_str().unwrap_or("src/lib.rs")));
    }
    if json["package"]["autobins"] != false {
        targets.push(("bin", "src/main.rs"));
    }
    for kind in ["bin", "example", "test", "bench"] {
        for target in json[kind].as_array().into_iter().flatten() {
            if let Some(entry) = target["path"].as_str() {
                targets.push((kind, entry));
            }
        }
    }
    for (kind, entry) in targets {
        if dir.join(entry) != Path::new(file) {
            continue;
        }
        let target = format!("target:{}:{kind}:{file}", key(&path));
        if graph
            .nodes
            .insert(target.clone(), GraphNode::BuildTarget)
            .is_some()
        {
            continue;
        }
        link(graph, id.clone(), target.clone(), Relation::Builds, &path);
        link(
            graph,
            format!("file:{file}"),
            target,
            Relation::BelongsTo,
            &path,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{IndexConfig, Indexer};
    use std::fs;
    #[test]
    fn separates_workspaces_targets_and_aliases() -> anyhow::Result<()> {
        let repo = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let state = tempfile::tempdir()?;
        for name in ["one", "two"] {
            let dir = root.join(name);
            fs::create_dir_all(dir.join("packages/ui"))?;
            fs::create_dir_all(dir.join("packages/app"))?;
            fs::write(dir.join("package.json"), r#"{"workspaces":["packages/*"]}"#)?;
            fs::write(
                dir.join("packages/ui/package.json"),
                r#"{"name":"@lib/ui","source":"entry.ts"}"#,
            )?;
            fs::write(dir.join("packages/app/package.json"), r#"{"name":"app"}"#)?;
            fs::write(dir.join("packages/ui/entry.ts"), "export const entry=1;")?;
            fs::write(dir.join("packages/ui/style.ts"), "export const style=1;")?;
            fs::write(
                dir.join("tsconfig.json"),
                r#"{"compilerOptions":{"baseUrl":".","paths":{"@ui/*":["packages/ui/*"],"bad":["../two/packages/ui/entry"],"*":["generated/*"]}}}"#,
            )?;
            fs::write(
                dir.join("packages/app/main.ts"),
                "import '@lib/ui'; import '@ui/style';",
            )?;
        }
        fs::write(root.join("Cargo.toml"), "[workspace]\nmembers=['one']")?;
        fs::write(
            root.join("one/Cargo.toml"),
            "[package]\nname='cli'\n[[bin]]\npath='cli.rs'",
        )?;
        fs::write(root.join("one/cli.rs"), "fn main(){}")?;
        let config = IndexConfig::with_overrides(
            &root,
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(root.clone(), config)?;
        index.reindex_all_blocking()?;
        let app = "one/packages/app/main.ts";
        let graph = index.typed_impact_graph(&[
            app.into(),
            "one/cli.rs".into(),
            "one/packages/ui/style.ts".into(),
            "one/packages/ui/entry.ts".into(),
        ])?;
        assert_eq!(
            graph
                .relations
                .iter()
                .filter(|e| e.source == "package:one/packages/ui/package.json"
                    && e.target == "package:one/package.json"
                    && e.relation == Relation::BelongsTo)
                .count(),
            1
        );
        let graph = ImpactGraphV3::from_json(&serde_json::to_vec(&graph)?)?;
        let imports = graph
            .legacy_edges()
            .into_iter()
            .filter(|e| e.source == app)
            .map(|e| e.target)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            imports,
            [
                "one/packages/ui/entry.ts".into(),
                "one/packages/ui/style.ts".into()
            ]
            .into()
        );
        for (from, to, kind) in [
            (
                "package:one/packages/app/package.json",
                "package:one/package.json",
                Relation::BelongsTo,
            ),
            (
                "package:one/Cargo.toml",
                "package:Cargo.toml",
                Relation::BelongsTo,
            ),
            (
                "package:one/Cargo.toml",
                "target:one/Cargo.toml:bin:one/cli.rs",
                Relation::Builds,
            ),
        ] {
            assert!(
                graph
                    .relations
                    .iter()
                    .any(|e| e.source == from && e.target == to && e.relation == kind),
                "{from} -> {to}"
            );
        }
        fs::write(
            root.join("one/packages/app/package.json"),
            r#"{"name":"@lib/ui"}"#,
        )?;
        let res = crate::impact::extract_import_edges(
            &root,
            state.path(),
            app,
            "import '@lib/ui'; import 'bad';",
        );
        assert!(res.edges.is_empty());
        Ok(())
    }
}
