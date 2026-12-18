use crate::index::Hit;
use serde::Serialize;

#[cfg(test)]
#[path = "budget_bench.rs"]
mod bench;

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
struct SelectionMetrics {
    prefix_probes: u64,
    serializations: u64,
    tokenizations: u64,
}

#[cfg(test)]
std::thread_local! {
    static SELECTION_METRICS: std::cell::Cell<SelectionMetrics> =
        std::cell::Cell::new(SelectionMetrics {
            prefix_probes: 0, serializations: 0, tokenizations: 0,
        });
}

#[cfg(test)]
fn record_selection_metric(update: impl FnOnce(&mut SelectionMetrics)) {
    SELECTION_METRICS.with(|cell| {
        let mut metrics = cell.get();
        update(&mut metrics);
        cell.set(metrics);
    });
}

#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Counter {
    Utf8Bytes,
    UnicodeScalars,
    Cl100kBase,
    O200kBase,
}

impl Counter {
    fn monotone_prefix_cost(self) -> bool {
        matches!(self, Self::Utf8Bytes | Self::UnicodeScalars)
    }

    pub(crate) fn count(self, text: &str) -> usize {
        #[cfg(test)]
        if !self.monotone_prefix_cost() {
            record_selection_metric(|metrics| metrics.tokenizations += 1);
        }
        match self {
            Self::Utf8Bytes => text.len(),
            Self::UnicodeScalars => text.chars().count(),
            Self::Cl100kBase => tiktoken_rs::cl100k_base_singleton()
                .encode_ordinary(text)
                .len(),
            Self::O200kBase => tiktoken_rs::o200k_base_singleton()
                .encode_ordinary(text)
                .len(),
        }
    }
}

#[derive(Serialize, serde::Deserialize)]
struct Evidence {
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<[usize; 2]>,
    path: String,
    text: String,
    truncated: bool,
}

struct Window<'a> {
    hit: &'a Hit,
    lines: Option<[usize; 2]>,
    text: String,
    rank: usize,
    truncated: bool,
}

impl Window<'_> {
    fn merge(&mut self, next: &Self) -> bool {
        let (Some([start, end]), Some([first, final_line])) = (self.lines, next.lines) else {
            return false;
        };
        if self.hit.doc_id != next.hit.doc_id
            || self.hit.rel_path != next.hit.rel_path
            || first > end
            || !self
                .text
                .lines()
                .skip(first - start)
                .zip(next.text.lines())
                .all(|(a, b)| a == b)
        {
            return false;
        }
        if final_line > end {
            let Some((offset, _)) = next.text.match_indices('\n').nth(end - first) else {
                return false;
            };
            if !self.text.ends_with('\n') {
                self.text.push_str(if next.text[..offset].ends_with('\r') {
                    "\r\n"
                } else {
                    "\n"
                });
            }
            self.text.push_str(&next.text[offset + 1..]);
            self.lines = Some([start, final_line]);
        }
        self.rank = self.rank.min(next.rank);
        self.truncated |= next.truncated;
        true
    }

    fn prefix(&self, end: usize) -> Evidence {
        let text = &self.text[..end];
        Evidence {
            path: self.hit.rel_path.clone(),
            text: text.to_owned(),
            lines: self.lines.map(|[a, _]| [a, a + (text.lines().count() - 1)]),
            truncated: self.truncated || end < self.text.len(),
        }
    }
}

// Each call is scoped to one search snapshot. Only merge matching source
// lines, never a summary, a different document or a conflicting excerpt.
fn windows(hits: &[Hit]) -> Vec<Window<'_>> {
    let mut items = hits
        .iter()
        .map(|hit| {
            let text = if hit.snippet.is_empty() {
                &hit.summary
            } else {
                &hit.snippet
            };
            let lines = match (hit.line_start, hit.line_end) {
                (Some(a), Some(b))
                    if a > 0
                        && b >= a
                        && !hit.snippet.is_empty()
                        && text.lines().count() == b - a + 1 =>
                {
                    Some([a, b])
                }
                _ => None,
            };
            Window {
                hit,
                lines,
                text: text.clone(),
                rank: hit
                    .provenance
                    .as_ref()
                    .and_then(|p| p.rank)
                    .unwrap_or(usize::MAX),
                truncated: hit.snippet_truncated.unwrap_or(false),
            }
        })
        .collect::<Vec<_>>();
    items.sort_by(|a, b| {
        (&a.hit.rel_path, &a.hit.doc_id, a.lines, &a.text).cmp(&(
            &b.hit.rel_path,
            &b.hit.doc_id,
            b.lines,
            &b.text,
        ))
    });
    let mut merged: Vec<Window<'_>> = Vec::new();
    for next in items {
        if !merged.last_mut().is_some_and(|last| last.merge(&next)) {
            merged.push(next);
        }
    }
    merged.sort_by_key(|item| item.rank);
    merged
}

#[derive(serde::Deserialize)]
struct Budget {
    limit: usize,
    #[serde(default)]
    used: usize,
    counter: Counter,
}

impl Serialize for Budget {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("counter", &self.counter)?;
        map.serialize_entry("limit", &self.limit)?;
        if matches!(self.counter, Counter::Utf8Bytes | Counter::UnicodeScalars) {
            map.serialize_entry("used", &self.used)?;
        }
        map.end()
    }
}

#[derive(Serialize, serde::Deserialize)]
pub(crate) struct Packet {
    budget: Budget,
    dropped: usize,
    evidence: Vec<Evidence>,
}

impl Packet {
    pub(crate) fn render(&mut self) -> String {
        if self.budget.counter.monotone_prefix_cost() {
            self.serialize_with_usage()
        } else {
            // The final transport counts the complete JSON/SSE body once.
            #[cfg(test)]
            record_selection_metric(|metrics| metrics.serializations += 1);
            serde_json::to_string(self).expect("serializable context packet")
        }
    }

    pub(crate) fn shorten(&mut self) -> bool {
        let Some(last) = self.evidence.last_mut() else {
            return false;
        };
        let line_count = last.text.lines().count();
        if line_count > 1 {
            // Each failed final measurement discards half the remaining line
            // boundaries. This makes no inference about unmeasured BPE costs.
            let keep = line_count / 2;
            let end = last
                .text
                .split_inclusive('\n')
                .take(keep)
                .map(str::len)
                .sum();
            last.text.truncate(end);
            last.truncated = true;
            if let Some([first, _]) = last.lines {
                last.lines = Some([first, first + keep - 1]);
            }
        } else {
            self.evidence.pop();
            self.dropped += 1;
        }
        true
    }

    fn serialize_with_usage(&mut self) -> String {
        // Legacy counters include the digits in "used". BPE packets omit that
        // field, so one serialization and one tokenization are sufficient.
        self.budget.used = 0;
        loop {
            #[cfg(test)]
            record_selection_metric(|metrics| metrics.serializations += 1);
            let json = serde_json::to_string(self).expect("serializable context packet");
            let used = self.budget.counter.count(&json);
            if !self.budget.counter.monotone_prefix_cost() || used == self.budget.used {
                self.budget.used = used;
                return json;
            }
            self.budget.used = used;
        }
    }
}

pub(crate) fn pack_context(hits: &[Hit], limit: usize, counter: Counter) -> Option<String> {
    let windows = windows(hits);
    let mut packet = Packet {
        budget: Budget {
            limit,
            used: 0,
            counter,
        },
        evidence: Vec::new(),
        dropped: windows.len(),
    };
    packet.serialize_with_usage();
    if packet.budget.used > limit {
        return None;
    }
    for window in &windows {
        packet.dropped -= 1;
        packet.evidence.push(window.prefix(window.text.len()));
        packet.serialize_with_usage();
        if packet.budget.used <= limit {
            continue;
        }
        packet.evidence.pop();
        let ends: Vec<_> = window
            .text
            .match_indices('\n')
            .map(|(i, _)| i + 1)
            .filter(|&end| end < window.text.len())
            .collect();
        let mut fits = |end| {
            #[cfg(test)]
            record_selection_metric(|metrics| metrics.prefix_probes += 1);
            packet.evidence.push(window.prefix(end));
            packet.serialize_with_usage();
            packet.evidence.pop();
            packet.budget.used <= limit
        };
        let end = if counter.monotone_prefix_cost() {
            // Only byte/scalar counts justify a partitioned predicate.
            ends.partition_point(|&end| fits(end))
                .checked_sub(1)
                .map(|i| ends[i])
        } else {
            // Check longest candidates first. A failing BPE prefix says
            // nothing about the cost of the other line boundaries.
            ends.iter().rev().copied().find(|&end| fits(end))
        };
        if let Some(end) = end {
            packet.evidence.push(window.prefix(end));
        } else {
            packet.dropped += 1;
        }
    }
    let json = packet.serialize_with_usage();
    (packet.budget.used <= limit).then_some(json)
}

#[cfg(test)]
#[test]
fn terminal_blank_lines_keep_a_fitting_complete_prefix() {
    for newline in ["\n", "\r\n"] {
        let text = format!("code{newline}{}", newline.repeat(300));
        let hit: Hit = serde_json::from_value(serde_json::json!({
            "doc_id":"a.rs","path":"a.rs","rel_path":"a.rs","kind":"code",
            "score":1.0,"summary":"","snippet":text,"token_estimate":0,
            "line_start":7,"line_end":307
        }))
        .unwrap();
        for counter in [
            Counter::Utf8Bytes,
            Counter::UnicodeScalars,
            Counter::Cl100kBase,
            Counter::O200kBase,
        ] {
            let raw = pack_context(&[hit.clone()], 256, counter).expect("envelope fits");
            let packet: Packet = serde_json::from_str(&raw).unwrap();
            let evidence = packet
                .evidence
                .first()
                .expect("code prefix must be retained");
            assert!(evidence.text.starts_with(&format!("code{newline}")));
            assert!(text.starts_with(&evidence.text));
            assert!(evidence.text.ends_with(newline));
            assert_eq!(evidence.lines, Some([7, 6 + evidence.text.lines().count()]));
            assert!(evidence.truncated);
            assert_eq!(packet.dropped, 0);
            assert!(counter.count(&raw) <= 256);
        }
    }
}

#[cfg(test)]
#[test]
fn shortening_limits_the_number_of_final_measurements() {
    for lines in [1usize, 2, 3, 1024] {
        let hit: Hit = serde_json::from_value(serde_json::json!({
            "doc_id":"a.rs","path":"a.rs","rel_path":"a.rs","kind":"code",
            "score":1.0,"summary":"","snippet":"code\n".repeat(lines),"token_estimate":0,
            "line_start":1,"line_end":lines
        }))
        .unwrap();
        let mut packet: Packet =
            serde_json::from_str(&pack_context(&[hit], 100_000, Counter::Utf8Bytes).unwrap())
                .unwrap();
        let mut reductions = 0;
        while packet.shorten() {
            reductions += 1;
            if let Some(item) = packet.evidence.first() {
                assert_eq!(item.lines, Some([1, item.text.lines().count()]));
                assert!(item.text.ends_with('\n'));
            }
        }
        // The final fitter measures once before each reduction. Exhausting
        // one window should require at most ceil(log2(lines)) + 1 reductions.
        let bound = (usize::BITS - (lines - 1).leading_zeros()) as usize + 1;
        eprintln!("{lines} lines: {reductions} reductions, bound {bound}");
        assert!(reductions <= bound);
    }
}

#[cfg(test)]
#[test]
fn bpe_prefix_selection_matches_exhaustive_oracle() {
    for counter in [Counter::Cl100kBase, Counter::O200kBase] {
        for line in [
            "\n",
            "ation\n",
            "let ț = \"🌱\\\\\";\r\n",
            "1234567890 {} [] \"\n",
        ] {
            let text = line.repeat(24) + &"tail ".repeat(100);
            let hit: Hit = serde_json::from_value(serde_json::json!({
                "doc_id":"a.rs","path":"a.rs","rel_path":"a.rs","kind":"code",
                "score":1.0,"summary":"","snippet":text,"token_estimate":0,
                "line_start":1,"line_end":25
            }))
            .unwrap();
            let input = [hit];
            let ws = windows(&input);
            for limit in 60..150 {
                let mut expected = None;
                let mut packet = Packet {
                    budget: Budget {
                        limit,
                        used: 0,
                        counter,
                    },
                    evidence: vec![],
                    dropped: 0,
                };
                for end in ws[0]
                    .text
                    .match_indices('\n')
                    .map(|(i, _)| i + 1)
                    .chain(std::iter::once(ws[0].text.len()))
                {
                    packet.evidence = vec![ws[0].prefix(end)];
                    packet.serialize_with_usage();
                    if packet.budget.used <= limit {
                        expected = Some(ws[0].text[..end].to_owned());
                    }
                }
                let actual = pack_context(&input, limit, counter)
                    .map(|raw| {
                        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
                        value["evidence"][0]["text"].as_str().map(str::to_owned)
                    })
                    .flatten();
                assert_eq!(
                    actual, expected,
                    "{counter:?}, limit {limit}, line {line:?}"
                );
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct MemoryBudget {
    pub max_items: usize,
    pub token_budget: usize,
    pub recall_candidates: usize,
}

#[derive(Clone, Debug)]
pub struct ProfileBudget {
    pub max_items: usize,
    pub token_budget: usize,
    pub recall_candidates: usize,
}

const DEFAULT_MAX_ANSWER_TOKENS: u32 = 1024;
const DEFAULT_PROFILE_TOKEN_BUDGET: usize = 1000;
const DEFAULT_PROFILE_MAX_ITEMS: usize = 8;
const DEFAULT_PROFILE_RECALL_CANDIDATES: usize = 24;

pub fn memory_budget_from_max_answer_tokens(max_answer_tokens: u32) -> MemoryBudget {
    let generation_tokens = max_answer_tokens.max(1) as usize;
    let total_tokens = generation_tokens.saturating_mul(5);
    let memory_tokens = (total_tokens / 5).max(1);
    MemoryBudget {
        max_items: 5,
        token_budget: memory_tokens,
        recall_candidates: 20,
    }
}

impl Default for MemoryBudget {
    fn default() -> Self {
        memory_budget_from_max_answer_tokens(DEFAULT_MAX_ANSWER_TOKENS)
    }
}

impl Default for ProfileBudget {
    fn default() -> Self {
        ProfileBudget {
            max_items: DEFAULT_PROFILE_MAX_ITEMS,
            token_budget: DEFAULT_PROFILE_TOKEN_BUDGET,
            recall_candidates: DEFAULT_PROFILE_RECALL_CANDIDATES,
        }
    }
}
