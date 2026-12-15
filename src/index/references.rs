use super::*;
use crate::impact::{ReferenceLimitation, ReferenceMatchKind, TextualReference, TextualReferences};
use tantivy::query::{BooleanQuery, Occur, Query, TermQuery};
use tantivy::schema::IndexRecordOption;

pub(super) mod file;

const MAX_CANDIDATES: usize = 64;
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_TOTAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_MATCHES: usize = 50;

impl Indexer {
    pub(crate) fn textual_references(&self, source: &str) -> TextualReferences {
        #[cfg(test)]
        self.reference_scans
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(source) = crate::path_utils::normalize_repo_relative_string(source) else {
            return TextualReferences::unavailable_for(ReferenceLimitation::InvalidSourcePath);
        };
        match self.find_textual_references(&source, file::check_isolation) {
            Ok(references) => references,
            Err(error) => {
                debug!(target: "docdexd", ?error, "impact reference search unavailable");
                TextualReferences::unavailable()
            }
        }
    }

    fn find_textual_references(
        &self,
        source: &str,
        check_isolation: impl FnOnce() -> io::Result<()>,
    ) -> Result<TextualReferences> {
        if self.config.repo_encryption().is_enabled() || !self.index_ready() {
            return Ok(TextualReferences::unavailable());
        }
        if let Err(error) = check_isolation() {
            debug!(target: "docdexd", ?error, "impact reference isolation unavailable");
            return Ok(TextualReferences::unavailable_for(
                ReferenceLimitation::IsolationUnavailable,
            ));
        }
        let basename = source.rsplit('/').next().unwrap_or(source);
        let mut analyzer = self.index.tokenizer_for_field(self.body_field)?;
        let mut tokens = analyzer.token_stream(basename);
        let mut terms = BTreeSet::new();
        while let Some(token) = tokens.next() {
            terms.insert(token.text.clone());
        }
        let mut result = TextualReferences::new();
        if terms.is_empty() {
            result.limited(ReferenceLimitation::NoSearchableTokens);
            return Ok(result);
        }
        // The lexical index selects candidates; literal matching uses their current bytes.
        let query = BooleanQuery::new(
            terms
                .into_iter()
                .map(|token| {
                    let term = Term::from_field_text(self.body_field, &token);
                    let query = TermQuery::new(term, IndexRecordOption::Basic);
                    (Occur::Must, Box::new(query) as Box<dyn Query>)
                })
                .collect(),
        );
        self.generation(); // Refresh a read-only reader shared with a writer.
        let searcher = self.reader.searcher();
        let candidates = searcher.search(&query, &TopDocs::with_limit(MAX_CANDIDATES + 1))?;
        if candidates.len() > MAX_CANDIDATES {
            result.limited(ReferenceLimitation::CandidateLimit);
        }
        let mut paths = BTreeSet::new();
        for (_, address) in candidates.into_iter().take(MAX_CANDIDATES) {
            let doc = searcher.doc(address)?;
            if let Some(path) = doc
                .get_first(self.path_field)
                .and_then(|value| value.as_text())
            {
                if self.search_hit_allowed(path) {
                    paths.insert(path.to_owned());
                }
            }
        }

        scan_current_files(&self.repo_root, paths, source, basename, &mut result);
        Ok(result)
    }
}

fn scan_current_files(
    repo_root: &Path,
    paths: BTreeSet<String>,
    source: &str,
    basename: &str,
    result: &mut TextualReferences,
) {
    let mut remaining = MAX_TOTAL_BYTES;
    for file in paths {
        if remaining == 0 {
            result.limited(ReferenceLimitation::TotalByteLimit);
            break;
        }
        let budget = MAX_FILE_BYTES.min(remaining);
        let Ok(input) = file::open_for_read(&repo_root.join(&file)) else {
            result.limited(ReferenceLimitation::CandidateUnreadable);
            continue;
        };
        let mut bytes = Vec::new();
        let read = (&input).take(budget as u64).read_to_end(&mut bytes);
        // read_to_end keeps bytes appended before an I/O error.
        remaining -= bytes.len();
        let clipped =
            read.and_then(|_| Ok(bytes.len() == budget && input.metadata()?.len() > budget as u64));
        let Ok(clipped) = clipped else {
            result.limited(ReferenceLimitation::CandidateUnreadable);
            continue;
        };
        if clipped {
            result.limited(if budget == MAX_FILE_BYTES {
                ReferenceLimitation::FileByteLimit
            } else {
                ReferenceLimitation::TotalByteLimit
            });
            // A prefix ending mid-line cannot establish a literal boundary.
            bytes.truncate(
                bytes
                    .iter()
                    .rposition(|byte| *byte == b'\n')
                    .map_or(0, |i| i + 1),
            );
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            result.limited(ReferenceLimitation::CandidateUnreadable);
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            let Some(match_kind) = literal_reference(line, source, basename) else {
                continue;
            };
            if result.matches.len() == MAX_MATCHES {
                result.limited(ReferenceLimitation::MatchLimit);
                return;
            }
            result.matches.push(TextualReference {
                file: file.clone(),
                line: index + 1,
                match_kind,
            });
        }
    }
}

fn literal_reference(line: &str, source: &str, basename: &str) -> Option<ReferenceMatchKind> {
    let line = if line.contains('\\') {
        std::borrow::Cow::Owned(line.replace("\\\\", "/").replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(line)
    };
    let name_char = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let path_char = |c: char| name_char(c) || c == '/';
    if source != basename
        && line.match_indices(source).any(|(start, matched)| {
            let prefix = &line[..start];
            let prefix = prefix.strip_suffix("./").unwrap_or(prefix);
            !prefix.chars().next_back().is_some_and(path_char)
                && !line[start + matched.len()..]
                    .chars()
                    .next()
                    .is_some_and(path_char)
        })
    {
        return Some(ReferenceMatchKind::RepoRelativePath);
    }
    line.match_indices(basename)
        .any(|(start, matched)| {
            !line[..start].chars().next_back().is_some_and(name_char)
                && !line[start + matched.len()..]
                    .chars()
                    .next()
                    .is_some_and(path_char)
        })
        .then_some(ReferenceMatchKind::Basename)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_isolation_makes_the_lookup_unavailable() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let repo = fixture.path().join("repo");
        fs::create_dir(&repo)?;
        fs::write(repo.join("candidate.txt"), "resource.sqlite\n")?;
        let config = IndexConfig::with_overrides(
            &repo,
            Some(fixture.path().join("state")),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo, config)?;
        index.reindex_all_blocking()?;

        let mut probes = 0;
        let result = index.find_textual_references("data/resource.sqlite", || {
            probes += 1;
            Err(io::ErrorKind::NotFound.into())
        })?;
        assert_eq!(probes, 1);
        let payload = serde_json::to_value(result)?;
        assert_eq!(payload["status"], "unavailable");
        assert_eq!(
            payload["limitations"],
            serde_json::json!(["isolation_unavailable"])
        );
        assert_eq!(payload["matches"], serde_json::json!([]));
        Ok(())
    }

    #[test]
    fn rejected_candidates_do_not_spend_the_read_budget() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let repo = fixture.path().canonicalize()?;
        let basename = "resource.sqlite";
        let read_after_rejections = "z-readable.txt";
        fs::write(repo.join(read_after_rejections), format!("{basename}\n"))?;
        // Simulate candidates that disappeared between lexical selection and opening.
        let mut paths: BTreeSet<_> = (0..MAX_TOTAL_BYTES / MAX_FILE_BYTES)
            .map(|index| format!("a-missing-{index:02}.txt"))
            .collect();
        paths.insert(read_after_rejections.to_owned());

        let mut result = TextualReferences::new();
        scan_current_files(&repo, paths, "data/resource.sqlite", basename, &mut result);
        assert_eq!(
            result.limitations,
            [ReferenceLimitation::CandidateUnreadable]
        );
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].file, read_after_rejections);
        assert_eq!(result.matches[0].line, 1);
        Ok(())
    }

    #[test]
    fn references_report_bounds_and_stay_scoped_to_the_indexed_repository() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let repo = fixture.path().join("repo");
        fs::create_dir(&repo)?;
        fs::write(fixture.path().join("outside.txt"), "resource.sqlite\n")?;
        fs::write(
            repo.join("a-over-limit.txt"),
            format!("resource.sqlite\n{}", "x".repeat(MAX_FILE_BYTES)),
        )?;
        fs::write(
            repo.join("b-many.txt"),
            "resource.sqlite\n".repeat(MAX_MATCHES + 1),
        )?;
        let config = IndexConfig::with_overrides(
            &repo,
            Some(fixture.path().join("state")),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo, config)?;
        index.reindex_all_blocking()?;
        let result = index.textual_references("data/resource.sqlite");
        assert_eq!(result.matches.len(), MAX_MATCHES);
        assert_eq!(
            result.limitations,
            [
                ReferenceLimitation::FileByteLimit,
                ReferenceLimitation::MatchLimit
            ]
        );
        assert!(result
            .matches
            .iter()
            .all(|row| matches!(row.file.as_str(), "a-over-limit.txt" | "b-many.txt")));
        assert_eq!(result.matches.first().unwrap().line, 1);
        assert_eq!(result.matches.last().unwrap().line, MAX_MATCHES - 1);
        Ok(())
    }
}
