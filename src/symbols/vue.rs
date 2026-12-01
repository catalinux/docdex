use super::{AstExtractionResult, SourceLanguage, SymbolItem, SymbolRange};
use anyhow::{anyhow, Context, Result};
use tree_sitter::{Node, Parser, Point, Tree};

pub(super) const VERSION: &str = "1";

struct ScriptBlock<'a> {
    content: &'a str,
    origin: Point,
    language: SourceLanguage,
}

fn script_blocks(content: &str) -> Result<Vec<ScriptBlock<'_>>> {
    // The pinned Vue grammar understands interpolations and uses runtime ABI 14.
    let vue = tree_sitter_vue::language();
    let mut parser = Parser::new();
    parser
        .set_language(&vue)
        .context("initialize Vue block parser")?;
    let tree = parser.parse(content, None).context("parse Vue blocks")?;
    let root = tree.root_node();
    let mut cursor = root.walk();
    let mut blocks = Vec::new();
    for element in root.named_children(&mut cursor) {
        if element.is_error() {
            return Err(anyhow!("cannot delimit malformed top-level Vue blocks"));
        }
        if element.kind() != "script_element" {
            continue;
        }
        let mut children = element.walk();
        let start = element
            .named_children(&mut children)
            .find(|child| child.kind() == "start_tag")
            .context("Vue script start tag missing")?;
        let mut children = element.walk();
        let end = element
            .named_children(&mut children)
            .find(|child| child.kind() == "end_tag")
            .context("Vue script end tag missing")?;
        if start.has_error() || end.has_error() || end.is_missing() {
            return Err(anyhow!("cannot delimit malformed Vue script"));
        }
        let mut lang = String::new();
        let mut script_type = String::new();
        let mut attributes = start.walk();
        for attribute in start.named_children(&mut attributes) {
            if attribute.kind() == "script_lang" {
                let text = super::node_text(content, attribute).context("read Vue script lang")?;
                lang = text
                    .split_once('=')
                    .context("Vue script lang value missing")?
                    .1
                    .trim()
                    .trim_matches(&['\'', '"'][..])
                    .to_ascii_lowercase();
                continue;
            }
            if attribute.kind() != "attribute" {
                continue;
            }
            let name = attribute
                .named_child(0)
                .context("Vue attribute name missing")?;
            let name = super::node_text(content, name).context("read Vue attribute name")?;
            let value = attribute
                .named_child(1)
                .and_then(|node| super::node_text(content, node))
                .unwrap_or("")
                .trim_matches(&['\'', '"'][..])
                .to_ascii_lowercase();
            match name.to_ascii_lowercase().as_str() {
                "src" => return Err(anyhow!("external Vue script src is not supported")),
                "lang" => lang = value,
                "type" => script_type = value,
                _ => {}
            }
        }
        if !matches!(
            script_type.as_str(),
            "" | "module"
                | "text/javascript"
                | "application/javascript"
                | "text/ecmascript"
                | "application/ecmascript"
        ) {
            return Err(anyhow!("unsupported Vue script type: {script_type}"));
        }
        let language = match lang.as_str() {
            "" | "js" | "javascript" => SourceLanguage::JavaScript,
            "ts" | "typescript" => SourceLanguage::TypeScript,
            _ => return Err(anyhow!("unsupported Vue script lang: {lang}")),
        };
        let body = content
            .get(start.end_byte()..end.start_byte())
            .context("invalid Vue script source range")?;
        blocks.push(ScriptBlock {
            content: body,
            origin: start.end_position(),
            language,
        });
    }
    Ok(blocks)
}

fn parse_script(block: &ScriptBlock<'_>) -> Result<Tree> {
    let language = super::tree_sitter_language(block.language, "component.vue")
        .context("Vue script grammar unavailable")?;
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .context("initialize Vue script parser")?;
    parser
        .parse(block.content, None)
        .context("parse Vue script")
}

fn translate_range(range: &mut SymbolRange, origin: Point) {
    // Tree-sitter columns count UTF-8 bytes; only a script's first line needs a column offset.
    if range.start_line == 1 {
        range.start_col += origin.column as u32;
    }
    if range.end_line == 1 {
        range.end_col += origin.column as u32;
    }
    range.start_line += origin.row as u32;
    range.end_line += origin.row as u32;
}

pub(super) fn extract_symbols(
    repo_id: &str,
    rel_path: &str,
    content: &str,
) -> Result<Vec<SymbolItem>> {
    let mut symbols = Vec::new();
    for block in script_blocks(content)? {
        let tree = parse_script(&block)?;
        let mut local = Vec::new();
        super::collect_tree_sitter_symbols(
            &mut local,
            repo_id,
            rel_path,
            block.content,
            block.language,
            tree.root_node(),
        );
        collect_bindings(
            &mut local,
            repo_id,
            rel_path,
            block.content,
            tree.root_node(),
        );
        for symbol in &mut local {
            translate_range(&mut symbol.range, block.origin);
            symbol.symbol_id =
                super::make_symbol_id(repo_id, rel_path, &symbol.range, &symbol.kind, &symbol.name);
        }
        symbols.extend(local);
    }
    Ok(symbols)
}

fn collect_bindings(
    symbols: &mut Vec<SymbolItem>,
    repo_id: &str,
    rel_path: &str,
    content: &str,
    root: Node<'_>,
) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind() == "variable_declarator" {
            if let Some(pattern) = node.child_by_field_name("name") {
                let function = node.child_by_field_name("value").is_some_and(|value| {
                    matches!(
                        value.kind(),
                        "arrow_function" | "function_expression" | "generator_function"
                    )
                }) && pattern.kind() == "identifier";
                let mut patterns = vec![pattern];
                while let Some(binding) = patterns.pop() {
                    match binding.kind() {
                        "identifier" | "shorthand_property_identifier_pattern" => {
                            if let Some(name) = super::node_text(content, binding) {
                                let range_node = if function { node } else { binding };
                                let (start_line, start_col, end_line, end_col) =
                                    super::node_range(range_node);
                                let signature = if function {
                                    super::signature_from_node(content, node, &['{'])
                                } else {
                                    None
                                };
                                symbols.push(super::make_symbol(
                                    repo_id,
                                    rel_path,
                                    name.to_string(),
                                    if function { "function" } else { "variable" },
                                    start_line,
                                    start_col,
                                    end_line,
                                    end_col,
                                    signature,
                                ));
                            }
                        }
                        "pair_pattern" => {
                            if let Some(value) = binding.child_by_field_name("value") {
                                patterns.push(value);
                            }
                        }
                        "assignment_pattern" | "object_assignment_pattern" => {
                            if let Some(left) = binding.child_by_field_name("left") {
                                patterns.push(left);
                            }
                        }
                        "object_pattern" | "array_pattern" | "rest_pattern" => {
                            let mut cursor = binding.walk();
                            patterns.extend(binding.named_children(&mut cursor));
                        }
                        _ => {}
                    }
                }
            }
        }
        let mut cursor = node.walk();
        stack.extend(node.named_children(&mut cursor));
    }
}

pub(super) fn extract_ast(content: &str) -> Result<AstExtractionResult> {
    let mut nodes = Vec::new();
    let mut next_id = 0;
    let mut total_nodes = 0;
    let mut truncated = false;
    for block in script_blocks(content)? {
        let tree = parse_script(&block)?;
        let first = nodes.len();
        // Keep one ID sequence and one storage limit across both script blocks.
        super::collect_ast_nodes(
            &mut nodes,
            block.content,
            tree.root_node(),
            None,
            None,
            &mut next_id,
            &mut total_nodes,
            &mut truncated,
        );
        for node in &mut nodes[first..] {
            translate_range(&mut node.range, block.origin);
        }
    }
    Ok(AstExtractionResult {
        nodes,
        total_nodes,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_range_offsets_columns_only_on_the_first_script_line() {
        let mut first = SymbolRange {
            start_line: 1,
            start_col: 2,
            end_line: 1,
            end_col: 8,
        };
        let origin = Point { row: 3, column: 17 };
        translate_range(&mut first, origin);
        assert_eq!(
            (
                first.start_line,
                first.start_col,
                first.end_line,
                first.end_col
            ),
            (4, 19, 4, 25)
        );
        let mut later = SymbolRange {
            start_line: 2,
            start_col: 3,
            end_line: 4,
            end_col: 5,
        };
        translate_range(&mut later, origin);
        assert_eq!(
            (
                later.start_line,
                later.start_col,
                later.end_line,
                later.end_col
            ),
            (5, 3, 7, 5)
        );
    }
}
