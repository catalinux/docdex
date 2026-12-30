//! Match function identities only across consecutive complete index publications.
use super::*;

pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS lineage_sources (
            file_path TEXT NOT NULL, physical TEXT NOT NULL, shape BLOB NOT NULL, logical TEXT
         );
         CREATE INDEX IF NOT EXISTS lineage_file ON lineage_sources(file_path);
         CREATE INDEX IF NOT EXISTS lineage_shape ON lineage_sources(shape);
         CREATE TABLE IF NOT EXISTS lineage_changed (shape BLOB PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS lineage_aliases (
            physical TEXT PRIMARY KEY, shape BLOB NOT NULL, logical TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS lineage_history ON lineage_aliases(shape);
         CREATE TRIGGER IF NOT EXISTS lineage_removed AFTER DELETE ON lineage_sources
         BEGIN INSERT OR IGNORE INTO lineage_changed VALUES (OLD.shape); END;
         CREATE TRIGGER IF NOT EXISTS lineage_added AFTER INSERT ON lineage_sources
         BEGIN INSERT OR IGNORE INTO lineage_changed VALUES (NEW.shape); END;",
    )?;
    Ok(())
}

pub(super) fn identity(repo_id: &str, shape: &str, context: &str) -> String {
    let mut digest = Sha256::new();
    for part in [repo_id, shape, context] {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part.as_bytes());
    }
    format!("lineage-{}", hex::encode(digest.finalize()))
}

// Tree-sitter locations are one-based byte offsets with an exclusive end.
// Only use complete declarations with a nonempty body. A first-line signature
// alone is not enough to distinguish overloads or implementations.
fn context(source: &str, lines: &SourceLines, symbol: &SymbolItem) -> Option<String> {
    let offset = |line: u32, column: u32| {
        let start = lines.0.get(line.checked_sub(1)? as usize)?;
        start.checked_add(column.checked_sub(1)? as usize)
    };
    let r = &symbol.range;
    let declaration =
        source.get(offset(r.start_line, r.start_col)?..offset(r.end_line, r.end_col)?)?;
    let body = declaration
        .strip_prefix(symbol.signature.as_deref()?)?
        .trim();
    let inner = body.strip_prefix('{')?.strip_suffix('}')?;
    if inner.trim().is_empty() {
        return None;
    }
    Some(hex::encode(Sha256::digest(body.as_bytes())))
}

pub(super) fn replace(
    conn: &Connection,
    repo_id: &str,
    file: &str,
    symbols: &[SymbolItem],
    source: Option<&str>,
) -> Result<()> {
    conn.execute("DELETE FROM lineage_sources WHERE file_path = ?1", [file])?;
    let Some(language @ (SourceLanguage::Rust | SourceLanguage::Vue)) = language_for_path(file)
    else {
        return Ok(());
    };
    let lines = source.map(SourceLines::new);
    let mut insert = conn.prepare_cached("INSERT INTO lineage_sources VALUES (?1, ?2, ?3, ?4)")?;
    for symbol in symbols.iter().filter(|s| s.kind == "function") {
        let Some(shape) = lineage_shape(symbol) else {
            continue;
        };
        let shape = format!("{}\0{shape}", language.as_str());
        let logical = source
            .zip(lines.as_ref())
            .and_then(|(code, lines)| context(code, lines, symbol))
            .map(|body| identity(repo_id, &shape, &body));
        // Missing body evidence still counts toward ambiguity.
        insert.execute(params![
            file,
            symbol.symbol_id,
            &Sha256::digest(shape.as_bytes())[..],
            logical
        ])?;
    }
    Ok(())
}

impl SymbolsStore {
    pub(crate) fn publish_lineages(&self, previous: &str, next: &str, partial: bool) -> Result<()> {
        let mut connection = self.connection()?;
        let tx = connection.transaction()?;
        let prior: Option<String> = tx
            .query_row(
                "SELECT value FROM symbols_meta WHERE key = 'lineage_generation'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let rebuild =
            tx.execute("DELETE FROM symbols_meta WHERE key = 'lineage_rebuild'", [])? != 0;
        let continuous = prior.as_deref() == Some(previous);
        if partial || !continuous {
            tx.execute_batch(
                "DELETE FROM lineage_aliases;
                DELETE FROM symbols_meta WHERE key = 'lineage_generation';",
            )?;
        }
        // Older indexes cannot prove uniqueness until all files have been scanned.
        if !partial && (continuous || rebuild) {
            // Compare only changed shapes, once per batch. A move can arrive
            // as either delete/add or add/delete within the same publication.
            tx.execute_batch(
                "DELETE FROM lineage_aliases
                 WHERE shape IN lineage_changed AND NOT EXISTS (
                     SELECT 1 FROM lineage_sources s WHERE s.shape = lineage_aliases.shape
                     GROUP BY s.shape HAVING COUNT(*) = 1 AND MAX(s.logical) = lineage_aliases.logical
                 );
                 INSERT OR REPLACE INTO lineage_aliases (physical, shape, logical)
                 SELECT physical, shape, logical FROM lineage_sources
                 WHERE shape IN lineage_changed GROUP BY shape
                 HAVING COUNT(*) = 1 AND logical IS NOT NULL;"
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO symbols_meta VALUES ('lineage_generation', ?1)",
                [next],
            )?;
        }
        tx.execute("DELETE FROM lineage_changed", [])?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn resolve_alias(
        &self,
        generation: &str,
        physical: &str,
    ) -> Result<Option<(String, SymbolLineageMatch)>> {
        let conn = self.connection()?;
        Ok(conn
            .query_row(
                "SELECT s.file_path, s.physical, s.logical
             FROM lineage_aliases a JOIN lineage_sources s
             ON s.shape = a.shape AND s.logical = a.logical
             WHERE a.physical = ?1 AND NOT EXISTS (SELECT 1 FROM lineage_changed)
             AND (SELECT value FROM symbols_meta WHERE key = 'lineage_generation') = ?2",
                params![physical, generation],
                |r| {
                    Ok((
                        r.get(0)?,
                        SymbolLineageMatch {
                            before_symbol_id: physical.to_owned(),
                            after_symbol_id: r.get(1)?,
                            lineage_id: r.get(2)?,
                        },
                    ))
                },
            )
            .optional()?)
    }
}
