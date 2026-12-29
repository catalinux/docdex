//! Last-resort evidence for empty focused pages. Probes only nominate files.
//! A verified source window must independently support the original request.
use super::*;

enum Probe<'a> {
    Literal(&'a str),
    Compound {
        parts: Vec<String>,
        descriptive: bool,
    },
    Usage {
        module: &'a str,
        name: &'a str,
        other: Vec<&'a str>,
    },
    Estimates(&'a str),
}

fn components(text: &str) -> impl Iterator<Item = &str> {
    focus::words(text).map(|(word, _)| word)
}

fn contains(text: &str, term: &str) -> bool {
    components(text).any(|w| w.eq_ignore_ascii_case(term))
}

impl<'a> Probe<'a> {
    fn parse(raw: &'a str, omitted: usize) -> Option<Self> {
        if raw.len() > 160
            || raw
                .split_ascii_whitespace()
                .any(|w| matches!(w, "AND" | "OR" | "NOT"))
            || !raw
                .bytes()
                .all(|c| c.is_ascii_alphabetic() || matches!(c, b' ' | b'_'))
        {
            return None;
        }
        let mut words = raw.split_ascii_whitespace();
        let first = words.next()?;
        if !raw.contains(' ') {
            if focus::identifier_hint("symbol", raw).is_none() {
                // A unique lexical hit may have lost its literal when the
                // excerpt was shortened to complete lines.
                return (omitted == 1
                    && raw.len() >= 4
                    && raw.bytes().all(|c| c.is_ascii_alphabetic()))
                .then_some(Self::Literal(raw));
            }
            if raw.contains("__") || raw.ends_with('_') {
                return None;
            }
            let mut parts = Vec::new();
            for part in components(raw) {
                let part = part.to_ascii_lowercase();
                if !matches!(
                    part.as_str(),
                    "and" | "the" | "for" | "every" | "with" | "is"
                ) && !parts.contains(&part)
                {
                    parts.push(part);
                }
            }
            let descriptive =
                parts.len() >= 5 && raw.split('_').any(|w| matches!(w, "and" | "is" | "with"));
            return (3..=8)
                .contains(&parts.len())
                .then_some(Self::Compound { parts, descriptive });
        }
        if omitted == 0 || first.len() < 3 {
            return None;
        }
        let rest: Vec<_> = words.collect();
        // A module and a type plus independently named fields can identify
        // a use site, even when the declaration is in another file.
        if let Some(&name) = rest
            .iter()
            .find(|w| !w.contains('_') && focus::identifier_hint("symbol", w).is_some())
        {
            let other: Vec<_> = rest
                .iter()
                .copied()
                .filter(|w| w.len() >= 5 && w.contains('_'))
                .collect();
            return (!other.is_empty()).then_some(Self::Usage {
                module: first,
                name,
                other,
            });
        }
        // Tasks are often tabulated in a backlog under a project directory.
        (rest.iter().any(|w| matches!(*w, "tasks" | "task"))
            && rest.iter().any(|w| {
                matches!(
                    *w,
                    "effort" | "difficulty" | "estimates" | "estimation" | "complexity"
                )
            }))
        .then_some(Self::Estimates(first))
    }

    fn query(&self) -> String {
        match self {
            Self::Literal(word) => word.to_ascii_lowercase(),
            Self::Compound { parts, .. } => parts.join(" "),
            Self::Usage { name, .. } => name.to_ascii_lowercase(),
            Self::Estimates(_) => "backlog task".to_owned(),
        }
    }

    // Return a contiguous window of whole source lines and the fraction
    // of the probe terms supported by the path and excerpt.
    fn anchor(&self, path: &str, body: &str) -> Option<(usize, usize, f32)> {
        match self {
            Self::Literal(term) => body
                .lines()
                .position(|line| contains(line, term))
                .map(|n| (n, n, 1.0)),
            Self::Estimates(scope) => {
                if !path.ends_with(".md")
                    || !contains(path, scope)
                    || !contains(path, "backlog")
                    || !contains(body, "task")
                {
                    return None;
                }
                estimate_table(body)
            }
            Self::Usage {
                module,
                name,
                other,
            } => {
                if !contains(path, module) || !body.contains(name) {
                    return None;
                }
                window(
                    path,
                    body,
                    |line| {
                        let mut mask = 0;
                        for word in line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                            if word == *name {
                                mask |= 1;
                            }
                            if other.contains(&word) {
                                mask |= 2;
                            }
                        }
                        mask
                    },
                    |mask| (mask == 3).then_some(1.0),
                )
            }
            Self::Compound { parts, descriptive } => {
                let mask = |text: &str| {
                    components(text).fold(0u16, |m, w| {
                        parts
                            .iter()
                            .position(|p| p.eq_ignore_ascii_case(w))
                            .map_or(m, |i| m | (1 << i))
                    })
                };
                let path_mask = mask(path.rsplit_once('.').map_or(path, |(stem, _)| stem));
                let all = (1 << parts.len()) - 1;
                // A prose summary of a test can repeat its entire predicate.
                // Partial names need evidence in executable lines.
                let evidence = |line: &str| {
                    if *descriptive
                        && (focus::declaration_words(line).is_some()
                            || ["//", "#", "/*", "*"]
                                .iter()
                                .any(|prefix| line.trim_start().starts_with(prefix)))
                    {
                        0
                    } else {
                        mask(line)
                    }
                };
                window(path, body, evidence, |seen| {
                    let supported = seen | path_mask;
                    let coverage = supported.count_ones() as f32 / parts.len() as f32;
                    let endpoints = 1 | (1 << (parts.len() - 1));
                    (seen.count_ones() >= 2
                        && seen & !path_mask != 0
                        && (supported == all
                            || *descriptive
                                && seen & endpoints == endpoints
                                && seen.count_ones() >= 3
                                && coverage >= 0.6))
                        .then_some(coverage)
                })
            }
        }
    }
}

fn estimate_table(body: &str) -> Option<(usize, usize, f32)> {
    let mut lines = body.lines().enumerate();
    while let Some((header, line)) = lines.next() {
        if !line.starts_with('|') || !contains(line, "id") {
            continue;
        }
        let mut next = lines.clone();
        let (_, separator) = next.next()?;
        let (end, row) = next.next()?;
        if !separator.starts_with('|') || !row.starts_with('|') {
            continue;
        }
        // A range in a version, port or dependency column is not an estimate.
        let cells = line
            .split('|')
            .zip(separator.split('|'))
            .zip(row.split('|'));
        let mut id = false;
        let mut estimate = false;
        for ((label, rule), value) in cells {
            if !rule.contains("---") {
                continue;
            }
            if label.trim().eq_ignore_ascii_case("id") && !value.trim().is_empty() {
                id = true;
            }
            if let Some((lo, hi)) = value.trim().split_once('-') {
                estimate |= matches!((lo.parse::<u32>(), hi.parse::<u32>()), (Ok(a), Ok(b)) if a < b)
                    && [
                        "days", "hours", "points", "effort", "estimate", "zile", "ore", "estimare",
                    ]
                    .iter()
                    .any(|term| contains(label, term));
            }
        }
        if id && estimate {
            return Some((header, end, 1.0));
        }
    }
    None
}

// Keep line numbers and byte offsets intact. The original source supplies
// the excerpt, while only non-comment tokens can supply Rust evidence.
fn rust_without_comments(body: &str) -> Option<String> {
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&tree_sitter_rust::language()).ok()?;
    let tree = parser.parse(body, None)?;
    let mut cursor = tree.walk();
    let mut bytes = body.as_bytes().to_vec();
    loop {
        let node = cursor.node();
        if matches!(node.kind(), "line_comment" | "block_comment") {
            for byte in &mut bytes[node.byte_range()] {
                if !matches!(*byte, b'\n' | b'\r') {
                    *byte = b' ';
                }
            }
        } else if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return String::from_utf8(bytes).ok();
            }
        }
    }
}

fn window(
    path: &str,
    body: &str,
    mask: impl Fn(&str) -> u16,
    accept: impl Fn(u16) -> Option<f32>,
) -> Option<(usize, usize, f32)> {
    let candidate = scan_window(body, &mask, &accept)?;
    // Avoid parsing every document nominated by the lexical probe.
    if path.ends_with(".rs") && (body.contains("//") || body.contains("/*")) {
        return scan_window(&rust_without_comments(body)?, &mask, &accept);
    }
    Some(candidate)
}

fn scan_window(
    body: &str,
    mask: &impl Fn(&str) -> u16,
    accept: &impl Fn(u16) -> Option<f32>,
) -> Option<(usize, usize, f32)> {
    let mut recent = VecDeque::new();
    let mut size = 0;
    for (n, line) in body.lines().enumerate() {
        // Never join the end of one function with a neighbouring definition.
        if line.trim() == "}"
            || line
                .split_ascii_whitespace()
                .any(|w| matches!(w, "fn" | "def" | "function"))
        {
            recent.clear();
            size = 0;
        }
        let len = line.chars().count() + 1;
        size += len;
        recent.push_back((n, len, mask(line)));
        while size > MAX_SNIPPET_CHARS + 1 || recent.len() > 10 {
            size -= recent.pop_front()?.1;
        }
        let mut combined = 0;
        for &(start, _, bits) in recent.iter().rev() {
            combined |= bits;
            if let Some(coverage) = accept(combined) {
                return Some((start, n, coverage));
            }
        }
    }
    None
}

impl Indexer {
    pub(crate) fn recover_empty_page(&self, meta: &SearchQueryMeta) -> Option<Hit> {
        self.recover_with_mode(meta, generated::Mode::configured())
    }

    fn recover_with_mode(&self, meta: &SearchQueryMeta, mode: generated::Mode) -> Option<Hit> {
        if !matches!(meta.rewrite, QueryRewrite::None)
            || self.config.repo_encryption().is_enabled()
            || mode != generated::Mode::Focused
        {
            return None;
        }
        let probe = Probe::parse(
            &meta.raw,
            meta.omissions.get("relevance").copied().unwrap_or(0),
        )?;
        let generation = meta.generation.as_ref()?;
        if generation.partial || generation != &self.generation() {
            return None;
        }
        let searcher = self.reader.searcher();
        let (hits, _) = self
            .lexical_search(
                &searcher,
                &probe.query(),
                16,
                generated::Mode::On,
                LexicalPass::Regular,
            )
            .ok()?;
        let mut best = None;
        let mut priority = None;
        for mut hit in hits {
            if hit.content_verification != ContentVerification::Verified
                || hit.doc_id != hit.rel_path
                || matches!(&probe, Probe::Literal(word) if contains(&hit.snippet,word))
                || (matches!(probe, Probe::Compound { .. } | Probe::Usage { .. })
                    && hit.kind != DocumentKind::Code)
            {
                continue;
            }
            let Some(doc) = self
                .fetch_document_in(&searcher, &hit.doc_id)
                .ok()
                .flatten()
            else {
                continue;
            };
            let Ok(body) = self.document_body_text(&doc, &hit.rel_path) else {
                continue;
            };
            let Some((start, end, coverage)) = probe.anchor(&hit.rel_path, &body) else {
                continue;
            };
            let snippet = body
                .lines()
                .skip(start)
                .take(end - start + 1)
                .collect::<Vec<_>>()
                .join("\n");
            if snippet.chars().count() > MAX_SNIPPET_CHARS {
                continue;
            }
            let path_matches = match &probe {
                Probe::Compound { parts, .. } => parts
                    .iter()
                    .filter(|part| contains(&hit.rel_path, part))
                    .count(),
                _ => 0,
            };
            let declaration = matches!(probe, Probe::Compound { .. })
                && snippet
                    .lines()
                    .any(|line| focus::declaration_words(line).is_some());
            let rank = (coverage, declaration, path_matches);
            if priority.is_some_and(|p| p >= rank) {
                continue;
            }
            priority = Some(rank);
            hit.snippet = snippet;
            hit.snippet_origin = Some(SearchSnippetOrigin::Query);
            hit.snippet_truncated = Some(false);
            hit.line_start = Some(start + 1);
            hit.line_end = Some(end + 1);
            hit.provenance = Some(build_hit_provenance(
                &hit.doc_id,
                &hit.rel_path,
                &hit.path,
                hit.line_start,
                hit.line_end,
            ));
            hit.retrieval_explanation = Some(build_retrieval_explanation(
                "Recovered from verified local evidence after an empty search.",
                vec!["focused_recovery".into(), "query_snippet".into()],
            ));
            best = Some(hit);
        }
        let mut hit = best?;
        self.attach_document_links(&mut hit);
        (generation == &self.generation()).then_some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_never_rewrites_query_syntax_or_general_questions() {
        for input in [
            "src/widgets.rs",
            "widget:20",
            "\"WidgetCacheIndex\"",
            "Widgets AND TaskList record_count",
            "cache__item_record",
            "Where are product offers stored?",
            "make shipping labels",
            "alpha OR beta",
            "NOT",
            "a_b",
            "example-id",
            "Client42BusName",
        ] {
            assert!(Probe::parse(input, 1).is_none(), "{input}");
        }
        assert!(Probe::parse("quarantine", 0).is_none());
        assert!(Probe::parse("quarantine", 2).is_none());
    }

    #[test]
    fn recovery_requires_local_independent_whole_words() {
        let name = Probe::parse("ArchiveEntryReader", 0).unwrap();
        assert!(name
            .anchor("src/archive.rs", "fn entry_reader() {}")
            .is_some());
        assert!(name
            .anchor("src/archive.rs", "fn entry_readers() {}")
            .is_none());
        assert!(name
            .anchor("src/other.rs", "fn entry_reader() {}")
            .is_none());
        assert!(name
            .anchor("src/archive_entry_reader.rs", "fn archive() {}")
            .is_none());
        assert!(name
            .anchor(
                "src/archive.rs",
                &format!("entry\n{}\nreader", "x".repeat(MAX_SNIPPET_CHARS))
            )
            .is_none());
        assert!(name
            .anchor("src/archive.rs", &format!("entry{}reader", "\n".repeat(12)))
            .is_none());
        let test = Probe::parse("column_is_sorted_and_preserves_every_original_value", 0).unwrap();
        assert!(test
            .anchor(
                "src/data.rs",
                "let value = old();\n}\nfn column_is_sorted() {"
            )
            .is_none());
        assert!(test
            .anchor("src/data.rs", "/// column original value")
            .is_none());
        assert!(test
            .anchor("tests/data.rs", "column\noriginal value")
            .is_some());
        assert!(test
            .anchor("tests/data.rs", "sorted original value")
            .is_none());
        assert!(test.anchor("tests/data.rs", "column value").is_none());
    }

    #[test]
    fn usage_needs_module_type_and_field_together() {
        let plan = Probe::parse("gateway SaveRequest options item_count", 5).unwrap();
        let body = "let save = SaveRequest {\n    item_count: 7,\n};";
        assert!(plan.anchor("src/gateway.rs", body).is_some());
        assert!(plan.anchor("src/other.rs", body).is_none());
        assert!(plan
            .anchor("src/gateway.rs", "let x = SaveRequest {}; // item_count")
            .is_none());
        assert!(plan
            .anchor(
                "src/gateway.rs",
                &body.replace("SaveRequest", "TrySaveRequest")
            )
            .is_none());
        assert!(plan
            .anchor(
                "src/gateway.rs",
                &body.replace("item_count", "item_counter")
            )
            .is_none());
    }

    #[test]
    fn recovery_keeps_function_boundaries_and_ignores_rust_comments() {
        let probe = Probe::parse("ArchiveEntryReader", 0).unwrap();
        let path = "src/archive.rs";
        assert!(probe
            .anchor(path, "pub fn entry() {}\npub(crate) async fn reader() {}")
            .is_none());
        assert!(probe.anchor(path, "/* intro\nentry reader\n*/").is_none());
        let source =
            "// entry reader\nconst URL: &str = \"https://example.test\";\nfn entry_reader() {}";
        assert_eq!(probe.anchor(path, source), Some((2, 2, 1.0)));
    }

    #[test]
    fn task_estimates_need_a_scoped_table() {
        let plan = Probe::parse("billing tasks effort", 2).unwrap();
        let table = "Task estimates\n| ID | Days |\n|---|---|\n| E1 | 1-3 |";
        assert!(plan.anchor("billing/backlog.md", table).is_some());
        assert!(plan.anchor("sales/backlog.md", table).is_none());
        assert!(plan.anchor("billing/backlog.md", "Task 1-3").is_none());
        let ports = table.replace("Days", "Ports");
        assert!(plan.anchor("billing/backlog.md", &ports).is_none());
        assert_eq!(
            plan.anchor("billing/backlog.md", &format!("{ports}\n{table}")),
            Some((5, 7, 1.0))
        );
        assert!(plan
            .anchor("billing/backlog.md", &table.replace("1-3", "4-2"))
            .is_none());
    }

    #[test]
    fn only_a_current_focused_snapshot_can_supply_a_recovery() -> Result<()> {
        use generated::Mode;
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let source = repo.path().join("archive.rs");
        std::fs::write(&source, "// résumé\r\nfn entry_reader() {}\r\n")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        let (initial, mut meta) =
            index.search_with_mode("ArchiveEntryReader", 10, Mode::Focused)?;
        assert!(initial.is_empty());
        meta.generation = Some(index.generation());
        for mode in [Mode::Off, Mode::Shadow, Mode::On] {
            assert!(index.recover_with_mode(&meta, mode).is_none());
        }
        let recover = |meta: &SearchQueryMeta| index.recover_with_mode(meta, Mode::Focused);
        let hit = recover(&meta).unwrap();
        assert_eq!(hit.rel_path, "archive.rs");
        assert_eq!(hit.content_verification, ContentVerification::Verified);
        assert_eq!((hit.line_start, hit.line_end), (Some(2), Some(2)));
        assert_eq!(hit.snippet, "fn entry_reader() {}");
        assert_eq!(hit.provenance.unwrap().line_start, Some(2));
        let mut partial = meta.clone();
        partial.generation.as_mut().unwrap().partial = true;
        assert!(recover(&partial).is_none());
        std::fs::write(&source, "fn something_else() {}")?;
        assert!(recover(&meta).is_none());
        index.reindex_all_blocking()?;
        assert!(recover(&meta).is_none());
        Ok(())
    }
}
