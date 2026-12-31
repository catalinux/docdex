use super::*;
use crate::symbols::{vue::component_blocks, SourceLines, SymbolRange};

type Locations = BTreeMap<(String, Option<String>), SymbolRange>;

fn resolve_style(root: &Path, file: &str, spec: &str) -> Option<String> {
    resolve_scss_import(root, file, spec)
        .or_else(|| super::super::build::resolve(root, file, spec, scss_candidate))
}

fn resolve_script(root: &Path, file: &str, spec: &str) -> Option<String> {
    resolve_js_ts_import(root, &format!("{file}.ts"), spec)
}

fn imports(block: crate::symbols::vue::ScriptBlock<'_>, path: &str) -> Vec<LocatedImport> {
    if let Some((src, range)) = block.src {
        return vec![(
            range,
            Some(ImportRef {
                path: ImportPath::Exact(src.to_owned()),
                kind: "import",
                language: block.language,
            }),
        )];
    }
    let mut items = Vec::new();
    if block.language == SourceLanguage::Scss {
        items.extend(scss_imports(block.content).map(|(r, i)| (r, Some(i))));
    } else if let Some(tree) = parse_tree(block.language, path, block.content) {
        let mut bindings = JsBindings::new(path);
        collect_js_ts_imports(
            block.content,
            tree.root_node(),
            block.language,
            &mut items,
            &mut bindings,
        );
        if tree.root_node().has_error() {
            items.push((tree.root_node().byte_range(), None));
        }
    } else {
        items.push((0..block.content.len(), None));
    }
    for (range, _) in &mut items {
        range.start += block.offset;
        range.end += block.offset;
    }
    items
}

pub(in crate::impact) fn vue_edges(
    root: &Path,
    state: &Path,
    path: &str,
    source: &str,
) -> (ImpactEdgeBuildResult, Locations) {
    let hints = import_hints_for_repo(root, state);
    let known = hint_edges_for_source(root, path, &hints, &resolve_js_ts_import);
    let mut edges: BTreeSet<_> = known.edges.into_iter().collect();
    let mut locations = Locations::new();
    let lines = SourceLines::new(source);
    let mut total = 0;
    let mut samples = Vec::new();
    let mut report = |line: u32, reason: &str| {
        total += 1;
        if samples.len() < UNRESOLVED_IMPORT_SAMPLE_LIMIT {
            samples.push(format!("Vue line {line}: {reason}"));
        }
    };
    match component_blocks(source, true) {
        Err(_) => report(1, "unsupported or malformed block"),
        Ok(blocks) => {
            for block in blocks {
                let resolver: fn(&Path, &str, &str) -> Option<String> = match block.language {
                    SourceLanguage::Scss => resolve_style,
                    SourceLanguage::TypeScript => resolve_script,
                    _ => resolve_js_ts_import,
                };
                for (bytes, item) in imports(block, path) {
                    let range = lines.range(bytes.start, bytes.end);
                    let Some(item) = item.filter(|i| matches!(i.path, ImportPath::Exact(_))) else {
                        report(range.start_line, "unresolved expression or invalid script");
                        continue;
                    };
                    let Some(targets) = resolve_import_ref(root, path, &item, &hints, &resolver)
                    else {
                        if should_report_unresolved(&item)
                            || matches!(&item.path,ImportPath::Exact(p) if p.starts_with("@/") || p.is_empty())
                        {
                            report(range.start_line, "unresolved local import");
                        }
                        continue;
                    };
                    for target in targets {
                        if target.target == path || known.override_targets.contains(&target.target)
                        {
                            continue;
                        }
                        let kind = target.kind.or_else(|| Some(item.kind.into()));
                        locations
                            .entry((format!("file:{}", target.target), kind.clone()))
                            .or_insert_with(|| range.clone());
                        edges.insert(ImpactGraphEdge {
                            source: path.into(),
                            target: target.target,
                            kind,
                        });
                    }
                }
            }
        }
    }
    let diagnostics = (total > 0).then_some(ImpactDiagnostics {
        unresolved_imports_total: total,
        unresolved_imports_sample: samples,
    });
    (
        ImpactEdgeBuildResult {
            edges: edges.into_iter().collect(),
            diagnostics,
        },
        locations,
    )
}

#[test]
fn vue_import_bindings_respect_function_scope() -> anyhow::Result<()> {
    let repo = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    for file in ["Outer.vue", "Inner.vue"] {
        std::fs::write(repo.path().join(file), "<template/>")?;
    }
    let source = r#"<script setup lang="ts">
const path = './Outer.vue';
function load(path: string) { return import(path); }
const choose = path => import(path);
function local() { const path = './Inner.vue'; }
import(path);
</script>"#;
    let (result, locations) = vue_edges(repo.path(), state.path(), "App.vue", source);
    assert_eq!(result.edges.len(), 1, "{:?}", result.edges);
    assert_eq!(result.edges[0].target, "Outer.vue");
    assert_eq!(locations.values().next().unwrap().start_line, 6);
    assert_eq!(result.diagnostics.unwrap().unresolved_imports_total, 2);
    Ok(())
}

#[test]
fn vue_forgets_reassigned_import_paths() -> anyhow::Result<()> {
    let repo = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    std::fs::write(repo.path().join("Old.vue"), "<template/>")?;
    let source = "<script setup>\nlet name='./Old.vue';\nname=pick();\nimport(name);\n</script>";
    let (result, _) = vue_edges(repo.path(), state.path(), "App.vue", source);
    assert!(result.edges.is_empty(), "{:?}", result.edges);
    let diag = result.diagnostics.unwrap();
    assert_eq!(diag.unresolved_imports_total, 1);
    assert!(diag.unresolved_imports_sample[0].contains("line 4"));
    Ok(())
}

#[test]
fn vue_graph_preserves_locations_and_workspace_boundaries() -> anyhow::Result<()> {
    use crate::index::{IndexConfig, Indexer};
    let repo = tempfile::tempdir()?;
    let root = repo.path().canonicalize()?;
    let state = tempfile::tempdir()?;
    for name in ["a", "b"] {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("ui"))?;
        std::fs::write(dir.join("package.json"), r#"{"workspaces":["ui"]}"#)?;
        std::fs::write(
            dir.join("ui/package.json"),
            r#"{"name":"@lib/ui","source":"entry.ts"}"#,
        )?;
        std::fs::write(dir.join("ui/entry.ts"), "export const entry=1;")?;
    }
    let text="<template>{{ 'π' }}</template>\r\n<script setup lang=\"ts\">\r\nimport {entry} from '@lib/ui';\r\nconst c=import('./Card.vue');\r\nimport(unknown);\r\n</script>\r\n<style lang='scss'>\r\n@use '@/theme';\r\n</style>";
    for (path, body) in [
        ("App.vue", text),
        (
            "Card.vue",
            "<script src='./External.ts'></script><style src='./More.scss'></style>",
        ),
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"paths":{"@/*":["./ui/*"]}}}"#,
        ),
        ("ui/_theme.scss", "$red:red;"),
        ("External.ts", "export const x=1;"),
        ("More.scss", "a{}"),
    ] {
        std::fs::write(root.join("a").join(path), body)?;
    }
    let config =
        IndexConfig::with_overrides(&root, Some(state.path().to_owned()), vec![], vec![], true)?;
    let index = Indexer::with_config(root, config)?;
    index.reindex_all_blocking()?;
    let graph = index.typed_impact_graph(&["a/App.vue".into(), "a/Card.vue".into()])?;
    let controls = ImpactQueryControls {
        max_edges: 50,
        max_depth: 1,
        edge_types: None,
    };
    let app = graph.legacy_response("repo", "a/App.vue", &controls);
    assert_eq!(app.outbound.len(), 3, "{app:?}");
    let diag = app.diagnostics.unwrap();
    assert_eq!(diag.unresolved_imports_total, 1);
    assert!(diag.unresolved_imports_sample[0].contains("line 5"));
    for (src, dest, line) in [
        ("App.vue", "ui/entry.ts", 3),
        ("App.vue", "Card.vue", 4),
        ("App.vue", "ui/_theme.scss", 8),
        ("Card.vue", "External.ts", 1),
        ("Card.vue", "More.scss", 1),
    ] {
        let inbound = graph
            .legacy_response("repo", &format!("a/{dest}"), &controls)
            .inbound;
        assert!(inbound.contains(&format!("a/{src}")), "{dest} {inbound:?}");
        assert!(
            graph
                .relations
                .iter()
                .any(|e| e.source == format!("file:a/{src}")
                    && e.target == format!("file:a/{dest}")
                    && e.range.as_ref().is_some_and(|r| r.start_line == line)),
            "{dest}"
        );
    }
    Ok(())
}
