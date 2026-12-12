//! Optional lexical reranking. All evidence comes from the current index snapshot.
use super::{sort_hits_deterministically, Hit};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Off,
    Shadow,
    On,
}

impl Mode {
    pub(super) fn configured() -> Self {
        match std::env::var("DOCDEX_GENERATED_RANKING").as_deref() {
            Ok("on") => Self::On,
            Ok("shadow") => Self::Shadow,
            _ => Self::Off,
        }
    }
}

pub(super) fn window(limit: usize) -> usize {
    limit
        .saturating_mul(4)
        .max(16)
        .min(limit.saturating_add(64))
}

pub(super) struct Evidence {
    origin: &'static str,
    digest: Option<[u8; 32]>,
    initial: usize,
}

impl Evidence {
    pub(super) fn new(path: &str, body: &str) -> Self {
        Self {
            origin: classify(path, body),
            digest: (!body.trim().is_empty()).then(|| Sha256::digest(body.as_bytes()).into()),
            initial: 0,
        }
    }
}

fn classify(path: &str, body: &str) -> &'static str {
    let path = path.to_ascii_lowercase();
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let in_dir = |dirs: &[&str]| parent.split('/').any(|s| dirs.contains(&s));
    let header = body
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(256)
        .collect::<String>()
        .to_ascii_lowercase();
    if matches!(
        name,
        "package-lock.json" | "yarn.lock" | "cargo.lock" | "pnpm-lock.yaml" | "composer.lock"
    ) {
        "lockfile"
    } else if name.ends_with(".snap") || in_dir(&["__snapshots__"]) {
        "snapshot"
    } else if [".min.js", ".min.css", ".bundle.js", ".bundle.css"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        "minified"
    } else if matches!(
        name,
        "manifest.json" | "build-manifest.json" | "package.json" | "cargo.toml"
    ) || (name.ends_with(".json") && in_dir(&["fixtures", "__fixtures__"]))
        || header.contains("@generated editable")
    {
        "source"
    } else if in_dir(&["vendor", "third_party", "node_modules"]) {
        "vendor"
    } else if in_dir(&["artifacts", "coverage", "reports", "test-results", "dist"]) {
        "artifact"
    } else if in_dir(&["generated", "__generated__"])
        || name.contains(".generated.")
        || header
            .trim_start_matches(['/', '#', '*', ' ', '!'])
            .starts_with("@generated")
        || (header.contains("generated") && header.contains("do not edit"))
    {
        "generated"
    } else {
        "source"
    }
}

pub(super) fn rank(
    hits: &mut [Hit],
    mut evidence: HashMap<String, Evidence>,
    query: &str,
    truncated: bool,
) {
    let top = hits.first().map_or(0.0, |h| h.score);
    let reports = query.split_whitespace().any(|word| {
        matches!(
            word.to_ascii_lowercase().as_str(),
            "report" | "reports" | "artifacts" | "coverage"
        )
    });
    for (i, hit) in hits.iter_mut().enumerate() {
        let info = evidence
            .get_mut(&hit.doc_id)
            .expect("evidence per lexical hit");
        info.initial = i + 1;
        let old = hit.score;
        let exact = hit.rel_path == query;
        if exact {
            hit.score = top + 1.0;
        } else if info.origin != "source" && !(reports && info.origin == "artifact") {
            hit.score *= 0.2;
        }
        if let Some(explanation) = &mut hit.retrieval_explanation {
            explanation.signals.push(format!("origin:{}", info.origin));
            if exact {
                explanation.signals.push("exact_indexed_path".into());
            } else if reports && info.origin == "artifact" {
                explanation.signals.push("report_intent".into());
            }
            if old != hit.score {
                explanation
                    .signals
                    .push(format!("origin_delta:{:+.4}", hit.score - old));
            }
        }
    }

    // Keep the strongest representative after origin adjustments, including exact paths.
    sort_hits_deterministically(hits);
    let mut seen = HashSet::new();
    let mut duplicates = 0usize;
    for hit in hits.iter_mut() {
        if let Some(digest) = evidence[&hit.doc_id].digest {
            if !seen.insert(digest) {
                duplicates += 1;
                hit.score *= 0.25;
                if let Some(explanation) = &mut hit.retrieval_explanation {
                    explanation.signals.push("duplicate_body:x0.25".into());
                }
            }
        }
        if let Some(scores) = &mut hit.score_breakdown {
            scores.total = hit.score;
            scores.query_relevance = hit.score;
        }
    }
    sort_hits_deterministically(hits);
    for (i, hit) in hits.iter_mut().enumerate() {
        if let Some(explanation) = &mut hit.retrieval_explanation {
            explanation.signals.push(format!(
                "lexical_rank:{}->{}",
                evidence[&hit.doc_id].initial,
                i + 1
            ));
            if truncated {
                explanation
                    .signals
                    .push("candidate_window_truncated".into());
            }
        }
    }
    tracing::debug!(target:"docdexd", candidates=hits.len(), duplicates, truncated, "generated ranking");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{IndexConfig, Indexer};
    use tempfile::TempDir;

    #[test]
    fn origins_and_exceptions() {
        for (path, body, expected) in [
            ("src/main.rs", "fn main() {}", "source"),
            ("fixtures/report.json", "{}", "source"),
            ("dist/build-manifest.json", "{}", "source"),
            ("artifacts/report.json", "{}", "artifact"),
            ("app.min.js", "var x = 1", "minified"),
            ("app.bundle.js", "", "minified"),
            ("src/model.rs", "// @generated", "generated"),
            ("generated/edit.rs", "// @generated editable", "source"),
            ("package-lock.json", "{}", "lockfile"),
            ("__snapshots__/a.json", "{}", "snapshot"),
            ("vendor/lib.js", "", "vendor"),
        ] {
            assert_eq!(classify(path, body), expected, "{path}");
        }
        assert_eq!(window(1), 16);
        assert_eq!(window(100), 164);
    }

    #[test]
    fn reports_remain_visible_and_truncation_is_explicit() -> anyhow::Result<()> {
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        let reports = repo.path().join("artifacts");
        std::fs::create_dir(&reports)?;
        for i in 0..20 {
            std::fs::write(
                reports.join(format!("run{i}.json")),
                format!(r#"{{"report":{i}}}"#),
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
        index.ensure_indexed_blocking()?;
        let (hits, _) = index.search_with_mode("report", 1, Mode::On)?;
        let signals = &hits[0].retrieval_explanation.as_ref().unwrap().signals;
        assert!(signals.iter().any(|s| s == "candidate_window_truncated"));
        assert!(signals.iter().any(|s| s == "report_intent"));
        assert!(!signals.iter().any(|s| s.starts_with("origin_delta")));
        Ok(())
    }

    #[tokio::test]
    async fn reranks_before_cutoff_and_preserves_exact_paths() -> anyhow::Result<()> {
        use crate::orchestrator::web::{
            filter_local_hits_with_llm, local_match_ratio, QueryIntent,
        };
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        let reports = repo.path().join("artifacts");
        std::fs::create_dir(&reports)?;
        for i in 0..6 {
            std::fs::write(
                reports.join(format!("report{i}.json")),
                r#"{"affected":"tests"}"#,
            )?;
        }
        std::fs::write(
            repo.path().join("main.py"),
            "def find_changed_files():\n    # affected tests for this change\n    return []",
        )?;
        std::fs::write(repo.path().join("excluded.json"), "{}")?;
        std::fs::write(repo.path().join(".gitignore"), "excluded.json\n")?;
        std::fs::create_dir(repo.path().join("private"))?;
        std::fs::write(repo.path().join("private/report.json"), "{}")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec!["private/".into()],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_owned(), config)?;
        index.ensure_indexed_blocking()?;
        let search = |q, k, mode| index.search_with_mode(q, k, mode).map(|p| p.0);
        let before = search("affected tests", 1, Mode::Off)?;
        assert!(before[0].rel_path.starts_with("artifacts/"));
        assert_eq!(
            serde_json::to_value(&before)?,
            serde_json::to_value(search("affected tests", 1, Mode::Shadow)?)?
        );
        assert_eq!(
            search("affected tests", 1, Mode::On)?[0].rel_path,
            "main.py"
        );
        let all = search("affected tests", 10, Mode::On)?;
        assert_eq!(all.len(), 7);
        assert_eq!(
            all.iter()
                .filter(|h| h
                    .retrieval_explanation
                    .as_ref()
                    .unwrap()
                    .signals
                    .iter()
                    .any(|s| s.starts_with("duplicate_body")))
                .count(),
            5
        );
        assert!(all
            .iter()
            .all(|h| h.score_breakdown.as_ref().unwrap().total == h.score));
        for path in ["artifacts/report5.json", r"artifacts\report5.json"] {
            let hits = search(path, 1, Mode::On)?;
            let filtered =
                filter_local_hits_with_llm(path, QueryIntent::Code, hits, None, false, None, None)
                    .await;
            assert_eq!(filtered[0].rel_path, "artifacts/report5.json");
            assert_eq!(local_match_ratio(path, &filtered), Some(1.0));
            assert_ne!(local_match_ratio("other.rs", &filtered), Some(1.0));
        }
        assert!(search("excluded.json", 10, Mode::On)?
            .iter()
            .all(|h| h.rel_path != "excluded.json"));
        assert!(search("private/report.json", 10, Mode::On)?
            .iter()
            .all(|h| h.rel_path != "private/report.json"));
        Ok(())
    }
}
