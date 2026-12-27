//! Experimental reranking for plain English descriptions, on the pinned lexical snapshot.
use super::DocumentKind;

pub(super) struct Focus {
    terms: Vec<String>,
    namespaces: Vec<String>,
    last_word: String,
    pub(super) question_name: Option<String>,
    pub(super) subject_pair: Option<String>,
    prefixes: [bool; 26 * 26],
}

fn stem(word: &str) -> &str {
    // Keep the double s in singular/plural pairs like class/classes.
    if word.len() >= 6 && word.ends_with("sses") {
        return &word[..word.len() - 2];
    }
    for suffix in ["ing", "ed", "s"] {
        if let Some(base) = word.strip_suffix(suffix) {
            if base.len() >= 4 && !word.ends_with("ss") {
                return base;
            }
        }
    }
    word
}

// Both the query terms and scanned words start with ASCII letters. Removing
// a suffix never changes their first two letters.
fn prefix(word: &str) -> usize {
    let bytes = word.as_bytes();
    usize::from(bytes[0].to_ascii_lowercase() - b'a') * 26
        + usize::from(bytes[1].to_ascii_lowercase() - b'a')
}

// Scan ASCII runs and camelCase boundaries together. Separators may be
// multibyte, but each returned slice starts and ends with an ASCII letter.
// The flag marks a camelCase or snake_case continuation of the previous word.
fn words(text: &str) -> impl Iterator<Item = (&str, bool)> {
    let bytes = text.as_bytes();
    let mut cursor = 0;
    std::iter::from_fn(move || {
        let separator = cursor;
        while cursor < bytes.len() && !bytes[cursor].is_ascii_alphabetic() {
            cursor += 1;
        }
        if cursor == bytes.len() {
            return None;
        }
        let start = cursor;
        let joined = separator > 0 && matches!(&bytes[separator..start], b"" | b"_");
        cursor += 1;
        while cursor < bytes.len() && bytes[cursor].is_ascii_alphabetic() {
            if bytes[cursor].is_ascii_uppercase() && bytes[cursor - 1].is_ascii_lowercase() {
                break;
            }
            cursor += 1;
        }
        Some((&text[start..cursor], joined))
    })
}

// A lexical cue only. Match a declaration at the start of a line, including
// types inside macro bodies that the structural index may not expose.
fn declaration(line: &str) -> Option<(&str, &str)> {
    let mut words = line.split_whitespace().skip_while(|word| {
        matches!(
            *word,
            "pub" | "pub(crate)" | "pub(super)" | "export" | "async" | "default"
        )
    });
    let keyword = words.next()?;
    let name = words.next()?.split(['(', ':', '=', '<', '{', ';']).next()?;
    Some((keyword, name))
}

// A joined term is only a way to find candidates. Validate the original
// word boundaries against an entire declared name before using the hit.
pub(super) fn compact_term(raw: &str) -> Option<String> {
    if raw.len() > 160 || !raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ') {
        return None;
    }
    let words = raw.split_ascii_whitespace();
    if !(2..=10).contains(&words.clone().count())
        || words.clone().any(|w| {
            matches!(w, "AND" | "OR" | "NOT")
                || !w.as_bytes()[0].is_ascii_alphabetic()
                || w.as_bytes()
                    .windows(2)
                    .any(|p| p[0].is_ascii_lowercase() && p[1].is_ascii_uppercase())
        })
    {
        return None;
    }
    Some(words.collect::<String>().to_ascii_lowercase())
}

fn declared_name(line: &str) -> Option<&str> {
    let (keyword, name) = declaration(line)?;
    if !matches!(
        keyword,
        "const"
            | "fn"
            | "def"
            | "function"
            | "struct"
            | "class"
            | "enum"
            | "trait"
            | "interface"
            | "type"
    ) || name.len() > 160
        || name
            .split('_')
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return None;
    }
    Some(name)
}

// Keep the spelling of an explicit identifier, including in a partial
// diagnostic. Never interpret a path, an expression or prose as a name.
pub(super) fn identifier_hint<'a>(intent: &str, raw: &'a str) -> Option<&'a str> {
    let name = match intent {
        "symbol" => raw,
        "error" => {
            let (label, name) = raw.split_once(" in ")?;
            if !matches!(label, "panic" | "error" | "exception") {
                return None;
            }
            name
        }
        _ => return None,
    };
    (name.len() <= 160
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && (name.contains('_')
            || name
                .as_bytes()
                .windows(2)
                .any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase())))
    .then_some(name)
}

pub(super) fn identifier_line<'a>(body: &'a str, name: &str) -> Option<(usize, &'a str)> {
    // Locate the exact spelling before parsing any lines. A popular query
    // term can otherwise force a full declaration scan for every hit.
    let offset = body.find(name)?;
    let start = body[..offset].rfind('\n').map_or(0, |i| i + 1);
    let (index, line) = body[start..].lines().enumerate().find(|(_, line)| {
        line.len() <= super::MAX_SNIPPET_CHARS * 4
            && line.contains(name)
            && declared_name(line) == Some(name)
            && line.chars().count() <= super::MAX_SNIPPET_CHARS
    })?;
    Some((body[..start].lines().count() + index, line))
}

pub(super) fn declaration_words(line: &str) -> Option<String> {
    let name = declared_name(line)?;
    let mut result = String::new();
    let mut boundary = false;
    for b in name.bytes() {
        if b == b'_' {
            result.push(' ');
            boundary = false;
            continue;
        }
        if boundary && b.is_ascii_uppercase() {
            result.push(' ');
        }
        result.push(char::from(b.to_ascii_lowercase()));
        boundary = b.is_ascii_lowercase() || b.is_ascii_digit();
    }
    result.contains(' ').then_some(result)
}

pub(super) fn declaration_line(body: &str, raw: &str) -> Option<usize> {
    let phrase = raw.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    body.lines().position(|line| {
        declaration_words(line).is_some_and(|words| words.eq_ignore_ascii_case(&phrase))
            && line.chars().count() <= super::MAX_SNIPPET_CHARS
    })
}

pub(super) fn type_hint(intent: &str, raw: &str) -> Option<String> {
    if intent == "symbol"
        && raw.len() <= 160
        && raw.starts_with(|c: char| c.is_ascii_uppercase())
        && raw.bytes().all(|b| b.is_ascii_alphanumeric())
        && raw.bytes().any(|b| b.is_ascii_lowercase())
    {
        return Some(raw.to_owned());
    }
    // Error questions bypass description scoring. Recognize an adjacent
    // phrase like "parse error" without rewriting diagnostics or traces.
    if intent != "error" {
        return None;
    }
    let question = raw.strip_suffix('?')?;
    let plan = Focus::parse(raw)?;
    let words = question.split_ascii_whitespace();
    for (word, suffix) in words.clone().zip(words.skip(1)) {
        let suffix = match suffix.to_ascii_lowercase().as_str() {
            "error" => "Error",
            "exception" => "Exception",
            _ => continue,
        };
        if plan.term_index(word).is_some() {
            let mut name = word.to_ascii_lowercase();
            name[..1].make_ascii_uppercase();
            name.push_str(suffix);
            return Some(name);
        }
    }
    None
}

pub(super) fn declares_type(body: &str, expected: &str) -> bool {
    body.contains(expected)
        && body.lines().filter_map(declaration).any(|(keyword, name)| {
            matches!(keyword, "struct" | "enum" | "class" | "interface" | "trait")
                && name == expected
        })
}

impl Focus {
    pub(super) fn parse(raw: &str) -> Option<Self> {
        let text = raw.strip_suffix('?').unwrap_or(raw);
        if text.len() > 160
            || !text.bytes().all(|b| b.is_ascii_alphabetic() || b == b' ')
            || text.split_whitespace().count() < 3
        {
            return None;
        }
        let mut terms = Vec::new();
        let mut namespaces = Vec::new();
        let mut name_words = Vec::new();
        for word in text.split_whitespace() {
            if matches!(word, "AND" | "OR" | "NOT")
                || word
                    .as_bytes()
                    .windows(2)
                    .any(|p| p[0].is_ascii_lowercase() && p[1].is_ascii_uppercase())
            {
                return None;
            }
            let lower = word.to_ascii_lowercase();
            if lower.len() < 3
                || matches!(
                    lower.as_str(),
                    "how"
                        | "are"
                        | "what"
                        | "where"
                        | "when"
                        | "the"
                        | "and"
                        | "for"
                        | "with"
                        | "from"
                        | "during"
                        | "into"
                        | "after"
                        | "before"
                        | "this"
                        | "that"
                        | "who"
                        | "which"
                        | "does"
                        | "why"
                        | "its"
                        | "have"
                        | "can"
                )
            {
                continue;
            }
            let term = stem(&lower).to_owned();
            if word.bytes().all(|b| b.is_ascii_uppercase()) {
                namespaces.push(format!("{lower}::"));
            }
            if !terms.contains(&term) {
                terms.push(term);
            }
            if raw.ends_with('?') {
                name_words.push(lower);
            }
        }
        if !(3..=10).contains(&terms.len()) {
            return None;
        }
        let mut prefixes = [false; 26 * 26];
        for term in &terms {
            prefixes[prefix(term)] = true;
        }
        // A trailing verb can hide a two-word subject. Require both words
        // intact: stemming a plural into a generic noun introduces noise.
        // In longer questions try the qualifier immediately before an acronym.
        let subject_pair = match name_words.as_slice() {
            [first, second, _] if first == &terms[0] && second == &terms[1] => {
                Some(format!("{first} AND {second}"))
            }
            [_, _, _, _, ..] => name_words.windows(3).find_map(|words| {
                namespaces
                    .iter()
                    .any(|ns| ns.strip_suffix("::") == Some(words[1].as_str()))
                    .then(|| words[..2].join(" AND "))
            }),
            _ => None,
        };
        Some(Self {
            prefixes,
            namespaces,
            subject_pair,
            // Probe one trailing four-word phrase. A declaration requires
            // the actual spelling and order, including repeated words.
            question_name: name_words
                .len()
                .checked_sub(4)
                .map(|i| name_words[i..].join(" ")),
            last_word: text.split_whitespace().next_back()?.to_ascii_lowercase(),
            terms,
        })
    }

    // Only lowercase ASCII words can reach the parser. Never broaden explicit query syntax.
    pub(super) fn pair(&self) -> String {
        self.terms[self.terms.len() - 2..].join(" AND ")
    }

    // Require a complete function name followed by a distinct, quoted
    // acronym nearby. A mention or a distant literal is insufficient.
    fn declares_format(&self, body: &str) -> bool {
        self.namespaces.iter().any(|ns| {
            let acronym = ns.trim_end_matches("::");
            let literal = format!("\"{acronym}\"");
            if !body.contains(&literal) {
                return false;
            }
            let mut lines = body.lines();
            while let Some(line) = lines.next() {
                if let Some(("fn" | "def" | "function", name)) = declaration(line) {
                    if name != acronym
                        && self.terms.iter().any(|term| term == name)
                        && lines
                            .clone()
                            .take(4)
                            .take_while(|line| {
                                declaration(line)
                                    .is_none_or(|(kw, _)| !matches!(kw, "fn" | "def" | "function"))
                            })
                            .any(|line| line.contains(&literal))
                    {
                        return true;
                    }
                }
            }
            false
        })
    }

    fn term_index(&self, word: &str) -> Option<usize> {
        if word.len() < 3 || word.len() > 163 || !self.prefixes[prefix(word)] {
            return None;
        }
        let folded;
        let normalized = if word.bytes().any(|b| b.is_ascii_uppercase()) {
            folded = word.to_ascii_lowercase();
            stem(&folded)
        } else {
            stem(word)
        };
        self.terms.iter().position(|term| term == normalized)
    }

    pub(super) fn score(&self, path: &str, body: &str, kind: DocumentKind) -> Option<f32> {
        let mut counts = [0u8; 10];
        let mut in_path = [false; 10];
        let mut previous = None;
        let mut penultimate = None;
        let mut nearby = false;
        let mut local_triple = false;
        let mut compound = false;
        let mut definition = false;
        let mut declares_last = false;
        let last_stem = stem(&self.last_word);
        let mut phrase = false;
        let mut position = 0usize;
        for (is_path, text) in [(true, path), (false, body)] {
            let mut declaration = false;
            let mut consecutive = 0;
            for (word, joined) in words(text) {
                position += 1;
                let matched = self.term_index(word);
                if let Some(i) = matched {
                    if is_path {
                        in_path[i] = true;
                    } else {
                        counts[i] = counts[i].saturating_add(1);
                        if declaration {
                            definition = true;
                            declares_last |= self.terms[i] == last_stem;
                        }
                    }
                    if let Some((j, at)) = previous {
                        if i != j {
                            nearby |= position - at <= 32;
                            compound |= joined && position == at + 1 && i == j + 1;
                            // Track the two most recent distinct terms. Repeating
                            // one term must not count as a third source of evidence.
                            if let Some((k, first)) = penultimate {
                                local_triple |= k != i && position - first <= 32;
                            }
                            penultimate = previous;
                        }
                    }
                    previous = Some((i, position));
                }
                consecutive = match matched {
                    Some(0) => 1,
                    Some(i) if i == consecutive => consecutive + 1,
                    _ => 0,
                };
                phrase |= consecutive == self.terms.len();
                declaration = matches!(
                    word,
                    "fn" | "function" | "def" | "class" | "struct" | "enum" | "const"
                );
            }
        }
        // A request may describe an edit and name just one declaration at the end.
        // Treat this as a lexical cue, not as verified structural evidence.
        let distinct = (0..self.terms.len())
            .filter(|&i| counts[i] > 0 || in_path[i])
            .count();
        let declaration_bonus = if kind == DocumentKind::Code && declares_last {
            self.declaration_bonus(body, distinct > 1)
        } else {
            None
        };
        // A generic declaration or a pair of words is weak evidence for a long
        // description. Prefer local context, a compound identifier or broad
        // coverage across the file with at least one nearby pair.
        let supported = if self.terms.len() == 3 {
            nearby || declaration_bonus.is_some()
        } else {
            local_triple || compound || (nearby && distinct >= 4)
        };
        if !supported
            && !(kind == DocumentKind::Code
                && definition
                && distinct >= 2
                && self.question_name.is_some()
                && self.declares_format(body))
        {
            return None;
        }
        let mut score = 0.0;
        for (i, count) in counts.iter().enumerate() {
            if *count > 0 || in_path[i] {
                score += 1.0 + f32::from((*count).min(12)) * 0.15;
                if in_path[i] {
                    score += 1.5;
                }
            }
        }
        if kind == DocumentKind::Code {
            score += 1.25;
            if let Some(name) = std::path::Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
            {
                if self.terms.iter().any(|term| term == stem(name)) {
                    score += 2.0;
                }
            }
            if definition {
                score += 1.0;
            }
            // A qualified type such as csv::Reader is stronger evidence for
            // an explicit acronym than a mention in prose. Never admit a hit
            // on this cue alone, or count repeated uses more than once.
            if self.namespaces.iter().any(|prefix| {
                body.match_indices(prefix).any(|(at, _)| {
                    !body[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                        && body
                            .as_bytes()
                            .get(at + prefix.len())
                            .is_some_and(u8::is_ascii_uppercase)
                })
            }) {
                score += 1.5;
            }
        }
        score += declaration_bonus.unwrap_or_default();
        if phrase {
            score += 6.0;
        }
        Some(score)
    }

    // A case-insensitive match can rescue a candidate. Only an exact spelling
    // earns the ranking bonus, even if a differently cased type appears first.
    fn declaration_bonus(&self, body: &str, corroborated: bool) -> Option<f32> {
        let last_stem = stem(&self.last_word);
        let mut fallback = None;
        for (keyword, name) in body.lines().filter_map(declaration) {
            if !matches!(
                keyword,
                "const" | "fn" | "def" | "function" | "struct" | "class" | "enum"
            ) {
                continue;
            }
            if name == self.last_word || (corroborated && name == last_stem) {
                return Some(3.0);
            }
            if name.eq_ignore_ascii_case(&self.last_word)
                || (corroborated && name.eq_ignore_ascii_case(last_stem))
            {
                fallback = Some(0.0);
            }
        }
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{generated::Mode, IndexConfig, Indexer};

    #[test]
    fn scan_preserves_word_positions_and_case_boundaries() {
        assert_eq!(
            words("🍂fooBar__X2XMLHttp…a_BcdEF\r\nß").collect::<Vec<_>>(),
            [
                ("foo", false),
                ("Bar", true),
                ("X", false),
                ("XMLHttp", false),
                ("a", false),
                ("Bcd", true),
                ("EF", true)
            ]
        );
        assert_eq!(words("").next(), None);
        assert_eq!(words("⚙️42_").next(), None);
        let plan = Focus::parse("measure request totals").unwrap();
        let score = |body: &str| plan.score("example.rs", body, DocumentKind::Code);
        let expected = score("measure request totals").unwrap();
        for body in [
            "MeasureRequestTotals",
            "MEASURE_REQUEST_TOTALS",
            "measure—request-total",
        ] {
            assert_eq!(score(body), Some(expected), "{body}");
        }
        assert!(score(&format!("measure {} totals", "x ".repeat(31))).is_some());
        assert!(score(&format!("measure {} totals", "x ".repeat(32))).is_none());
    }

    #[test]
    fn prefix_filter_matches_full_stemming_and_checks_collisions() {
        let plan = Focus::parse("record recover render request reset").unwrap();
        for word in [
            "ReCoRd",
            "RECORDING",
            "records",
            "Recovered",
            "RENDERED",
            "requests",
            "RESET",
            "rest",
            "unrelated",
            "redo",
            "re",
            "r",
        ] {
            let lower = word.to_ascii_lowercase();
            let expected = plan.terms.iter().position(|term| term == stem(&lower));
            assert_eq!(plan.term_index(word), expected, "{word}");
        }
    }

    #[test]
    fn structured_queries_are_untouched() {
        for raw in [
            "read_config",
            "src/api/mod.rs",
            "at worker (app.rs:9:1)",
            "read AND write",
            "body:read write settings",
            "query +required -absent",
            "open \"file path\"",
            "écrire une requête",
            "foo bar",
            "foo foo foo",
            "finish editing badgeTitle",
        ] {
            assert!(Focus::parse(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn a_single_named_declaration_survives_without_matching_substrings() {
        let plan = Focus::parse("Update the Romanian greeting").unwrap();
        let body = "export const greeting = 1;";
        assert!(plan.score("labels.ts", body, DocumentKind::Code).is_some());
        assert!(plan.score("notes.md", body, DocumentKind::Doc).is_none());
        assert!(plan
            .score("labels.ts", "const greeting_old = 1;", DocumentKind::Code)
            .is_none());
        let plan = Focus::parse("Please explain the latch").unwrap();
        let score = |body: &str| plan.score("sync.rs", body, DocumentKind::Code);
        assert!(score("pub struct Latch<T> { value: T }").is_some());
        assert!(score("pub struct LatchGuard;").is_none());
        assert!(score("pub struct Latches;").is_none());
        assert!(score("// struct Latch").is_none());
        let exact = score("pub fn latch() {}").unwrap();
        assert!(exact > score("pub struct Latch;").unwrap());
        assert_eq!(
            score("pub struct Latch;\npub fn latch() {}"),
            score("pub fn latch() {}\npub struct Latch;")
        );
    }

    #[test]
    fn identifier_anchors_require_a_complete_declaration() {
        assert_eq!(identifier_hint("symbol", "readBatch"), Some("readBatch"));
        assert_eq!(
            identifier_hint("error", "panic in send_job"),
            Some("send_job")
        );
        for (intent, raw) in [
            ("symbol", "readBatch()"),
            ("symbol", "worker.rs"),
            ("description", "read batch"),
            ("error", "panic in send_job at main.rs:1"),
        ] {
            assert_eq!(identifier_hint(intent, raw), None);
        }
        let body = "// fn send_job()\r\nsend_job();\r\nfn send_job_more() {}\r\n  fn send_job() {}";
        assert_eq!(
            identifier_line(body, "send_job"),
            Some((3, "  fn send_job() {}"))
        );
        assert_eq!(identifier_line(body, "SEND_JOB"), None);
        assert_eq!(
            identifier_line(&format!("fn send_job() {}", "x".repeat(500)), "send_job"),
            None
        );
    }

    #[tokio::test]
    async fn verified_excerpts_survive_local_relevance_checks() -> anyhow::Result<()> {
        use crate::index::{ContentVerification, Hit, SearchSnippetOrigin};
        use crate::orchestrator::web::{
            filter_local_hits_with_llm, local_match_ratio, QueryIntent,
        };
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let path = repo.path().join("worker.rs");
        std::fs::write(&path, "fn send_job() {}\r\nfn readBatch() {}\r\n")?;
        std::fs::write(
            repo.path().join("network.rs"),
            "cache.store(saved_examples);",
        )?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        for (query, expected, line) in [
            ("send_job", "fn send_job() {}", 1),
            ("panic in send_job", "fn send_job() {}", 1),
            ("readBatch", "fn readBatch() {}", 2),
        ] {
            let (hits, _) = index.search_with_mode(query, 10, Mode::Focused)?;
            let kept = filter_local_hits_with_llm(
                query,
                QueryIntent::General,
                hits,
                None,
                false,
                None,
                None,
            )
            .await;
            assert_eq!(kept.len(), 1, "{query}");
            assert_eq!(kept[0].snippet, expected);
            assert_eq!(
                (kept[0].line_start, kept[0].line_end),
                (Some(line), Some(line))
            );
        }
        let query = "cache examples for network requests";
        let ratio = |hit: &Hit| local_match_ratio(query, std::slice::from_ref(hit));
        let baseline = index.search_with_mode(query, 10, Mode::On)?.0;
        assert_eq!(ratio(&baseline[0]), Some(0.0));
        let hit = index
            .search_with_mode(query, 10, Mode::Focused)?
            .0
            .remove(0);
        assert_eq!(ratio(&hit), Some(0.5));
        let mut controls = Vec::new();
        for text in [
            "cache.store(examples);",
            "cache.store(saved_examples_);",
            "cache.store(saved_examples2);",
            "store(saved_examples);",
        ] {
            let mut other = hit.clone();
            other.snippet = text.into();
            controls.push(other);
        }
        let mut unverified = hit.clone();
        unverified.content_verification = ContentVerification::default();
        controls.push(unverified);
        let mut preview = hit.clone();
        preview.snippet_origin = Some(SearchSnippetOrigin::Preview);
        controls.push(preview);
        controls.push(hit);
        let kept =
            filter_local_hits_with_llm(query, QueryIntent::Code, controls, None, false, None, None)
                .await;
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].snippet, "cache.store(saved_examples);");
        std::fs::remove_file(path)?;
        assert!(index
            .search_with_mode("send_job", 10, Mode::Focused)?
            .0
            .is_empty());
        Ok(())
    }

    #[test]
    fn compact_names_require_the_declared_word_boundaries() {
        assert_eq!(compact_term("read  URL").as_deref(), Some("readurl"));
        for raw in [
            "readURL",
            "readFile now",
            "read AND write",
            "key:value pair",
            "read file?",
            "read_file",
            "file 12",
            "foo +bar",
        ] {
            assert!(compact_term(raw).is_none(), "{raw}");
        }
        assert_eq!(
            declaration_words("export function readFile() {}").as_deref(),
            Some("read file")
        );
        assert_eq!(
            declaration_words("class C2LLMContractTests(Base):").as_deref(),
            Some("c2 llmcontract tests")
        );
        assert_eq!(declaration_line("const carpet = 1;", "car pet"), None);
        assert_eq!(declaration_line("const carPet = 1;", "carp et"), None);
        assert_eq!(declaration_line("// const carPet = 1;", "car pet"), None);
        assert_eq!(declaration_line("return carPet;", "car pet"), None);
        assert_eq!(declaration_line("fn run_job() {}", "run job"), Some(0));
        assert_eq!(
            declaration_line("const MAX_ROW_SIZE: u32 = 8;", "max row size"),
            Some(0)
        );
        for line in [
            "fn run__job()",
            "fn _run_job()",
            "fn run_job_()",
            "fn run_job_now()",
            "// fn run_job()",
        ] {
            assert_eq!(declaration_line(line, "run job"), None, "{line}");
        }
        assert_eq!(
            declaration_line(&format!("const carPet = {}", "x".repeat(500)), "car pet"),
            None
        );
    }

    #[test]
    fn question_evidence_requires_a_local_literal_or_a_complete_name() {
        let plan = Focus::parse("What selects the codec for a WAV stream?").unwrap();
        assert_eq!(plan.subject_pair.as_deref(), Some("codec AND wav"));
        let score = |body: &str| plan.score("audio.rs", body, DocumentKind::Code);
        assert!(score("fn codec() {\n match ext {\n \"wav\" => 1,\n }\n}").is_some());
        for body in [
            "fn codec() {\n let wav = true;",
            "fn codec() {}\nfn other() {\n \"wav\"",
            "fn codec_old() {\n \"wav\"",
            "fn codec() {\n\n\n\n\n \"wav\"",
        ] {
            assert!(score(body).is_none(), "{body}");
        }
        let plan = Focus::parse("Where is the object checksum calculated?").unwrap();
        assert_eq!(plan.subject_pair.as_deref(), Some("object AND checksum"));
        assert!(Focus::parse("How are request headers counted?")
            .unwrap()
            .subject_pair
            .is_none());
        let plan = Focus::parse("How does the server locate a shared data folder?").unwrap();
        let phrase = plan.question_name.unwrap();
        assert_eq!(
            declaration_line("function locateSharedDataFolder() {}", &phrase),
            Some(0)
        );
        assert_eq!(
            declaration_line("function locateSharedDataFolderPath() {}", &phrase),
            None
        );
    }

    #[test]
    fn phrase_candidates_recover_names_beyond_the_bm25_window() -> anyhow::Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        for i in 0..48 {
            std::fs::write(
                repo.path().join(format!("noise{i}.rs")),
                "fn upload() { send(); }",
            )?;
        }
        std::fs::write(
            repo.path().join("worker.rs"),
            format!("{}\nfn send_upload() {{}}", "padding ".repeat(600)),
        )?;
        std::fs::write(
            repo.path().join("client.js"),
            "function locateSharedDataFolder() {}",
        )?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        for (query, expected) in [
            ("send upload", "worker.rs"),
            (
                "How does the server locate a shared data folder?",
                "client.js",
            ),
        ] {
            let (hits, _) = index.search_with_mode(query, 10, Mode::Focused)?;
            assert!(!hits.is_empty(), "{query}");
            assert_eq!(hits[0].rel_path, expected);
            assert!(hits[0].matched_declaration_words().is_some());
        }
        Ok(())
    }

    #[test]
    fn compact_candidates_must_supply_a_verified_declaration_excerpt() -> anyhow::Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let path = repo.path().join("worker.js");
        std::fs::write(&path, "runJob();\r\nconst runJob = 1;\r\n")?;
        std::fs::write(repo.path().join("other.js"), "runJob();")?;
        std::fs::write(repo.path().join("guide.md"), "const runJob = 1;")?;
        std::fs::write(
            repo.path().join("contract.py"),
            "class C2LLMContractTests(Base):\n    pass",
        )?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        let search = |q, mode| index.search_with_mode(q, 10, mode).map(|p| p.0);
        assert!(search("run job", Mode::On)?.is_empty());
        assert!(search("run AND job", Mode::Focused)?.is_empty());
        for (query, expected, line) in [
            ("run job", "worker.js", 2),
            ("c2 llmcontract tests", "contract.py", 1),
        ] {
            let hits = search(query, Mode::Focused)?;
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].rel_path, expected);
            assert_eq!(
                (hits[0].line_start, hits[0].line_end),
                (Some(line), Some(line))
            );
            assert_eq!(hits[0].matched_declaration_words().as_deref(), Some(query));
            assert_eq!(
                crate::orchestrator::web::local_match_ratio(query, &hits),
                Some(1.0)
            );
        }
        std::fs::write(&path, "const otherName = 1;")?;
        assert!(search("run job", Mode::Focused)?.is_empty());
        Ok(())
    }

    #[test]
    fn type_hints_require_plain_input_and_a_whole_declaration() {
        assert_eq!(
            type_hint("symbol", "WebSocket").as_deref(),
            Some("WebSocket")
        );
        assert_eq!(
            type_hint("error", "How is a join error reported?").as_deref(),
            Some("JoinError")
        );
        assert_eq!(
            type_hint("error", "Where is a parse exception raised?").as_deref(),
            Some("ParseException")
        );
        assert!(type_hint("error", "parse error at line five").is_none());
        assert!(type_hint("error", "Is this the error message?").is_none());
        assert!(type_hint("error", "parse AND error in input?").is_none());
        assert!(type_hint("symbol", "net::WebSocket").is_none());
        assert!(type_hint("symbol", "web_socket").is_none());
        assert!(declares_type(
            "cfg_net! {\n pub struct WebSocket<T> {\n }\n}",
            "WebSocket"
        ));
        assert!(!declares_type(
            "// struct WebSocket\nimpl WebSocket {}\nstruct WebSocketRef;\nstruct Websocket;",
            "WebSocket"
        ));
    }

    #[test]
    fn focused_search_promotes_type_declarations_before_the_page_cutoff() -> anyhow::Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        for i in 0..20 {
            std::fs::write(
                repo.path().join(format!("usage{i}.rs")),
                "fn use_it() { WebSocket::new(); WebSocket::new(); }",
            )?;
        }
        let path = repo.path().join("socket.rs");
        std::fs::write(
            &path,
            format!("pub struct WebSocket;\n// {}", "padding ".repeat(120)),
        )?;
        std::fs::write(
            repo.path().join("failure.rs"),
            "pub enum ParseError { Invalid } // parse error",
        )?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        let search = |q, mode| index.search_with_mode(q, 1, mode).map(|p| p.0);
        assert_ne!(search("WebSocket", Mode::On)?[0].rel_path, "socket.rs");
        for (query, expected) in [
            ("WebSocket", "socket.rs"),
            ("How is a parse error handled?", "failure.rs"),
        ] {
            let hits = search(query, Mode::Focused)?;
            assert_eq!(hits[0].rel_path, expected);
            assert!(hits[0]
                .retrieval_explanation
                .as_ref()
                .unwrap()
                .signals
                .iter()
                .any(|s| s == "lexical_type_declaration"));
        }
        std::fs::remove_file(path)?;
        assert_ne!(search("WebSocket", Mode::Focused)?[0].rel_path, "socket.rs");
        Ok(())
    }

    #[test]
    fn qualified_types_back_explicit_acronyms_only_after_support() {
        let plan = Focus::parse("read CSV rows with carriage returns").unwrap();
        let score = |body: &str| plan.score("parser.rs", body, DocumentKind::Code);
        let mention = score("read rows CSV Reader").unwrap();
        assert!(score("read rows csv::Reader").unwrap() > mention);
        assert_eq!(score("csv::Reader"), None);
        assert_eq!(score("read rows CSV mycsv::Reader"), Some(mention));
        assert_eq!(
            score("read rows CSV my_csv::Reader"),
            score("read rows CSV my_csv Reader")
        );
        assert_eq!(score("read rows csv::reader"), Some(mention));
        for (raw, kind) in [
            ("read csv rows", DocumentKind::Code),
            ("read CSV rows", DocumentKind::Doc),
        ] {
            let plan = Focus::parse(raw).unwrap();
            assert_eq!(
                plan.score("parser.rs", "read rows csv::Reader", kind),
                plan.score("parser.rs", "read rows CSV Reader", kind)
            );
        }
    }

    #[test]
    fn long_descriptions_need_more_than_two_scattered_query_terms() {
        let plan = Focus::parse("send invoice reminder emails").unwrap();
        let score = |body: &str| plan.score("service.rs", body, DocumentKind::Code);
        assert!(score("fn send() { reminder(); }").is_none());
        assert!(score("fn send(invoice: Invoice) {}").is_none());
        assert!(score("pub struct Email; fn send() {}").is_none());
        assert!(score("invoice reminder invoice reminder").is_none());
        assert!(score("invoice.reminder()").is_none());
        assert!(score("fn invoice_reminder() {}").is_some());
        assert!(score("fn invoiceReminder() {}").is_some());
        assert!(score("fn send() { reminder(); email(); }").is_some());
        let plan = Focus::parse("resolve network socket addresses").unwrap();
        assert_eq!(plan.pair(), "socket AND address");
        assert!(plan
            .score("network.rs", "fn socket_address() {}", DocumentKind::Code)
            .is_some());
    }

    #[test]
    fn local_coverage_counts_distinct_terms_within_the_window() {
        let plan = Focus::parse("export monthly summary reports").unwrap();
        let score = |body: &str| plan.score("tools.rs", body, DocumentKind::Code);
        assert!(score(&format!("export monthly {} report", "x ".repeat(30))).is_some());
        assert!(score(&format!("export monthly {} report", "x ".repeat(31))).is_none());
        assert!(score("export monthly export export summary").is_some());
        assert!(score(&format!(
            "export monthly {} summary report",
            "x ".repeat(40)
        ))
        .is_some());
    }

    #[test]
    fn requires_distinct_terms_in_a_local_window() {
        let plan = Focus::parse("How are service requests counted?").unwrap();
        assert_eq!(plan.pair(), "request AND count");
        let score = |text: &str| plan.score("example.rs", text, DocumentKind::Code);
        assert_eq!(score("service service services"), None);
        assert_eq!(
            score(&format!("service {} count", "noise ".repeat(32))),
            None
        );
        assert!(score("fn requestCount() {}").is_some());
        assert!(score("service_request").is_some());
    }

    #[test]
    fn refill_reuses_only_unsupported_documents_on_the_same_snapshot() -> anyhow::Result<()> {
        use crate::index::LexicalPass;

        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        for i in 0..24 {
            std::fs::write(repo.path().join(format!("noise{i}.md")), "service service")?;
        }
        let path = repo.path().join("worker.rs");
        std::fs::write(&path, "fn count(request: Request) {}")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        let pinned = index.reader.searcher();
        let page = |limit, pass: LexicalPass<'_>| {
            index.lexical_search(
                &pinned,
                "service requests counted",
                limit,
                Mode::Focused,
                pass,
            )
        };
        let mut rejected = std::collections::HashMap::new();
        let (initial, meta) = page(2, LexicalPass::Initial(&mut rejected))?;
        assert_eq!(initial.len(), 1);
        assert_eq!(rejected.len(), 16);
        assert_eq!(meta.omissions["window_overflow_observed"], 1);
        let (refilled, meta) = page(8, LexicalPass::Refill(&rejected))?;
        let (fresh, expected) = page(8, LexicalPass::Regular)?;
        assert_eq!(meta.omissions, expected.omissions);
        assert_eq!(meta.omissions["insufficient_term_support"], 24);
        assert_eq!(
            serde_json::to_value(refilled)?,
            serde_json::to_value(fresh)?
        );
        std::fs::remove_file(path)?;
        assert!(page(8, LexicalPass::Refill(&rejected))?.0.is_empty());
        Ok(())
    }

    #[test]
    fn recovers_inflected_terms_and_abstains_on_incidental_matches() -> anyhow::Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let target = repo.path().join("worker.rs");
        std::fs::write(&target, "fn count(request: Request) {}")?;
        std::fs::write(repo.path().join("guide.md"), "service service service")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        let search = |q, mode| index.search_with_mode(q, 10, mode);
        let query = "service requests counted";
        assert_eq!(search(query, Mode::On)?.0[0].rel_path, "guide.md");
        let (hits, meta) = search(query, Mode::Focused)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rel_path, "worker.rs");
        assert!(hits[0]
            .retrieval_explanation
            .as_ref()
            .unwrap()
            .signals
            .iter()
            .any(|s| s == "normalized_pair_match"));
        assert_eq!(meta.omissions["insufficient_term_support"], 1);
        assert!(search("service lunar calendar", Mode::Focused)?
            .0
            .is_empty());
        assert_eq!(
            search("worker.rs", Mode::Focused)?.0[0].rel_path,
            "worker.rs"
        );
        std::fs::remove_file(target)?;
        assert!(search(query, Mode::Focused)?.0.is_empty());
        Ok(())
    }
}
