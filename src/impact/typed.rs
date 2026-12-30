//! Explicit v3 projection. Legacy storage and wire contracts stay at v2.
use super::*;
use crate::symbols::{AstNode, SymbolItem, SymbolOutcomeStatus, SymbolRange};
use anyhow::{ensure, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Complete,
    CompleteEmpty,
    Unsupported,
    Failed,
    Partial,
    Stale,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GraphNode {
    File {
        path: String,
        state: FileState,
        diagnostics: Option<ImpactDiagnostics>,
    },
    Symbol {
        path: String,
        symbol: SymbolItem,
    },
    Package,
    BuildTarget,
    Test,
    Contract,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Imports,
    Defines,
    References,
    Implements,
    Calls,
    Builds,
    BelongsTo,
    Tests,
    Observes,
    Legacy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Unknown,
    Syntactic,
    Ambiguous,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelationEvidence {
    pub source: String,
    pub target: String,
    pub relation: Relation,
    pub path: String,
    pub range: Option<SymbolRange>,
    pub generator: Option<String>,
    pub generation: Option<String>,
    pub resolution: Resolution,
    pub confidence: Option<f32>,
    // Only imports and legacy relations participate in the file projection.
    pub legacy_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactGraphV3 {
    pub schema: SchemaInfo,
    pub repo_id: Option<String>,
    pub worktree: Option<String>,
    pub generation: Option<String>,
    pub nodes: BTreeMap<String, GraphNode>,
    pub relations: Vec<RelationEvidence>,
}

fn file_id(path: &str) -> String {
    format!("file:{path}")
}
fn symbol_id(symbol: &SymbolItem) -> String {
    format!("symbol:{}", symbol.symbol_id)
}

impl ImpactGraphV3 {
    pub(super) fn migrate(
        repo_id: Option<String>,
        sources: impl IntoIterator<Item = String>,
        edges: Vec<ImpactGraphEdge>,
        mut diagnostics: HashMap<String, ImpactDiagnostics>,
    ) -> Self {
        let mut paths: BTreeSet<_> = sources.into_iter().collect();
        paths.extend(diagnostics.keys().cloned());
        let mut relations = Vec::with_capacity(edges.len());
        for edge in edges {
            paths.insert(edge.source.clone());
            paths.insert(edge.target.clone());
            let relation = match edge.kind.as_deref() {
                Some("import" | "require" | "include") => Relation::Imports,
                _ => Relation::Legacy,
            };
            relations.push(RelationEvidence {
                source: file_id(&edge.source),
                target: file_id(&edge.target),
                relation,
                path: edge.source,
                legacy_kind: edge.kind,
                range: None,
                generator: None,
                generation: None,
                resolution: Resolution::Unknown,
                confidence: None,
            });
        }
        let nodes = paths
            .into_iter()
            .map(|path| {
                let diagnostics = diagnostics.remove(&path);
                let state = if diagnostics
                    .as_ref()
                    .is_some_and(|d| d.unresolved_imports_total > 0)
                {
                    FileState::Partial
                } else {
                    FileState::Unknown
                };
                (
                    file_id(&path),
                    GraphNode::File {
                        path,
                        state,
                        diagnostics,
                    },
                )
            })
            .collect();
        Self {
            schema: SchemaInfo {
                name: IMPACT_GRAPH_SCHEMA_NAME.into(),
                version: 3,
                compatible: SchemaCompatibleRange { min: 3, max: 3 },
            },
            repo_id,
            worktree: None,
            generation: None,
            nodes,
            relations,
        }
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        let graph: Self = serde_json::from_slice(bytes)?;
        ensure!(
            graph.schema.name == IMPACT_GRAPH_SCHEMA_NAME
                && graph.schema.version == 3
                && graph.schema.compatible.min <= 3
                && graph.schema.compatible.max >= 3,
            "invalid v3 schema"
        );
        for edge in &graph.relations {
            ensure!(
                graph.nodes.contains_key(&edge.source) && graph.nodes.contains_key(&edge.target),
                "unknown relation endpoint"
            );
            ensure!(
                edge.confidence.is_none_or(|v| (0.0..=1.0).contains(&v)),
                "invalid confidence"
            );
            if matches!(edge.relation, Relation::Imports | Relation::Legacy) {
                for id in [&edge.source, &edge.target] {
                    ensure!(
                        matches!(graph.nodes.get(id),Some(GraphNode::File{path,..}) if *id == file_id(path)),
                        "invalid file endpoint"
                    );
                }
            }
        }
        Ok(graph)
    }

    /// Project only imports and legacy relations back to v2 file edges.
    pub fn legacy_edges(&self) -> Vec<ImpactGraphEdge> {
        self.relations
            .iter()
            .filter(|r| matches!(r.relation, Relation::Imports | Relation::Legacy))
            .filter_map(|r| {
                Some(ImpactGraphEdge {
                    source: r.source.strip_prefix("file:")?.into(),
                    target: r.target.strip_prefix("file:")?.into(),
                    kind: r.legacy_kind.clone(),
                })
            })
            .collect()
    }

    pub fn legacy_response(
        &self,
        repo_id: &str,
        root: &str,
        controls: &ImpactQueryControls,
    ) -> ImpactGraphResponseV1 {
        let diagnostics = match self.nodes.get(&file_id(root)) {
            Some(GraphNode::File { diagnostics, .. }) => diagnostics.clone(),
            _ => None,
        };
        build_impact_response(
            repo_id,
            root,
            traverse_impact(root, &self.legacy_edges(), controls),
            controls,
            diagnostics,
        )
    }

    pub(crate) fn enrich(&mut self, index: &crate::index::Indexer, path: &str) -> Result<()> {
        let state = self.extract(index, path)?;
        let file = self
            .nodes
            .entry(file_id(path))
            .or_insert_with(|| GraphNode::File {
                path: path.into(),
                state,
                diagnostics: None,
            });
        if let GraphNode::File { state: stored, .. } = file {
            if *stored != FileState::Partial
                || !matches!(state, FileState::Complete | FileState::CompleteEmpty)
            {
                *stored = state;
            }
        }
        Ok(())
    }

    fn extract(&mut self, index: &crate::index::Indexer, path: &str) -> Result<FileState> {
        let Some((source, _, _)) = index.read_verified_source(path, 8 * 1024 * 1024)? else {
            return Ok(FileState::Stale);
        };
        if language_for_path(path) == Some(SourceLanguage::Vue) {
            let (_, locations) =
                super::parser::vue_edges(index.repo_root(), index.state_dir(), path, &source);
            for edge in self
                .relations
                .iter_mut()
                .filter(|e| e.path == path && e.relation == Relation::Imports)
            {
                if let Some(range) = locations.get(&(edge.target.clone(), edge.legacy_kind.clone()))
                {
                    edge.range = Some(range.clone());
                    edge.generator = Some("vue-sfc-v1".into());
                    edge.generation = self.generation.clone();
                    edge.resolution = Resolution::Syntactic;
                }
            }
        }
        super::build::enrich(self, index.repo_root(), path);
        let (Some(symbols), Some(ast)) = (index.read_symbols(path)?, index.read_ast(path, 50_000)?)
        else {
            return Ok(FileState::Unsupported);
        };
        for outcome in [symbols.outcome.as_ref(), ast.outcome.as_ref()]
            .into_iter()
            .flatten()
        {
            match outcome.status {
                SymbolOutcomeStatus::Failed => return Ok(FileState::Failed),
                SymbolOutcomeStatus::Skipped => return Ok(FileState::Unsupported),
                SymbolOutcomeStatus::Ok => {}
            }
        }
        let file = file_id(path);
        let mut partial = ast.truncated
            || ast
                .nodes
                .iter()
                .any(|n| matches!(n.kind.as_str(), "ERROR" | "MISSING"));
        let mut names: HashMap<&str, Vec<&SymbolItem>> = HashMap::new();
        let mut by_start = HashMap::new();
        for s in &symbols.symbols {
            names.entry(&s.name).or_default().push(s);
            by_start.insert((s.range.start_line, s.range.start_col), s);
            self.nodes.insert(
                symbol_id(s),
                GraphNode::Symbol {
                    path: path.into(),
                    symbol: s.clone(),
                },
            );
            self.push(
                path,
                file.clone(),
                symbol_id(s),
                Relation::Defines,
                &s.range,
                false,
            );
        }

        // Restrict inference to syntactic candidates in this file. Keep all
        // homonyms explicitly ambiguous rather than choosing a receiver.
        let nodes: HashMap<_, _> = ast.nodes.iter().map(|n| (n.id, n)).collect();
        let parent = |node: &AstNode| node.parent_id.and_then(|id| nodes.get(&id).copied());
        let mut impl_types = HashMap::new();
        for n in &ast.nodes {
            if n.field.as_deref() == Some("type") {
                if let Some(p) = parent(n).filter(|p| p.kind == "impl_item") {
                    if let Some(name) = n.name.as_deref() {
                        impl_types.insert(p.id, name);
                    }
                }
            }
        }
        let mut budget = 50_000usize;
        for node in &ast.nodes {
            if !matches!(
                node.kind.as_str(),
                "identifier" | "type_identifier" | "field_identifier" | "property_identifier"
            ) {
                continue;
            }
            let Some(targets) = node.name.as_deref().and_then(|name| names.get(name)) else {
                continue;
            };
            let Some(p) = parent(node) else { continue };
            let field = node.field.as_deref();
            if matches!(
                field,
                Some("name" | "pattern" | "parameter" | "declarator" | "alias")
            ) {
                continue;
            }
            let mut cursor = Some(p);
            let mut remaining = 128;
            let mut owner = None;
            while let Some(ancestor) = cursor {
                if remaining == 0 {
                    partial = true;
                    break;
                }
                remaining -= 1;
                if let Some(symbol) =
                    by_start.get(&(ancestor.range.start_line, ancestor.range.start_col))
                {
                    owner = Some(symbol_id(symbol));
                    break;
                }
                cursor = parent(ancestor);
            }
            let (source, relation) = match (p.kind.as_str(), field) {
                ("impl_item", Some("trait")) => {
                    let Some([ty]) = impl_types
                        .get(&p.id)
                        .and_then(|name| names.get(name))
                        .map(Vec::as_slice)
                    else {
                        partial = true;
                        continue;
                    };
                    (symbol_id(ty), Relation::Implements)
                }
                ("call_expression" | "call", Some("function")) => {
                    (owner.unwrap_or_else(|| file.clone()), Relation::Calls)
                }
                (
                    "field_expression" | "member_expression" | "attribute",
                    Some("field" | "property" | "attribute"),
                ) if p.field.as_deref() == Some("function")
                    && parent(p).is_some_and(|call| {
                        matches!(call.kind.as_str(), "call_expression" | "call")
                    }) =>
                {
                    (owner.unwrap_or_else(|| file.clone()), Relation::Calls)
                }
                _ => (owner.unwrap_or_else(|| file.clone()), Relation::References),
            };
            if targets.len() > budget {
                partial = true;
                break;
            }
            budget -= targets.len();
            for target in targets {
                self.push(
                    path,
                    source.clone(),
                    symbol_id(target),
                    relation,
                    &node.range,
                    targets.len() > 1,
                );
            }
        }
        Ok(if partial {
            FileState::Partial
        } else if symbols.symbols.is_empty() && !self.relations.iter().any(|r| r.source == file) {
            FileState::CompleteEmpty
        } else {
            FileState::Complete
        })
    }

    fn push(
        &mut self,
        path: &str,
        source: String,
        target: String,
        relation: Relation,
        range: &SymbolRange,
        ambiguous: bool,
    ) {
        self.relations.push(RelationEvidence {
            source,
            target,
            relation,
            path: path.into(),
            range: Some(range.clone()),
            generator: Some("docdex.syntax/1".into()),
            generation: self.generation.clone(),
            resolution: if ambiguous {
                Resolution::Ambiguous
            } else {
                Resolution::Syntactic
            },
            confidence: if relation == Relation::Defines {
                Some(1.0)
            } else {
                None
            },
            legacy_kind: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn migrate_and_project_both_versions_with_cycles_limits_and_isolates() -> Result<()> {
        for version in [1, 2] {
            let state = tempfile::tempdir()?;
            let path = impact_graph_path(state.path());
            let schema = json!({"name":"docdex.impact_graph","version":version,"compatible":{"min":version,"max":version}});
            let raw = serde_json::to_vec(&json!({"schema":schema,"repo_id":"test","graphs":[
                {"schema":schema,"source":"a.ts","edges":[
                    {"source":"a.ts","target":"b.ts","kind":if version==1{"Require"}else{"require"}},
                    {"source":"b.ts","target":"a.ts","kind":"import"},
                    {"source":"b.ts","target":"c.ts","kind":"import"}],
                    "diagnostics":{"unresolvedImportsTotal":1,"unresolvedImportsSample":["dyn"]}},
                {"schema":schema,"source":"empty.ts","edges":[]}
            ]}))?;
            fs::write(&path, &raw)?;
            let store = ImpactGraphStore::new(state.path());
            let baseline = store.read_edges()?;
            let migrated = store.migrate_v3()?;
            assert!(migrated.relations.iter().all(|e| e.generator.is_none()
                && e.confidence.is_none()
                && e.generation.is_none()
                && e.relation == Relation::Imports));
            assert!(migrated.nodes.contains_key("file:empty.ts"));
            let bytes = serde_json::to_vec(&migrated)?;
            let graph = ImpactGraphV3::from_json(&bytes)?;
            assert_eq!(bytes, serde_json::to_vec(&graph)?);
            assert_eq!(baseline, graph.legacy_edges());
            assert!(!detect_cycles(&baseline).is_empty());
            for root in ["a.ts", "b.ts", "empty.ts"] {
                for (max_edges, max_depth, edge_types) in [
                    (1, 1, None),
                    (10, 4, None),
                    (2, 2, Some(HashSet::from(["require".into()]))),
                ] {
                    let controls = ImpactQueryControls {
                        max_edges,
                        max_depth,
                        edge_types,
                    };
                    let old = build_impact_response(
                        "test",
                        root,
                        traverse_impact(root, &baseline, &controls),
                        &controls,
                        store.read_diagnostics(root)?,
                    );
                    assert_eq!(
                        serde_json::to_value(old)?,
                        serde_json::to_value(graph.legacy_response("test", root, &controls))?
                    );
                }
            }
            assert_eq!(fs::read(path)?, raw);
            let mut bad = graph;
            bad.nodes.remove("file:a.ts");
            assert!(ImpactGraphV3::from_json(&serde_json::to_vec(&bad)?).is_err());
        }
        Ok(())
    }

    #[test]
    fn typed_index_separates_definitions_calls_references_and_implementations() -> Result<()> {
        use crate::index::{IndexConfig, Indexer};
        let repo = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let state = tempfile::tempdir()?;
        let source = root.join("lib.rs");
        fs::write(&source,"trait Service {}\nstruct One; struct Two;\nimpl Service for One { }\nimpl Service for Two { }\nfn helper() {}\nfn run(){ let _f = helper; helper(); }\nimpl One {fn same(&self){}}\nimpl Two {fn same(&self){}}\nfn ambiguous(x:One){ x.same(); }")?;
        fs::write(root.join("empty.rs"), "// no imports or definitions")?;
        let config = IndexConfig::with_overrides(
            &root,
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(root, config)?;
        index.reindex_all_blocking()?;
        let graph =
            index.typed_impact_graph(&["lib.rs".into(), "empty.rs".into(), "lib.rs".into()])?;
        let graph = ImpactGraphV3::from_json(&serde_json::to_vec(&graph)?)?;
        assert_eq!(
            graph.generation.as_deref(),
            Some(index.generation().id.as_str())
        );
        let count = |relation| {
            graph
                .relations
                .iter()
                .filter(|e| e.relation == relation)
                .count()
        };
        assert_eq!(count(Relation::Implements), 2, "{:#?}", graph.relations);
        assert!(count(Relation::Defines) >= 8);
        let helper = |e: &&RelationEvidence| matches!(&graph.nodes[&e.target],GraphNode::Symbol{symbol,..} if symbol.name=="helper");
        let matches = graph.relations.iter().filter(helper).collect::<Vec<_>>();
        for kind in [Relation::Defines, Relation::Calls, Relation::References] {
            let edge = matches.iter().find(|e| e.relation == kind).unwrap();
            assert!(edge.range.is_some() && edge.generator.is_some());
            assert_eq!(edge.generation, graph.generation);
            if kind != Relation::Defines {
                assert!(
                    matches!(&graph.nodes[&edge.source],GraphNode::Symbol{symbol,..} if symbol.name=="run")
                );
            }
        }
        assert_eq!(
            graph
                .relations
                .iter()
                .filter(|e| e.resolution == Resolution::Ambiguous && e.relation == Relation::Calls)
                .count(),
            2
        );
        assert!(matches!(
            graph.nodes["file:empty.rs"],
            GraphNode::File {
                state: FileState::CompleteEmpty,
                ..
            }
        ));
        assert_eq!(
            graph.legacy_edges(),
            ImpactGraphStore::new(index.state_dir()).read_edges()?
        );
        fs::write(source, "fn edited() {}")?;
        let stale = index.typed_impact_graph(&["lib.rs".into()])?;
        assert!(matches!(
            stale.nodes["file:lib.rs"],
            GraphNode::File {
                state: FileState::Stale,
                ..
            }
        ));
        assert!(!stale
            .relations
            .iter()
            .any(|e| e.relation == Relation::Calls));
        assert!(index.typed_impact_graph(&["../outside.rs".into()]).is_err());
        Ok(())
    }
}
