use super::{make_symbol_id, SourceLines, SymbolItem, SCSS_CLASS_SELECTOR};
use once_cell::sync::Lazy;
use regex::Regex;
use tree_sitter::Node;

pub(super) fn node_name(content: &str, node: Node) -> Option<String> {
    let child_kind = match node.kind() {
        "rule_set" => Some("selectors"),
        "declaration" => Some("property_name"),
        "keyframes_statement" => Some("keyframes_name"),
        "include_statement" => Some("identifier"),
        _ => None,
    };
    if let Some(kind) = child_kind {
        let mut cursor = node.walk();
        let child = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == kind);
        return child.and_then(|child| super::normalize_node_name_text(content, child));
    }
    if matches!(
        node.kind(),
        "variable" | "class_name" | "id_name" | "tag_name" | "property_name" | "keyframes_name"
    ) {
        return super::normalize_node_name_text(content, node);
    }
    super::node_name_value(content, node)
}

// Keep strings, comments and escapes opaque. Class names are literal CSS identifiers.
static TOKENS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?xs)
        (?P<comment> /\* .*? (?: \*/ | \z ) | // [^\r\n]* )
        | "(?: \\. | [^"\\] )*" | '(?: \\. | [^'\\] )*'
        | (?i:url) \( (?: \\. | [^\\)] )* \)
        | \\ [[:xdigit:]]{1,6} [\x20\t\r\n\x0c]? | \\ .
        | (?P<class> \. (?: -- | -? [_\p{L}\u0080-\u{10ffff}] ) [-_\w\u0080-\u{10ffff}]* )
        | \#\{ | \s+ | .
        "#,
    )
    .expect("valid SCSS token pattern")
});

pub(super) fn extract(repo_id: &str, path: &str, source: &str) -> Vec<SymbolItem> {
    let lines = SourceLines::new(source);
    let mut symbols = Vec::new();
    let mut classes: Vec<(usize, &str)> = Vec::new();
    let mut start = None;
    let mut parentheses = 0usize;
    let mut brackets = 0usize;
    let mut interpolation = 0usize;
    let mut interpolated = false;
    for captures in TOKENS.captures_iter(source) {
        let token = captures.get(0).expect("whole token");
        let value = token.as_str();
        if captures.name("comment").is_some() || value.trim().is_empty() {
            continue;
        }
        let header_start = *start.get_or_insert(token.start());
        match value {
            "#{" => {
                interpolation += 1;
                interpolated = true;
            }
            "}" if interpolation > 0 => interpolation -= 1,
            _ if interpolation > 0 => {}
            "(" => parentheses += 1,
            ")" => parentheses = parentheses.saturating_sub(1),
            "[" => brackets += 1,
            "]" => brackets = brackets.saturating_sub(1),
            "{" | "}" | ";" if parentheses == 0 && brackets == 0 => {
                let selector = source[header_start..token.start()].trim_end();
                if value == "{"
                    && !interpolated
                    && !selector.starts_with(['@', '$'])
                    && !selector.ends_with(':')
                {
                    for (offset, class) in classes.drain(..) {
                        let name: &str = &class[1..];
                        let range = lines.range(offset, offset + class.len());
                        symbols.push(SymbolItem {
                            symbol_id: make_symbol_id(
                                repo_id,
                                path,
                                &range,
                                SCSS_CLASS_SELECTOR,
                                name,
                            ),
                            name: name.to_string(),
                            kind: SCSS_CLASS_SELECTOR.to_string(),
                            range,
                            signature: Some(selector.to_string()),
                        });
                    }
                }
                start = None;
                classes.clear();
                interpolated = false;
            }
            _ if brackets == 0 && captures.name("class").is_some() => {
                // Escaped names are outside the literal subset.
                if !source[token.end()..].starts_with('\\') {
                    classes.push((token.start(), value));
                }
            }
            _ => {}
        }
    }
    symbols
}
