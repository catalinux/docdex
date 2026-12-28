//! Experimental reranking for plain English descriptions, on the pinned lexical snapshot.
use super::DocumentKind;
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use tantivy::DocAddress;

const MAX_QUERIES: usize = 256;
const MAX_SCORES: usize = 160;

// Different descriptions often visit the same stored body. Retain offsets
// only, never source text, eligibility or scores. The indexer owns this FIFO
// and a pinned reader generation gives document addresses their meaning.
const MAX_WORD_BYTES: usize = 16 * 1024 * 1024;
const MAX_BODIES: usize = 1024;
type BodyKey = (u64, DocAddress);

#[derive(Default)]
pub(super) struct WordCache {
    bodies: HashMap<BodyKey, Arc<[Word]>>,
    order: VecDeque<BodyKey>,
    bytes: usize,
}

pub(super) struct Word {
    start: u32,
    prefix: u16,
    len: u8,
    joined: bool,
}

impl Word {
    fn text<'a>(&self, body: &'a str) -> &'a str {
        let start = self.start as usize;
        &body[start..start + usize::from(self.len)]
    }
}

impl WordCache {
    pub(super) fn for_body(cache: &Mutex<Self>, key: BodyKey, body: &str) -> Option<Arc<[Word]>> {
        // Avoid bookkeeping on tiny bodies and bound temporary allocations
        // even on pathological inputs (one word per two bytes).
        if !(2048..=512 * 1024).contains(&body.len()) {
            return None;
        }
        if let Some(found) = cache.lock().bodies.get(&key) {
            return Some(Arc::clone(found));
        }
        let offsets: Arc<[Word]> = word_spans(body)
            .map(|(start, word, joined)| Word {
                start: start as u32,
                prefix: if word.len() >= 3 {
                    prefix(word) as u16
                } else {
                    0
                },
                // Longer runs cannot match a term or declaration keyword.
                len: u8::try_from(word.len()).unwrap_or(0),
                joined,
            })
            .collect();
        let mut cache = cache.lock();
        if let Some(found) = cache.bodies.get(&key) {
            return Some(Arc::clone(found));
        }
        let bytes = std::mem::size_of_val(&*offsets);
        while cache.bytes + bytes > MAX_WORD_BYTES || cache.order.len() >= MAX_BODIES {
            let oldest = cache.order.pop_front()?;
            cache.bytes -= std::mem::size_of_val(&*cache.bodies.remove(&oldest)?);
        }
        cache.bytes += bytes;
        cache.order.push_back(key);
        cache.bodies.insert(key, Arc::clone(&offsets));
        Some(offsets)
    }
}

// Focus::parse bounds its input to 160 bytes plus an optional question mark.
// Retain the body/path score and the path and byte count of rejected
// documents. Eligibility, BM25, nominations and verification stay live.
#[derive(Default)]
pub(super) struct ScoreCache(Mutex<VecDeque<Arc<QueryScores>>>);

pub(super) struct QueryScores {
    generation: u64,
    query: Box<str>,
    scores: Mutex<HashMap<DocAddress, Option<f32>>>,
    rejected: Mutex<super::Unsupported>,
}

impl ScoreCache {
    pub(super) fn for_query(&self, generation: u64, query: &str) -> Arc<QueryScores> {
        let mut queries = self.0.lock();
        if let Some(entry) = queries
            .iter()
            .rev()
            .find(|e| e.generation == generation && e.query.as_ref() == query)
        {
            return Arc::clone(entry);
        }
        let entry = Arc::new(QueryScores {
            generation,
            query: query.into(),
            scores: Mutex::default(),
            rejected: Mutex::default(),
        });
        if queries.len() == MAX_QUERIES {
            queries.pop_front();
        }
        queries.push_back(Arc::clone(&entry));
        entry
    }
}

impl QueryScores {
    pub(super) fn rejection(&self, address: DocAddress) -> Option<(usize, String)> {
        self.rejected.lock().get(&address).cloned()
    }

    pub(super) fn remember_rejection(&self, address: DocAddress, bytes: usize, path: &str) {
        // Bound path storage independently of the size of the source tree.
        if path.len() <= 256 {
            let mut entries = self.rejected.lock();
            if entries.len() < MAX_SCORES {
                entries
                    .entry(address)
                    .or_insert_with(|| (bytes, path.to_owned()));
            }
        }
    }

    pub(super) fn get_or_compute(
        &self,
        address: DocAddress,
        compute: impl FnOnce() -> Option<f32>,
    ) -> Option<f32> {
        if let Some(score) = self.scores.lock().get(&address) {
            return *score;
        }
        // Never serialize the parallel body scans behind the cache lock.
        let score = compute();
        let mut scores = self.scores.lock();
        if scores.len() < MAX_SCORES {
            scores.insert(address, score);
        }
        score
    }
}

// A keyword query can name a source file by its component words or mix
// explicit identifiers with prose. Keep operators and structured input on
// the normal parser path.
pub(super) struct Keywords<'a> {
    terms: Vec<String>,
    acronyms: u64,
    pub names: Vec<&'a str>,
    option: Option<&'a str>,
}

impl<'a> Keywords<'a> {
    pub fn parse(raw: &'a str) -> Option<Self> {
        if raw.len() > 160 || !raw.contains(' ') {
            return None;
        }
        let mut terms = Vec::new();
        let mut acronyms = 0;
        let mut names = Vec::new();
        let mut option = None;
        for word in raw.split_ascii_whitespace() {
            if matches!(word.as_bytes(), [b'-', b'a'..=b'z' | b'A'..=b'Z']) && option.is_none() {
                option = Some(word);
                continue;
            }
            if matches!(word, "AND" | "OR" | "NOT")
                || !word.starts_with(|c: char| c.is_ascii_alphanumeric())
                || !word
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return None;
            }
            if identifier_hint("symbol", word).is_some()
                && word.len() >= 5
                && !names.contains(&word)
            {
                names.push(word);
            }
            if word.len() >= 3 && !word.contains(['_', '-']) {
                let term = word.to_ascii_lowercase();
                if matches!(
                    term.as_str(),
                    "example" | "examples" | "sample" | "samples" | "snippet" | "snippets"
                ) {
                    return None;
                }
                if !matches!(
                    term.as_str(),
                    "and" | "for" | "the" | "from" | "with" | "into"
                ) && !terms.contains(&term)
                {
                    if word.bytes().all(|b| b.is_ascii_uppercase()) {
                        acronyms |= 1 << terms.len();
                    }
                    terms.push(term);
                }
            }
        }
        if option.is_some() && names.len() != 2 {
            return None;
        }
        (terms.len() >= 2 || !names.is_empty()).then_some(Self {
            terms,
            acronyms,
            names,
            option,
        })
    }

    pub fn named_line(&self, body: &str) -> Option<usize> {
        // A short CLI flag looks like a unary exclusion. Require two
        // independent declarations plus the quoted flag in the same source.
        if let Some(flag) = self.option {
            if !body.contains(&format!("\"{flag}\"")) {
                return None;
            }
            identifier_line(body, self.names[1])?;
            return identifier_line(body, self.names[0]).map(|(line, _)| line);
        }
        self.names
            .iter()
            .find_map(|name| identifier_line(body, name).map(|(line, _)| line))
    }

    // Only nominate file stems and multiple distinct path components. The
    // stored document still has to corroborate the hint on this searcher.
    fn matches<'b>(&'b self, text: &'b str) -> impl Iterator<Item = usize> + 'b {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| s.len() >= 3)
            .filter_map(move |s| self.terms.iter().position(|t| t.eq_ignore_ascii_case(s)))
    }

    fn mask(&self, text: &str) -> u64 {
        // The 160-byte limit and minimum term length bound this to 40 bits.
        self.matches(text).fold(0, |mask, i| mask | (1 << i))
    }

    fn path_mask(&self, path: &str) -> (u64, bool) {
        let base = path.rsplit_once('.').map_or(path, |(base, _)| base);
        let file = base.rsplit('/').next().unwrap_or(base);
        (
            self.mask(base),
            self.terms.iter().any(|t| t.eq_ignore_ascii_case(file)),
        )
    }

    pub fn priority(&self, path: &str) -> u8 {
        let (mask, file) = self.path_mask(path);
        if mask.count_ones() >= 2 {
            return if file { 4 } else { 3 };
        }
        // An acronym may identify a module rather than a file. Only a
        // matching declaration can subsequently qualify this candidate.
        if mask & self.acronyms != 0
            && path.rsplit_once('/').is_some_and(|(dir, _)| {
                dir.split('/')
                    .any(|part| part.contains('_') && self.mask(part) & mask != 0)
            })
        {
            return 2;
        }
        u8::from(file)
    }

    pub fn supports(&self, path: &str, body: &str, kind: DocumentKind) -> bool {
        if !self.names.is_empty() || self.terms.len() < 2 {
            return false;
        }
        let (path_mask, file) = self.path_mask(path);
        if path_mask == 0 {
            return false;
        }
        if path_mask.count_ones() == 1 && !file {
            // A directory alone is weak. Require a declaration containing
            // two other distinct terms of the request.
            return kind == DocumentKind::Code
                && body.lines().filter_map(declared_name).any(|name| {
                    name.contains('_') && (self.mask(name) & !path_mask).count_ones() >= 2
                });
        }
        // The support threshold is monotone. Stop once a body term confirms
        // the path and the combined set contains enough distinct terms.
        let required = self.terms.len().div_ceil(2).clamp(2, 4);
        let mut combined = path_mask;
        self.matches(body).any(|i| {
            combined |= 1 << i;
            combined.count_ones() as usize >= required
        })
    }
}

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
pub(super) fn words(text: &str) -> impl Iterator<Item = (&str, bool)> {
    word_spans(text).map(|(_, word, joined)| (word, joined))
}

fn word_spans(text: &str) -> impl Iterator<Item = (usize, &str, bool)> {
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
        Some((start, &text[start..cursor], joined))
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

    // Keep all positions, including short words and prefix misses. They
    // break phrases and count towards the proximity window.
    fn scan_terms<'a>(
        &'a self,
        text: &'a str,
        offsets: Option<&'a [Word]>,
    ) -> impl Iterator<Item = (Option<usize>, bool, &'a str)> + 'a {
        let cached = offsets.unwrap_or_default();
        let indexed = cached.iter().enumerate().map(move |(i, word)| {
            if word.len < 3 || !self.prefixes[usize::from(word.prefix)] {
                return (None, false, "");
            }
            let matched = self.term_index(word.text(text));
            let prev = if i > 0 && matched.is_some() {
                cached[i - 1].text(text)
            } else {
                ""
            };
            (matched, word.joined, prev)
        });
        let mut previous = "";
        let plain = words(if offsets.is_none() { text } else { "" }).map(move |(word, joined)| {
            let prev = std::mem::replace(&mut previous, word);
            (self.term_index(word), joined, prev)
        });
        indexed.chain(plain)
    }

    #[cfg(test)]
    fn score(&self, path: &str, body: &str, kind: DocumentKind) -> Option<f32> {
        self.score_body(path, body, kind, None)
    }

    pub(super) fn score_body(
        &self,
        path: &str,
        body: &str,
        kind: DocumentKind,
        offsets: Option<&[Word]>,
    ) -> Option<f32> {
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
        for (is_path, text, spans) in [(true, path, None), (false, body, offsets)] {
            let mut consecutive = 0;
            for (matched, joined, prev) in self.scan_terms(text, spans) {
                position += 1;
                if let Some(i) = matched {
                    if is_path {
                        in_path[i] = true;
                    } else {
                        counts[i] = counts[i].saturating_add(1);
                        if matches!(
                            prev,
                            "fn" | "function" | "def" | "class" | "struct" | "enum" | "const"
                        ) {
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
    fn body_offsets_preserve_scores_and_are_scoped_to_the_reader() {
        let cache = Mutex::new(WordCache::default());
        let address = DocAddress::new(0, 3);
        let body = format!(
            "fn socket_address() {{}}\n🍂 TCPListener a_tcpListener listen {}\n{}\n{}",
            "x ".repeat(33),
            "z".repeat(300),
            "fn archiveInvoices() {}\n".repeat(100)
        );
        let spans = WordCache::for_body(&cache, (1, address), &body).unwrap();
        let same = WordCache::for_body(&cache, (1, address), &body).unwrap();
        assert!(Arc::ptr_eq(&spans, &same));
        let other = "fn read_rows() {}\n".repeat(150);
        let fresh = WordCache::for_body(&cache, (2, address), &other).unwrap();
        assert!(!Arc::ptr_eq(&spans, &fresh));
        for raw in [
            "listen TCP socket address",
            "archive invoices warehouse",
            "parse read rows",
            "find unknown thing",
        ] {
            let plan = Focus::parse(raw).unwrap();
            for (text, words) in [(&body, &spans), (&other, &fresh)] {
                for kind in [DocumentKind::Code, DocumentKind::Doc] {
                    assert_eq!(
                        plan.score("warehouse.rs", text, kind),
                        plan.score_body("warehouse.rs", text, kind, Some(words))
                    );
                }
            }
        }
    }

    #[test]
    fn body_offsets_bound_bytes_and_count_without_invalidating_readers() {
        let cache = Mutex::new(WordCache::default());
        let get = |i, text: &str| WordCache::for_body(&cache, (1, DocAddress::new(0, i)), text);
        assert!(get(0, "tiny").is_none());
        assert!(get(0, &"a".repeat(512 * 1024 + 1)).is_none());
        let dense = "a ".repeat(256 * 1024);
        let held = get(0, &dense).unwrap();
        for i in 1..=9 {
            get(i, &dense).unwrap();
        }
        assert!(cache.lock().bytes <= MAX_WORD_BYTES);
        assert!(!cache
            .lock()
            .bodies
            .contains_key(&(1, DocAddress::new(0, 0))));
        assert_eq!(held[0].text(&dense), "a");
        let empty = " ".repeat(2048);
        for i in 10..=10 + MAX_BODIES as u32 {
            get(i, &empty).unwrap();
        }
        assert_eq!(cache.lock().bodies.len(), MAX_BODIES);
        assert_eq!(cache.lock().bytes, 0);
    }

    #[test]
    fn scores_reuse_positive_and_negative_evidence_only_within_one_snapshot() {
        let cache = ScoreCache::default();
        let scores = cache.for_query(1, "find TCP listener");
        let hit = DocAddress::new(0, 0);
        let miss = DocAddress::new(1, 0);
        assert_eq!(scores.get_or_compute(hit, || Some(4.5)), Some(4.5));
        assert_eq!(scores.get_or_compute(miss, || None), None);
        let same = cache.for_query(1, "find TCP listener");
        scores.remember_rejection(miss, 432, "noise.rs");
        assert_eq!(same.rejection(miss), Some((432, "noise.rs".into())));
        scores.remember_rejection(hit, 1, &"x".repeat(257));
        assert!(same.rejection(hit).is_none());
        assert_eq!(same.get_or_compute(hit, || panic!("rescanned")), Some(4.5));
        assert_eq!(same.get_or_compute(miss, || panic!("rescanned")), None);
        for other in [
            cache.for_query(1, "find tcp listener"),
            cache.for_query(2, "find TCP listener"),
            ScoreCache::default().for_query(1, "find TCP listener"),
        ] {
            assert!(other.rejection(miss).is_none());
            assert_eq!(other.get_or_compute(hit, || None), None);
            assert_eq!(other.get_or_compute(miss, || Some(2.0)), Some(2.0));
        }
    }

    #[test]
    fn score_limits_preserve_uncached_results_and_in_flight_readers() {
        let cache = ScoreCache::default();
        let first = cache.for_query(1, "first query here");
        for i in 0..MAX_SCORES as u32 {
            first.get_or_compute(DocAddress::new(0, i), || None);
            first.remember_rejection(DocAddress::new(0, i), 10, "noise.rs");
        }
        let extra = DocAddress::new(0, MAX_SCORES as u32);
        first.remember_rejection(extra, 10, "other.rs");
        assert!(first.rejection(extra).is_none());
        assert_eq!(first.get_or_compute(extra, || Some(1.0)), Some(1.0));
        assert_eq!(first.scores.lock().len(), MAX_SCORES);
        for i in 0..MAX_QUERIES {
            cache.for_query(1, &format!("other query {i}"));
        }
        assert_eq!(cache.0.lock().len(), MAX_QUERIES);
        let again = cache.for_query(1, "first query here");
        assert!(!Arc::ptr_eq(&again, &first));
        assert_eq!(
            first.get_or_compute(DocAddress::new(0, 0), || panic!()),
            None
        );
    }

    #[test]
    fn warm_scores_still_check_live_files_and_follow_reindex() -> anyhow::Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let file = repo.path().join("guide.md");
        std::fs::write(&file, "archive invoices warehouse")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        let query = "archive invoices warehouse";
        let search = |limit| index.search_with_mode(query, limit, Mode::Focused);
        let cold = search(1)?.0;
        assert_eq!(cold.len(), 1);
        assert_eq!(
            serde_json::to_value(&cold)?,
            serde_json::to_value(search(10)?.0)?
        );
        assert!(!index
            .focus_scores
            .0
            .lock()
            .front()
            .unwrap()
            .scores
            .lock()
            .is_empty());
        std::fs::write(&file, "archive unrelated content")?;
        assert!(search(10)?.0.is_empty());
        index.ingest_file_blocking(file.clone())?;
        assert!(search(10)?.0.is_empty());
        std::fs::write(&file, "warehouse invoices archive")?;
        index.ingest_file_blocking(file.clone())?;
        assert_eq!(search(10)?.0.len(), 1);
        std::fs::remove_file(file)?;
        assert!(search(10)?.0.is_empty());
        Ok(())
    }

    #[test]
    fn early_keyword_support_matches_complete_body_masks() {
        for raw in [
            "red blue",
            "red blue green yellow purple",
            "red blue green yellow purple orange cyan",
        ] {
            let query = Keywords::parse(raw).unwrap();
            for path in ["red.md", "red/blue.md", "red/blue/green.md"] {
                let path_mask = query.path_mask(path).0;
                let required = query.terms.len().div_ceil(2).clamp(2, 4);
                for body in [
                    "",
                    "other",
                    "BLUE",
                    "red red red",
                    "green.yellow",
                    "🍂blUE_Purple-Cyan",
                ] {
                    let mask = query.mask(body);
                    let expected =
                        mask != 0 && (path_mask | mask).count_ones() as usize >= required;
                    assert_eq!(query.supports(path, body, DocumentKind::Doc), expected);
                }
            }
        }
    }

    #[test]
    fn keyword_paths_require_independent_evidence() {
        let query = Keywords::parse("warehouse invoices archive status").unwrap();
        assert!(query.supports("warehouse/invoices.md", "Archive", DocumentKind::Doc));
        assert!(!query.supports("warehouse/invoices.md", "Other topic", DocumentKind::Doc));
        assert!(query.supports("invoices.rs", "fn archive() {}", DocumentKind::Code));
        assert!(!query.supports("invoices.rs", "// invoices", DocumentKind::Code));
        assert!(query.supports(
            "warehouse/manage.rs",
            "fn archive_invoices() {}",
            DocumentKind::Code
        ));
        assert!(!query.supports(
            "warehouse/manage.rs",
            "archive_invoices();",
            DocumentKind::Code
        ));
        assert!(!query.supports(
            "warehouse/manage.rs",
            "fn archive_archive() {}",
            DocumentKind::Code
        ));
        for raw in [
            "read AND write",
            "status -removed",
            "body:send queue",
            "at worker (src/a.rs:4)",
            "invoice \"status\"",
        ] {
            assert!(Keywords::parse(raw).is_none());
        }
    }

    #[test]
    fn short_options_need_two_distinct_named_declarations_and_a_literal() {
        for raw in [
            "read_item -r",
            "read_item read_item -r",
            "read_item write_item -remove",
        ] {
            assert!(Keywords::parse(raw).is_none());
        }
        let query = Keywords::parse("read_item write_item -r").unwrap();
        let body = "fn read_item() {}\nfn write_item() {}";
        assert_eq!(query.named_line(body), None);
        assert_eq!(
            query.named_line("fn read_item() { write_item(\"-r\"); }"),
            None
        );
        assert_eq!(
            query.named_line(&format!("{body}\nconst FLAG: &str = \"-r\";")),
            Some(0)
        );
    }

    #[tokio::test]
    async fn mixed_identifiers_and_path_hints_survive_only_on_verified_source() -> anyhow::Result<()>
    {
        use crate::orchestrator::web::{filter_local_hits_with_llm, QueryIntent};
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let folder = repo.path().join("warehouse");
        std::fs::create_dir(&folder)?;
        let file = folder.join("invoices.rs");
        std::fs::write(
            &file,
            "fn archive_record() {}\nfn mark_record() { run(\"-r\"); }",
        )?;
        for i in 0..50 {
            std::fs::write(
                repo.path().join(format!("noise{i}.rs")),
                "archive_record(); mark_record();",
            )?;
        }
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.reindex_all_blocking()?;
        for q in [
            "archive_record mark_record -r",
            "warehouse invoices archive pending",
            "archive_record changes pending",
        ] {
            let hits = index.search_with_mode(q, 10, Mode::Focused)?.0;
            let kept =
                filter_local_hits_with_llm(q, QueryIntent::Code, hits, None, false, None, None)
                    .await;
            assert!(
                kept.iter().any(
                    |h| h.rel_path == "warehouse/invoices.rs" && h.has_verified_keyword_match()
                ),
                "{q}"
            );
        }
        std::fs::write(file, "fn unrelated() {}")?;
        let hits = index
            .search_with_mode("warehouse invoices archive pending", 10, Mode::Focused)?
            .0;
        assert!(hits.iter().all(|h| h.rel_path != "warehouse/invoices.rs"));
        Ok(())
    }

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
    fn short_page_refills_before_verifying_and_matches_the_wider_window() -> anyhow::Result<()> {
        use crate::index::LexicalPass;

        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        for i in 0..24 {
            std::fs::write(repo.path().join(format!("noise{i}.md")), "service service")?;
        }
        let path = repo.path().join("worker.rs");
        std::fs::write(&path, "fn count(request: Request) {}")?;
        let compact = repo.path().join("stats.rs");
        std::fs::write(&compact, "pub struct ServiceRequestsCounted;")?;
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
        let (initial, meta) = page(3, LexicalPass::Regular)?;
        assert_eq!(initial.len(), 2);
        assert!(initial.iter().any(|hit| hit.rel_path == "worker.rs"));
        assert!(initial.iter().any(|hit| hit.rel_path == "stats.rs"));
        assert_eq!(meta.omissions["insufficient_term_support"], 16);
        assert!(!index
            .focus_scores
            .0
            .lock()
            .front()
            .unwrap()
            .rejected
            .lock()
            .is_empty());
        assert_eq!(meta.omissions["window_overflow_observed"], 1);
        let hashes = || {
            index
                .evidence_hashes
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let before = hashes();
        let checks = || {
            index
                .live_path_checks
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let start = checks();
        let (refilled, meta) = page(3, LexicalPass::Initial(8))?;
        assert_eq!(hashes() - before, 2, "only verify the final page");
        assert_eq!(
            checks() - start,
            4,
            "only resolve supported paths on each pass"
        );
        let (fresh, expected) = page(8, LexicalPass::Regular)?;
        assert_eq!(meta.omissions, expected.omissions);
        assert_eq!(meta.omissions["insufficient_term_support"], 24);
        assert_eq!(
            serde_json::to_value(refilled)?,
            serde_json::to_value(fresh)?
        );
        std::fs::remove_file(path)?;
        std::fs::remove_file(compact)?;
        let start = checks();
        let (empty, meta) = page(3, LexicalPass::Initial(8))?;
        assert!(empty.is_empty());
        assert_eq!(
            checks() - start,
            5,
            "one live rejection establishes abstention"
        );
        assert_eq!(meta.omissions["insufficient_term_support"], 24);
        for i in 0..24 {
            std::fs::remove_file(repo.path().join(format!("noise{i}.md")))?;
        }
        let (empty, meta) = page(3, LexicalPass::Initial(8))?;
        assert!(empty.is_empty());
        assert!(!meta.omissions.contains_key("insufficient_term_support"));
        assert_eq!(meta.omissions["ineligible"], 26);
        Ok(())
    }

    #[test]
    fn busy_candidate_pool_preserves_order_and_keeps_work_off_caller() {
        use crate::index::{candidate_pool, evaluate_window};
        let Some(pool) = candidate_pool() else {
            return; // Serial-only host.
        };
        assert!((2..=8).contains(&pool.current_num_threads()));
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                pool.install(|| {
                    barrier.wait();
                    barrier.wait();
                })
            });
            barrier.wait();
            let caller = std::thread::current().id();
            let docs: Vec<_> = (0..64).map(|i| (0.0, DocAddress::new(0, i))).collect();
            let items = evaluate_window(pool, &docs, |(pos, &(_, addr))| {
                (pos, addr.doc_id, std::thread::current().id())
            });
            barrier.wait();
            assert_eq!(items.len(), docs.len());
            for (i, (pos, doc, worker)) in items.into_iter().enumerate() {
                assert_eq!((pos, doc), (i, i as u32));
                assert_ne!(worker, caller);
            }
        });
    }

    #[test]
    fn stale_winner_still_refills_after_verification() -> anyhow::Result<()> {
        use crate::index::LexicalPass;

        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let stale = repo.path().join("refillneedle.md");
        std::fs::write(&stale, "refillneedle ".repeat(24))?;
        std::fs::write(repo.path().join("live.md"), "refillneedle other text")?;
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
        let page =
            |limit, pass| index.lexical_search(&pinned, "refillneedle", limit, Mode::Focused, pass);
        assert_eq!(page(1, LexicalPass::Initial(4))?.0.len(), 1);
        std::fs::write(stale, "edited since indexing")?;
        assert!(page(1, LexicalPass::Regular)?.0.is_empty());
        let (hits, meta) = page(1, LexicalPass::Initial(4))?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rel_path, "live.md");
        assert_eq!(meta.omissions["stale_content"], 1);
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
