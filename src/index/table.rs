//! Delimited files have one parent (the header) and one searchable document
//! per logical data record. Only source coordinates go into the opaque row id.
use super::*;
use std::borrow::Cow;

pub(super) const ROW_KIND: &str = "table_row";

pub(super) fn delimiter(path: &str) -> Option<u8> {
    match Path::new(path).extension()?.to_str()? {
        ext if ext.eq_ignore_ascii_case("csv") => Some(b','),
        ext if ext.eq_ignore_ascii_case("tsv") => Some(b'\t'),
        _ => None,
    }
}

// CSV accepts bare CR as a line break, while str::lines only accepts LF and CRLF.
// Normalize only for line-based consumers. Data records retain their original bytes.
fn for_line_reading(text: &str) -> Cow<'_, str> {
    if text
        .match_indices('\r')
        .any(|(i, _)| text.as_bytes().get(i + 1) != Some(&b'\n'))
    {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

pub(crate) fn source_for_line_reading<'a>(path: &Path, text: &'a str) -> Cow<'a, str> {
    if path.to_str().and_then(delimiter).is_some() {
        for_line_reading(text)
    } else {
        Cow::Borrowed(text)
    }
}

pub(super) struct Row {
    number: usize,
    start: usize,
    end: usize,
}

fn reader(text: &str, delimiter: u8) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes())
}

pub(super) fn cells(path: &str, text: &str) -> Result<Vec<String>> {
    let mut record = csv::StringRecord::new();
    reader(text, delimiter(path).context("unknown table format")?).read_record(&mut record)?;
    Ok(record.iter().map(str::to_owned).collect())
}

// Count physical line breaks independently of the CSV reader's position:
// the reader may leave the LF of a CRLF terminator for the next call.
fn breaks(s: &str) -> usize {
    let bytes = s.as_bytes();
    bytes
        .iter()
        .enumerate()
        .filter(|&(i, &b)| b == b'\n' || (b == b'\r' && bytes.get(i + 1) != Some(&b'\n')))
        .count()
}

pub(super) fn for_each_record(
    source: &str,
    delimiter: u8,
    mut emit: impl FnMut(Option<Row>, &str) -> Result<()>,
) -> Result<()> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut csv = reader(source, delimiter);
    let mut record = csv::StringRecord::new();
    let mut offset = 0;
    let mut line = 1;
    let mut number = 0;
    while csv.read_record(&mut record)? {
        let end = csv.position().byte() as usize;
        let chunk = &source[offset..end];
        let body = chunk.trim_matches(['\r', '\n']);
        let leading = chunk.len() - chunk.trim_start_matches(['\r', '\n']).len();
        let start = line + breaks(&chunk[..leading]);
        let last = start + breaks(body);
        if number == 0 {
            // Header hits use the normal file snippet path, which counts from line 1.
            emit(None, &for_line_reading(&chunk[..leading + body.len()]))?;
        } else {
            emit(
                Some(Row {
                    number,
                    start,
                    end: last,
                }),
                body,
            )?;
        }
        number += 1;
        line = last;
        // Include the complete separator in the next leading span.
        offset += leading + body.len();
    }
    if number == 0 {
        emit(None, "")?;
    }
    Ok(())
}

impl Row {
    pub(super) fn id(&self, path: &str) -> String {
        format!("{path}@row-{}-{}-{}", self.number, self.start, self.end)
    }

    pub(super) fn from_id(id: &str, path: &str) -> Option<Self> {
        let suffix = id.strip_prefix(path)?.strip_prefix("@row-")?;
        let mut parts = suffix.split('-');
        Some(Self {
            number: parts.next()?.parse().ok()?,
            start: parts.next()?.parse().ok()?,
            end: parts.next()?.parse().ok()?,
        })
    }

    pub(super) fn snippet(
        &self,
        body: &str,
        generator: Option<&SnippetGenerator>,
    ) -> SnippetResult {
        let is_long = body.chars().nth(MAX_SNIPPET_CHARS).is_some();
        let hit_start = if is_long {
            generator.and_then(|generator| {
                let snippet = generator.snippet(body);
                let first = snippet.highlighted().first()?;
                let last = snippet.highlighted().last()?;
                let start = body.find(snippet.fragment())? + first.start;
                let width = snippet.fragment()[first.start..last.end].chars().count();
                let context = MAX_SNIPPET_CHARS.saturating_sub(width) / 2;
                Some(
                    body[..start]
                        .char_indices()
                        .rev()
                        .take(context)
                        .last()
                        .map_or(start, |(offset, _)| offset),
                )
            })
        } else {
            None
        };
        let text: String = body[hit_start.unwrap_or(0)..]
            .chars()
            .take(MAX_SNIPPET_CHARS)
            .collect();
        SnippetResult {
            truncated: is_long,
            text,
            html: None,
            origin: if hit_start.is_some() || (!is_long && generator.is_some()) {
                SnippetOrigin::Query
            } else {
                SnippetOrigin::Preview
            },
            line_start: Some(self.start),
            line_end: Some(self.end),
        }
    }

    pub(super) fn attach(
        &self,
        hit: &mut Hit,
        body: &str,
        headers: &[String],
        generator: Option<&SnippetGenerator>,
    ) -> Result<()> {
        let snippet = self.snippet(body, generator);
        hit.snippet = snippet.text;
        hit.snippet_origin = Some(match snippet.origin {
            SnippetOrigin::Query => SearchSnippetOrigin::Query,
            SnippetOrigin::Preview => SearchSnippetOrigin::Preview,
        });
        hit.snippet_truncated = Some(snippet.truncated);
        hit.line_start = snippet.line_start;
        hit.line_end = snippet.line_end;
        let p = hit.provenance.as_mut().context("missing row provenance")?;
        p.anchor_kind = ProvenanceAnchorKind::TableRow;
        p.record_number = Some(self.number);
        p.line_start = hit.line_start;
        p.line_end = hit.line_end;
        // Never bypass the snippet budget by returning the whole row as metadata.
        if !snippet.truncated
            && headers.iter().map(|h| h.len() + 1).sum::<usize>() <= MAX_SNIPPET_CHARS
        {
            p.headers = Some(headers.to_vec());
            let values = cells(&hit.rel_path, body)?;
            let fields: BTreeMap<_, _> = headers
                .iter()
                .cloned()
                .zip(values.iter().cloned())
                .collect();
            if headers.len() == values.len()
                && fields.len() == headers.len()
                && !fields.contains_key("")
            {
                p.fields = Some(fields);
            } else {
                p.values = Some(values);
            }
        }
        if let Some(explanation) = &mut hit.retrieval_explanation {
            explanation.signals.push("table_row".into());
            explanation.summary = "Matched a logical table record.".into();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn coordinates_follow_physical_lines_and_logical_records() -> Result<()> {
        for nl in ["\r\n", "\n", "\r"] {
            let source = format!("\u{feff}{nl}name,note{nl}{nl}a,\"x{nl}y\"{nl}b,2");
            let mut rows = Vec::new();
            for_each_record(&source, b',', |row, body| {
                rows.push((row.map(|r| (r.number, r.start, r.end)), body.to_owned()));
                Ok(())
            })?;
            assert_eq!(
                rows,
                [
                    (
                        None,
                        format!("{}name,note", if nl == "\r" { "\n" } else { nl })
                    ),
                    (Some((1, 4, 5)), format!("a,\"x{nl}y\"")),
                    (Some((2, 6, 6)), "b,2".into())
                ]
            );
        }
        Ok(())
    }

    fn fixture(text: &str) -> Result<(TempDir, TempDir, Indexer)> {
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        fs::write(repo.path().join("catalog.CSV"), text)?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().into()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().into(), config)?;
        index.reindex_all_blocking()?;
        Ok((repo, state, index))
    }

    #[test]
    fn table_replacement_deletion_and_snapshots_are_repo_scoped() -> Result<()> {
        let (_other_repo, _other_state, other) = fixture("id,label\n001,otherneedle")?;
        let (_repo, _state, index) = fixture("id,label\n001,firstneedle\n002,secondneedle")?;
        let path = index.repo_root().join("catalog.CSV");
        let id = index.search("firstneedle", 5)?[0].doc_id.clone();
        assert_eq!(index.num_docs(), 1);
        assert!(other.search("firstneedle", 5)?.is_empty());
        assert!(index.search("otherneedle", 5)?.is_empty());
        assert_eq!(
            other
                .snapshot_with_snippet(&id, None, 2)?
                .unwrap()
                .1
                .unwrap()
                .text,
            "001,otherneedle"
        );
        fs::write(&path, "id,label\n001,replacementneedle")?;
        assert!(index.search("firstneedle", 5)?.is_empty());
        assert!(index.snapshot_with_snippet(&id, None, 2)?.is_none());
        index.apply_watcher_batch(vec![path.clone()])?;
        assert_eq!(index.search("replacementneedle", 5)?.len(), 1);
        assert!(index.search("secondneedle", 5)?.is_empty());
        assert_eq!(index.list_docs(0, 1)?.1, 1);
        fs::remove_file(&path)?;
        index.apply_watcher_batch(vec![path])?;
        assert_eq!(index.num_docs(), 0);
        assert_eq!(index.reader.searcher().num_docs(), 0);
        assert_eq!(other.search("otherneedle", 5)?.len(), 1);
        Ok(())
    }

    #[test]
    fn ambiguous_columns_are_positional_and_long_rows_are_bounded() -> Result<()> {
        let (_repo, _state, index) = fixture(&format!(
            "a,a\nabneedle,2\nlongneedle,{}\nshortneedle\n",
            "z".repeat(MAX_SNIPPET_CHARS)
        ))?;
        for (term, expected) in [
            ("abneedle", vec!["abneedle", "2"]),
            ("shortneedle", vec!["shortneedle"]),
        ] {
            let hit = index.search(term, 2)?.remove(0);
            let p = hit.provenance.unwrap();
            assert!(p.fields.is_none());
            assert_eq!(p.values.unwrap(), expected);
        }
        let hit = index.search("longneedle", 2)?.remove(0);
        assert_eq!(hit.snippet_truncated, Some(true));
        assert!(hit.provenance.unwrap().values.is_none());
        Ok(())
    }
}
