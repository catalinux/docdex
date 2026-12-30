//! Match function identities only across consecutive complete index publications.
use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_and_overloaded_functions_keep_only_physical_ids() -> Result<()> {
        for (path, lang, source) in [
            (
                "a.rs",
                SourceLanguage::Rust,
                "fn outer() { fn inner() -> u32 { 1 } }",
            ),
            (
                "a.vue",
                SourceLanguage::Vue,
                "<script>function outer() { function inner() { return 1 } }</script>",
            ),
            (
                "a.vue",
                SourceLanguage::Vue,
                r#"<script lang="ts">
                export function inner(x: string): string;
                export function inner(x: number): number;
                export function inner(x: any) { return x }
                export function outer() { return 2 }
            </script>"#,
            ),
        ] {
            let (symbols, contexts) = extract_symbols_for_index("repo", path, source, lang)?;
            let id = |name| &symbols.iter().find(|s| s.name == name).unwrap().symbol_id;
            assert!(!contexts.contains_key(id("inner")), "{source}");
            assert!(contexts.contains_key(id("outer")), "{source}");
        }
        Ok(())
    }

    #[test]
    fn legacy_aliases_stay_hidden_until_a_complete_rebuild() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let store = SymbolsStore::new(repo.path(), state.path())?;
        let source = "fn read() -> u32 { 1 }";
        let (symbols, contexts) =
            extract_symbols_for_index(store.repo_id(), "a.rs", source, SourceLanguage::Rust)?;
        let physical = symbols[0].symbol_id.clone();
        let payload = build_symbols_payload(
            store.repo_id(),
            "a.rs",
            symbols,
            SymbolOutcome {
                status: SymbolOutcomeStatus::Ok,
                reason: None,
                error_summary: None,
            },
        );
        store.reset()?;
        store.upsert_with_contexts("a.rs", &payload, &contexts)?;
        store.publish_lineages("", "old", false)?;
        assert!(store.resolve_alias("old", &physical)?.is_some());
        // Simulate a database written before container evidence existed.
        store.connection()?.execute_batch(
            "UPDATE symbols_meta SET value = 'old' WHERE key = 'lineage_generation';
             INSERT OR REPLACE INTO symbols_meta VALUES ('lineage_rebuild', '1');",
        )?;
        drop(store);
        let store = SymbolsStore::new(repo.path(), state.path())?;
        assert_eq!(
            store.read_symbols("a.rs")?.unwrap().symbols[0].symbol_id,
            physical
        );
        assert!(store.resolve_alias("old", &physical)?.is_none());
        store.upsert_with_contexts("a.rs", &payload, &contexts)?;
        store.publish_lineages("old", "incremental", false)?;
        assert!(store.resolve_alias("incremental", &physical)?.is_none());
        store.reset()?;
        store.upsert_with_contexts("a.rs", &payload, &contexts)?;
        store.publish_lineages("incremental", "rebuilt", false)?;
        assert!(store.resolve_alias("rebuilt", &physical)?.is_some());
        Ok(())
    }
}

// An older writer also sees a discontinuity if it reopens a v2 publication.
pub(super) const VERSION: &str = "v2";

fn publication(generation: &str) -> String {
    format!("{VERSION}:{generation}")
}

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

// The published first-line signature must describe the entire header.
fn context(source: &str, symbol: &SymbolItem, node: Node<'_>, scope: &str) -> Option<String> {
    let block = node.child_by_field_name("body")?;
    if node.has_error()
        || source.get(node.start_byte()..block.start_byte())?.trim()
            != symbol.signature.as_deref()?
    {
        return None;
    }
    let body = node_text(source, block)?;
    let inner = body.strip_prefix('{')?.strip_suffix('}')?;
    if inner.trim().is_empty() {
        return None;
    }
    Some(identity(VERSION, scope, body))
}

pub(super) fn rust_context(source: &str, symbol: &SymbolItem, node: Node<'_>) -> Option<String> {
    let mut scope = String::new();
    let mut parent = node.parent()?;
    loop {
        match parent.kind() {
            "source_file" => return context(source, symbol, node, &scope),
            "declaration_list" => {}
            "mod_item" | "trait_item" | "impl_item" => {
                let body = parent.child_by_field_name("body")?;
                let header = source.get(parent.start_byte()..body.start_byte())?.trim();
                if header.is_empty() || parent.has_error() {
                    return None;
                }
                scope.push_str(&format!("{}:{header}", header.len()));
            }
            // Nested functions and unknown containers have no stable owner.
            _ => return None,
        }
        parent = parent.parent()?;
    }
}

pub(super) fn vue_context(
    source: &str,
    tag: &str,
    symbol: &SymbolItem,
    node: Node<'_>,
) -> Option<String> {
    let parent = node.parent()?;
    let program = match parent.kind() {
        "export_statement" => parent.parent()?,
        _ => parent,
    };
    if program.kind() != "program" {
        return None;
    }
    // Keep setup, language and other script attributes in the evidence.
    context(source, symbol, node, tag)
}

pub(super) fn replace(
    conn: &Connection,
    repo_id: &str,
    file: &str,
    symbols: &[SymbolItem],
    contexts: &LineageContexts,
) -> Result<()> {
    conn.execute("DELETE FROM lineage_sources WHERE file_path = ?1", [file])?;
    let Some(language @ (SourceLanguage::Rust | SourceLanguage::Vue)) = language_for_path(file)
    else {
        return Ok(());
    };
    let mut insert = conn.prepare_cached("INSERT INTO lineage_sources VALUES (?1, ?2, ?3, ?4)")?;
    for symbol in symbols.iter().filter(|s| s.kind == "function") {
        let Some(shape) = lineage_shape(symbol) else {
            continue;
        };
        let shape = format!("{}\0{shape}", language.as_str());
        let logical = contexts
            .get(&symbol.symbol_id)
            .map(|context| identity(repo_id, &shape, context));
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
        let rebuild = tx
            .query_row(
                "DELETE FROM symbols_meta WHERE key = 'lineage_rebuild' RETURNING value",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .as_deref()
            == Some(VERSION);
        let continuous = prior == Some(publication(previous));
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
                [publication(next)],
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
                params![physical, publication(generation)],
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
