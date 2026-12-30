use super::{AstExtractionResult, SourceLanguage, SourceLines, SymbolItem, SymbolRange};
use anyhow::{anyhow, Context, Result};
use tree_sitter::{Language, Node, Parser, Point, Tree};

pub(super) const VERSION: &str = "1";

pub(crate) struct ScriptBlock<'a> {
    pub(crate) content: &'a str,
    tag: &'a str,
    origin: Point,
    pub(crate) offset: usize,
    pub(crate) language: SourceLanguage,
    pub(crate) src: Option<(&'a str, std::ops::Range<usize>)>,
}

// Vue ends an interpolation at the first closing delimiter. Hide its template text
// from the HTML block parser, preserving every byte offset and line ending.
// Script/style raw text and quoted attributes must never be treated as interpolations.
fn mask_template_interpolations(content: &str) -> Vec<u8> {
    let source = content.as_bytes();
    let mut masked = source.to_vec();
    let mut index = 0;
    while index < source.len() {
        if source[index..].starts_with(b"<!--") {
            index = source[index + 4..]
                .windows(3)
                .position(|window| window == b"-->")
                .map_or(source.len(), |offset| index + 4 + offset + 3);
        } else if source[index] == b'<' {
            let start = index;
            let mut quote = None;
            index += 1;
            while index < source.len() {
                let byte = source[index];
                index += 1;
                if let Some(delimiter) = quote {
                    if byte == delimiter {
                        quote = None;
                    }
                } else if matches!(byte, b'\'' | b'"') {
                    quote = Some(byte);
                } else if byte == b'>' {
                    break;
                }
            }
            let name_end = source[start + 1..index]
                .iter()
                .position(|byte| !byte.is_ascii_alphanumeric())
                .map_or(index, |offset| start + 1 + offset);
            let name = &source[start + 1..name_end];
            if (name.eq_ignore_ascii_case(b"script") || name.eq_ignore_ascii_case(b"style"))
                && !source[start..index].ends_with(b"/>")
            {
                let closing = if name.eq_ignore_ascii_case(b"script") {
                    b"</script".as_slice()
                } else {
                    b"</style".as_slice()
                };
                // Match the raw-text closing rule used by the HTML grammar.
                index = source[index..]
                    .windows(closing.len())
                    .position(|window| window.eq_ignore_ascii_case(closing))
                    .map_or(source.len(), |offset| index + offset);
            }
        } else if source[index..].starts_with(b"{{") {
            if let Some(offset) = source[index + 2..]
                .windows(2)
                .position(|window| window == b"}}")
            {
                let end = index + 2 + offset + 2;
                for byte in &mut masked[index..end] {
                    if !matches!(*byte, b'\r' | b'\n') {
                        *byte = b' ';
                    }
                }
                index = end;
            } else {
                // Leave malformed input visible without rescanning the remaining text.
                break;
            }
        } else {
            index += 1;
        }
    }
    masked
}

fn parse_component(content: &str) -> Result<Tree> {
    // The pinned HTML grammar exports a static TSLanguage with runtime ABI 14.
    let html = unsafe { Language::from_raw(tree_sitter_html::LANGUAGE.into_raw()().cast()) };
    let masked = mask_template_interpolations(content);
    let mut parser = Parser::new();
    parser
        .set_language(&html)
        .context("initialize Vue block parser")?;
    parser.parse(&masked, None).context("parse Vue blocks")
}

pub(crate) fn template_class_at(
    content: &str,
    line: u32,
    column: u32,
) -> Result<Option<(&str, SymbolRange)>> {
    let lines = SourceLines::new(content);
    let Some(&line_start) = line
        .checked_sub(1)
        .and_then(|row| lines.0.get(row as usize))
    else {
        return Ok(None);
    };
    let Some(offset) = column.checked_sub(1).map(|col| line_start + col as usize) else {
        return Ok(None);
    };
    if offset >= content.len() || lines.position(offset).0 != line {
        return Ok(None);
    }
    let tree = parse_component(content)?;
    let root = tree.root_node();
    let mut cursor = root.walk();
    let template = root.named_children(&mut cursor).find(|node| {
        node.kind() == "element"
            && node
                .named_child(0)
                .and_then(|tag| tag.named_child(0))
                .and_then(|name| super::node_text(content, name))
                == Some("template")
    });
    let Some(template) = template else {
        return Ok(None);
    };
    let Some(mut node) = template.named_descendant_for_byte_range(offset, offset + 1) else {
        return Ok(None);
    };
    while node != template && node.kind() != "attribute" {
        let Some(parent) = node.parent() else {
            return Ok(None);
        };
        node = parent;
    }
    if node.kind() != "attribute"
        || node.parent().and_then(|tag| tag.parent()) == Some(template)
        || node
            .named_child(0)
            .and_then(|name| super::node_text(content, name))
            != Some("class")
    {
        return Ok(None);
    }
    let Some(value) = node.named_child(1) else {
        return Ok(None);
    };
    let value = if value.kind() == "quoted_attribute_value" {
        let Some(inner) = value.named_child(0) else {
            return Ok(None);
        };
        inner
    } else {
        value
    };
    let Some(raw) = super::node_text(content, value) else {
        return Ok(None);
    };
    let mut start = value.start_byte();
    for token in raw.split_inclusive(|c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0c')) {
        let name = token.trim_end_matches(|c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0c'));
        let end = start + name.len();
        if (start..end).contains(&offset) && !name.contains('&') {
            return Ok(Some((name, lines.range(start, end))));
        }
        start += token.len();
    }
    Ok(None)
}

fn script_blocks(content: &str) -> Result<Vec<ScriptBlock<'_>>> {
    component_blocks(content, false)
}

pub(crate) fn component_blocks(content: &str, dependencies: bool) -> Result<Vec<ScriptBlock<'_>>> {
    let tree = parse_component(content)?;
    let root = tree.root_node();
    let mut cursor = root.walk();
    let mut blocks = Vec::new();
    for element in root.named_children(&mut cursor) {
        if element.is_error() {
            return Err(anyhow!("cannot delimit malformed top-level Vue blocks"));
        }
        let style = element.kind() == "style_element";
        if element.kind() != "script_element" && !(dependencies && style) {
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
        let mut src = None;
        let mut attributes = start.walk();
        for attribute in start.named_children(&mut attributes) {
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
                .trim_matches(&['\'', '"'][..]);
            match name.to_ascii_lowercase().as_str() {
                "src" if dependencies => src = Some((value, attribute.byte_range())),
                "src" => return Err(anyhow!("external Vue script src is not supported")),
                "lang" => lang = value.to_ascii_lowercase(),
                "type" if !style => script_type = value.to_ascii_lowercase(),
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
            _ if style && (src.is_some() || lang == "scss") => SourceLanguage::Scss,
            _ if style => continue,
            "" | "js" | "javascript" => SourceLanguage::JavaScript,
            "ts" | "typescript" => SourceLanguage::TypeScript,
            _ => return Err(anyhow!("unsupported Vue script lang: {lang}")),
        };
        let body = content
            .get(start.end_byte()..end.start_byte())
            .context("invalid Vue script source range")?;
        blocks.push(ScriptBlock {
            src,
            offset: start.end_byte(),
            content: body,
            tag: super::node_text(content, start).context("read Vue script tag")?,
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

// Signatures without bodies are not public function symbols. Still exclude
// their implementation from automatic rename tracking.
fn overload_names<'a>(source: &'a str, root: Node<'_>) -> std::collections::BTreeSet<&'a str> {
    let mut cursor = root.walk();
    root.named_children(&mut cursor)
        .filter_map(|node| {
            let declaration = node.child_by_field_name("declaration").unwrap_or(node);
            if declaration.kind() != "function_signature" {
                return None;
            }
            super::node_text(source, declaration.child_by_field_name("name")?)
        })
        .collect()
}

pub(super) fn extract_symbols(
    repo_id: &str,
    rel_path: &str,
    content: &str,
    contexts: &mut super::LineageContexts,
) -> Result<Vec<SymbolItem>> {
    let mut symbols = Vec::new();
    for block in script_blocks(content)? {
        let tree = parse_script(&block)?;
        let mut local = Vec::new();
        let mut local_contexts = super::LineageContexts::new();
        let overloaded = overload_names(block.content, tree.root_node());
        super::collect_tree_sitter_symbols(
            &mut local,
            repo_id,
            rel_path,
            block.content,
            block.language,
            tree.root_node(),
            |symbol, node| {
                if overloaded.contains(symbol.name.as_str()) {
                    return;
                }
                if let Some(context) =
                    super::lineage::vue_context(block.content, block.tag, symbol, node)
                {
                    local_contexts.insert(symbol.symbol_id.clone(), context);
                }
            },
        );
        collect_bindings(
            &mut local,
            repo_id,
            rel_path,
            block.content,
            tree.root_node(),
        );
        for symbol in &mut local {
            let context = local_contexts.remove(&symbol.symbol_id);
            translate_range(&mut symbol.range, block.origin);
            symbol.symbol_id =
                super::make_symbol_id(repo_id, rel_path, &symbol.range, &symbol.kind, &symbol.name);
            if let Some(context) = context {
                contexts.insert(symbol.symbol_id.clone(), context);
            }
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
            block.language,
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
    fn interpolation_mask_preserves_raw_text_attributes_comments_and_byte_positions() {
        let source = "<!-- {{ comment }} -->\r\n<script>const raw = \"{{\";</script>\r\n<style>.x { content: \"{{\"; }</style>\r\n<template data-text=\"{{ attribute }}\">{{ \"<script>😀\"\r\n }}</template>";
        let masked = mask_template_interpolations(source);
        let start = source.find("{{ \"<script>").unwrap();
        let end = start + source[start..].find("}}").unwrap() + 2;
        assert_eq!(masked.len(), source.len());
        assert_eq!(&masked[..start], &source.as_bytes()[..start]);
        assert_eq!(&masked[end..], &source.as_bytes()[end..]);
        for (original, actual) in source.as_bytes()[start..end]
            .iter()
            .zip(&masked[start..end])
        {
            assert_eq!(
                *actual,
                if matches!(*original, b'\r' | b'\n') {
                    *original
                } else {
                    b' '
                }
            );
        }
    }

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
