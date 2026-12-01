use anyhow::Result;
use docdexd::index::{IndexConfig, Indexer};
use docdexd::symbols::{
    extract_ast_nodes_best_effort, extract_symbols_best_effort, language_for_path, SourceLanguage,
    SymbolItem,
};
use std::collections::BTreeSet;

fn position(source: &str, needle: &str) -> (u32, u32) {
    let offset = source.find(needle).expect("fixture token");
    let prefix = &source[..offset];
    let row = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let col = prefix.rfind('\n').map_or(offset, |line| offset - line - 1) + 1;
    (row as u32, col as u32)
}

fn symbol<'a>(symbols: &'a [SymbolItem], name: &str) -> &'a SymbolItem {
    symbols
        .iter()
        .find(|symbol| symbol.name == name)
        .expect(name)
}

#[test]
fn javascript_symbols_keep_vue_paths_and_utf8_crlf_coordinates() -> Result<()> {
    assert_eq!(
        language_for_path("Component.VUE"),
        Some(SourceLanguage::Vue)
    );
    let source = "<template>😀</template>\r\n<script data-label=\"é > x\">function greet() { return 1; }\r\n</script>";
    let symbols =
        extract_symbols_best_effort("repo", "Component.vue", source, SourceLanguage::Vue)?;
    let greet = symbol(&symbols, "greet");
    assert_eq!(greet.kind, "function");
    let (line, col) = position(source, "function greet");
    assert_eq!((greet.range.start_line, greet.range.start_col), (line, col));
    assert!(greet
        .symbol_id
        .starts_with(&format!("repo:Component.vue#{line}:{col}-")));
    assert!(!greet.symbol_id.contains("script.js"));
    let ast = extract_ast_nodes_best_effort("Component.vue", source, SourceLanguage::Vue)?;
    let function = ast
        .nodes
        .iter()
        .find(|node| node.kind == "function_declaration")
        .unwrap();
    assert_eq!(
        (function.range.start_line, function.range.start_col),
        (line, col)
    );
    Ok(())
}

#[test]
fn script_setup_types_variables_functions_and_destructuring_are_symbols() -> Result<()> {
    let source = r#"<script setup lang='ts'>
interface Props { name: string }
type Mode = "edit" | "view";
enum Kind { Main }
const count = ref(0);
const reset = () => { count.value = 0; };
const { id: activeId, name = "guest", ...rest } = record;
let [first, , ...tail] = items;
</script>"#;
    let symbols = extract_symbols_best_effort("repo", "Setup.vue", source, SourceLanguage::Vue)?;
    for (name, kind) in [
        ("Props", "interface"),
        ("Mode", "type"),
        ("Kind", "enum"),
        ("count", "variable"),
        ("reset", "function"),
        ("activeId", "variable"),
        ("name", "variable"),
        ("rest", "variable"),
        ("first", "variable"),
        ("tail", "variable"),
    ] {
        assert_eq!(symbol(&symbols, name).kind, kind, "{name}");
    }
    assert!(!symbols.iter().any(|symbol| symbol.name == "id"));
    assert_eq!(
        (
            symbol(&symbols, "reset").range.start_line,
            symbol(&symbols, "reset").range.start_col
        ),
        position(source, "reset ="),
    );
    Ok(())
}

#[test]
fn both_script_blocks_form_an_ast_with_unique_ids_and_valid_parents() -> Result<()> {
    let source = r#"<script lang="ts">
export function normal(): number { return 1; }
</script>
<template><p>{{ normal() }}</p></template>
<script setup lang="ts">
function setupTask(): void {}
</script>"#;
    let symbols = extract_symbols_best_effort("repo", "Both.vue", source, SourceLanguage::Vue)?;
    let ast = extract_ast_nodes_best_effort("Both.vue", source, SourceLanguage::Vue)?;
    assert!(!ast.truncated);
    assert_eq!(ast.total_nodes, ast.nodes.len());
    assert_eq!(
        ast.nodes
            .iter()
            .filter(|node| node.parent_id.is_none())
            .count(),
        2
    );
    let ids: BTreeSet<_> = ast.nodes.iter().map(|node| node.id).collect();
    assert_eq!(ids.len(), ast.nodes.len());
    for node in &ast.nodes {
        if let Some(parent) = node.parent_id {
            assert!(ids.contains(&parent));
            assert!(parent < node.id);
        }
    }
    for name in ["normal", "setupTask"] {
        let expected = position(source, &format!("function {name}"));
        let definition = symbol(&symbols, name);
        assert_eq!(
            (definition.range.start_line, definition.range.start_col),
            expected
        );
        let ast_definition = ast
            .nodes
            .iter()
            .find(|node| node.kind == "function_declaration" && node.name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(
            (
                ast_definition.range.start_line,
                ast_definition.range.start_col
            ),
            expected
        );
    }
    assert!(!ast.nodes.iter().any(|node| node.kind == "element"));
    Ok(())
}

#[test]
fn comments_nested_scripts_and_styles_do_not_create_symbols() -> Result<()> {
    let source = r#"<!-- <script>function commentFake() {}</script> -->
<template><div><script>function nestedFake() {}</script></div></template>
<style>.x::after { content: "<script>function styleFake() {}</script>"; }</style>
<script>function real() {}</script>"#;
    let symbols = extract_symbols_best_effort("repo", "Filtered.vue", source, SourceLanguage::Vue)?;
    assert_eq!(symbols.len(), 1);
    assert_eq!(symbols[0].name, "real");
    let ast = extract_ast_nodes_best_effort("Filtered.vue", source, SourceLanguage::Vue)?;
    assert!(!ast.nodes.iter().any(|node| node
        .name
        .as_deref()
        .is_some_and(|name| name.ends_with("Fake"))));
    Ok(())
}

#[test]
fn template_only_is_empty_and_unsupported_or_external_scripts_fail_explicitly() -> Result<()> {
    let source = "<template><p>hello</p></template><style>p { color: red; }</style>";
    assert!(
        extract_symbols_best_effort("repo", "Template.vue", source, SourceLanguage::Vue)?
            .is_empty()
    );
    assert!(
        extract_ast_nodes_best_effort("Template.vue", source, SourceLanguage::Vue)?
            .nodes
            .is_empty()
    );
    for source in [
        "<script lang='coffee'>square = (x) -> x * x</script>",
        "<script src='./external.ts'></script>",
        "<script type='application/json'>{\"name\":\"data\"}</script>",
        "<script>function unfinished() {}",
    ] {
        assert!(
            extract_symbols_best_effort("repo", "Unsupported.vue", source, SourceLanguage::Vue)
                .is_err(),
            "{source}"
        );
        assert!(
            extract_ast_nodes_best_effort("Unsupported.vue", source, SourceLanguage::Vue).is_err(),
            "{source}"
        );
    }
    Ok(())
}

#[test]
fn ast_storage_limit_is_shared_across_script_blocks() -> Result<()> {
    let body: String = (0..5_000)
        .map(|id| format!("let value{id} = {id};\n"))
        .collect();
    let source = format!("<script>{body}</script>\n<script setup>{body}</script>");
    let ast = extract_ast_nodes_best_effort("Large.vue", &source, SourceLanguage::Vue)?;
    assert!(ast.truncated);
    assert_eq!(ast.nodes.len(), 50_000);
    assert!(ast.total_nodes > ast.nodes.len());
    let ids: BTreeSet<_> = ast.nodes.iter().map(|node| node.id).collect();
    assert_eq!(ids.len(), ast.nodes.len());
    for node in &ast.nodes {
        assert!(node.parent_id.is_none_or(|parent| ids.contains(&parent)));
    }
    Ok(())
}

#[tokio::test]
async fn indexer_persists_vue_symbols_ast_and_incremental_updates() -> Result<()> {
    let repo = tempfile::TempDir::new()?;
    let state = tempfile::TempDir::new()?;
    let path = repo.path().join("Component.vue");
    std::fs::write(&path, "<template>hello</template>\n<script setup lang='ts'>\nconst count = 0;\nfunction greet() {}\n</script>\n")?;
    let config = IndexConfig::with_overrides(
        repo.path(),
        Some(state.path().to_path_buf()),
        Vec::new(),
        Vec::new(),
        true,
    )?;
    let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
    indexer.reindex_all().await?;
    let symbols = indexer
        .read_symbols("Component.vue")?
        .expect("stored symbols");
    assert_eq!(serde_json::to_value(&symbols)?["outcome"]["status"], "ok");
    assert_eq!(symbol(&symbols.symbols, "count").kind, "variable");
    assert_eq!(symbol(&symbols.symbols, "greet").kind, "function");
    let ast = indexer
        .read_ast("Component.vue", 1_000)?
        .expect("stored AST");
    assert_eq!(ast.language.as_deref(), Some("vue"));
    assert_eq!(serde_json::to_value(&ast)?["outcome"]["status"], "ok");
    assert!(!ast.nodes.is_empty());
    std::fs::write(
        &path,
        "<script setup lang='ts'>function updated() {}</script>",
    )?;
    indexer.ingest_file(path).await?;
    let symbols = indexer
        .read_symbols("Component.vue")?
        .expect("updated symbols");
    assert_eq!(symbol(&symbols.symbols, "updated").kind, "function");
    assert!(!symbols.symbols.iter().any(|symbol| symbol.name == "greet"));
    let ast = indexer
        .read_ast("Component.vue", 1_000)?
        .expect("updated AST");
    assert!(ast
        .nodes
        .iter()
        .any(|node| node.name.as_deref() == Some("updated")));
    Ok(())
}

#[test]
fn interpolation_markup_does_not_hide_scripts_or_modify_script_strings() -> Result<()> {
    let source = r#"<template><p>{{ "<script>" }}</p></template>
<script setup>const real = 1; function run() { return "{{"; }</script>"#;
    let symbols =
        extract_symbols_best_effort("repo", "Interpolation.vue", source, SourceLanguage::Vue)?;
    assert_eq!(symbol(&symbols, "real").kind, "variable");
    assert_eq!(symbol(&symbols, "run").kind, "function");
    let ast = extract_ast_nodes_best_effort("Interpolation.vue", source, SourceLanguage::Vue)?;
    assert!(ast
        .nodes
        .iter()
        .any(|node| node.name.as_deref() == Some("run")));
    Ok(())
}

#[test]
fn language_aliases_and_attribute_spacing_are_supported() -> Result<()> {
    for (attribute, typed) in [
        ("lang='js'", false),
        ("lang='javascript'", false),
        ("lang=ts", true),
        ("lang = \"ts\"", true),
        ("lang='typescript'", true),
    ] {
        let body = if typed {
            "interface Props {}"
        } else {
            "function run() {}"
        };
        let source = format!("<script {attribute}>{body}</script>");
        let symbols =
            extract_symbols_best_effort("repo", "Language.vue", &source, SourceLanguage::Vue)?;
        assert_eq!(
            symbol(&symbols, if typed { "Props" } else { "run" }).kind,
            if typed { "interface" } else { "function" },
            "{attribute}"
        );
    }
    Ok(())
}
