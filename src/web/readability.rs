use once_cell::sync::Lazy;
use readability::extractor::extract;
use regex::Regex;
use url::Url;

static READABILITY_STRIP_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)<(svg|math|noscript|template)[^>]*>.*?</\\1>")
        .expect("valid readability strip regex")
});

pub fn extract_readable_text(html: &str, base_url: &Url) -> Option<String> {
    let cleaned = READABILITY_STRIP_RE.replace_all(html, " ");
    let mut cursor = std::io::Cursor::new(cleaned.as_bytes());
    let article = extract(&mut cursor, base_url).ok()?;
    let text = article.text;
    let text = text
        .lines()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

// Prefer visible browser text only when article extraction is too sparse.
// innerText excludes hidden/script content and is already bounded by Chromium capture limits.
pub fn extract_rendered_text(
    html: &str,
    base_url: &Url,
    inner_text: Option<&str>,
) -> Option<String> {
    let extracted = extract_readable_text(html, base_url);
    let extracted_len = extracted
        .as_deref()
        .map(|text| text.chars().count())
        .unwrap_or(0);
    if extracted_len < 400 {
        if let Some(rendered) = inner_text.map(str::trim).filter(|text| !text.is_empty()) {
            if rendered.chars().count() > extracted_len {
                return Some(rendered.to_string());
            }
        }
    }
    extracted
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn javascript_documentation_uses_visible_text_when_extraction_is_sparse() {
        let url = Url::parse("https://example.com/guide").unwrap();
        let html = format!(
            "<html><script>{}</script><script></script><div id=app></div></html>",
            "x".repeat(6000)
        );
        let rendered = "Vue guide introduction. Rendered documentation content. ".repeat(20);
        let selected = extract_rendered_text(&html, &url, Some(&rendered)).expect("rendered text");
        assert!(selected.contains("Rendered documentation"));
        assert!(!selected.contains(&"x".repeat(100)));
        assert!(extract_rendered_text(&html, &url, None).is_none());
    }

    #[test]
    fn complete_article_is_preserved_instead_of_navigation_text() {
        let url = Url::parse("https://example.com/article").unwrap();
        let article =
            "Canonical article explaining the application and its important behavior. ".repeat(60);
        let html = format!(
            "<html><body><article><h1>Article</h1><p>{article}</p></article></body></html>"
        );
        let rendered = format!("Navigation menus. {article} Footer navigation.");
        let selected = extract_rendered_text(&html, &url, Some(&rendered)).expect("article text");
        assert!(selected.contains("Canonical article"));
        assert!(!selected.contains("Navigation menus"));
    }
}
