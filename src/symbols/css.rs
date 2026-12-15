use super::{make_symbol, node_range, node_text, normalize_node_name_text, SymbolItem};
use std::borrow::Cow;
use tree_sitter::Node;

/// The grammar's colon lookahead mistakes braces in strings/comments for nested
/// rule blocks. Hide those braces while retaining every byte offset and parsing
/// all actual CSS syntax. Node ranges and names still use the original source.
pub(super) fn parse_source(content: &str) -> Cow<'_, str> {
    let bytes = content.as_bytes();
    let mut masked = None;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"/*") {
            i += 2;
            while i < bytes.len() && !bytes[i..].starts_with(b"*/") {
                mask_brace(bytes, &mut masked, i);
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else if matches!(bytes[i], b'\'' | b'"') {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                mask_brace(bytes, &mut masked, i);
                match bytes[i] {
                    b'\\' => {
                        if i + 1 < bytes.len() {
                            mask_brace(bytes, &mut masked, i + 1);
                        }
                        i += 1;
                        if bytes.get(i) == Some(&b'\r') && bytes.get(i + 1) == Some(&b'\n') {
                            i += 1;
                        }
                    }
                    byte if byte == quote => {
                        i += 1;
                        break;
                    }
                    b'\n' | b'\r' => break,
                    _ => {}
                }
                i += 1;
            }
        } else if bytes[i] == b'\\' {
            i += 2;
        } else {
            i += 1;
        }
    }
    masked.map_or(Cow::Borrowed(content), |bytes| {
        // Only ASCII brace bytes were replaced with ASCII 'x'.
        Cow::Owned(String::from_utf8(bytes).expect("CSS masking preserves UTF-8"))
    })
}

fn mask_brace(source: &[u8], masked: &mut Option<Vec<u8>>, index: usize) {
    if matches!(source[index], b'{' | b'}') {
        masked.get_or_insert_with(|| source.to_vec())[index] = b'x';
    }
}

/// Extract definitions from parsed CSS, keeping selector lists separate without
/// splitting commas inside attribute values or pseudo-class arguments.
pub(super) fn symbol_from_node(
    repo_id: &str,
    rel_path: &str,
    content: &str,
    node: Node,
) -> Option<SymbolItem> {
    if !node.is_named() || node.is_extra() || node.is_error() || node.is_missing() {
        return None;
    }
    let (name, kind) = if node
        .parent()
        .is_some_and(|parent| parent.kind() == "selectors")
    {
        // Recovery can interpret string contents as a malformed nested selector.
        // Keep intact selectors even when a surrounding rule has an error.
        if node.has_error() {
            return None;
        }
        (node_text(content, node)?.trim(), "selector")
    } else {
        match node.kind() {
            "declaration" => {
                let property = child_of_kind(node, "property_name")?;
                let name = node_text(content, property)?;
                if !name.starts_with("--") {
                    return None;
                }
                (name, "variable")
            }
            "keyframes_statement" => {
                let name = child_of_kind(node, "keyframes_name")?;
                (node_text(content, name)?, "keyframes")
            }
            _ => return None,
        }
    };
    if name.is_empty() {
        return None;
    }
    let (start_line, start_col, end_line, end_col) = node_range(node);
    Some(make_symbol(
        repo_id,
        rel_path,
        name.to_string(),
        kind,
        start_line,
        start_col,
        end_line,
        end_col,
        None,
    ))
}

fn child_of_kind<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    let result = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == kind);
    result
}

pub(super) fn node_name(content: &str, node: Node) -> Option<String> {
    let name = match node.kind() {
        "rule_set" => child_of_kind(node, "selectors")?,
        "declaration" => child_of_kind(node, "property_name")?,
        "keyframes_statement" => child_of_kind(node, "keyframes_name")?,
        "class_name" | "id_name" | "tag_name" | "property_name" | "keyframes_name" => node,
        _ if node.is_named()
            && !node.is_extra()
            && !node.has_error()
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == "selectors") =>
        {
            node
        }
        _ => return None,
    };
    normalize_node_name_text(content, name)
}
