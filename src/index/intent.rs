use super::*;

pub(crate) fn classify(query: &str) -> (&'static str, String) {
    let normalized = query.trim().replace('\\', "/");
    let frame = normalized
        .trim_end_matches(')')
        .rsplit_once('(')
        .map_or(normalized.as_str(), |(_, tail)| tail);
    if let Some((prefix, _)) = frame
        .rsplit_once(':')
        .filter(|(_, n)| n.parse::<u32>().is_ok())
    {
        let path = prefix
            .rsplit_once(':')
            .filter(|(_, n)| n.parse::<u32>().is_ok())
            .map_or(prefix, |(p, _)| p);
        let path = path.trim().trim_start_matches("./");
        if path.contains('.') && !path.contains(':') && is_safe_rel_path(path) {
            return ("trace", path.to_owned());
        }
    }
    let path = normalized.strip_prefix("./").unwrap_or(&normalized);
    let kind = if path.contains('/') || (!path.contains(char::is_whitespace) && path.contains('.'))
    {
        "path"
    } else if path.split_whitespace().any(|w| {
        matches!(
            w.trim_end_matches(':').to_ascii_lowercase().as_str(),
            "error" | "exception" | "panic" | "traceback"
        )
    }) {
        "error"
    } else if path
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | ':'))
    {
        "symbol"
    } else {
        "description"
    };
    (kind, path.to_owned())
}

impl Indexer {
    pub(super) fn local_alias(&self, path: &str) -> Option<String> {
        if self.config.repo_encryption().is_enabled()
            || !path.contains('/')
            || !is_safe_rel_path(path)
            || path.contains(':')
        {
            return None;
        }
        for name in ["tsconfig.json", "jsconfig.json", "package.json"] {
            let file = self.repo_root.join(name);
            if !self.search_hit_allowed(name) || !file.metadata().is_ok_and(|m| m.len() <= 131072) {
                continue;
            }
            let Ok(data) = fs::read(file) else {
                continue;
            };
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&data) else {
                continue;
            };
            let mut candidates = Vec::new();
            if name == "package.json" {
                if let Some(package) = value["name"].as_str() {
                    if let Some(rest) = path.strip_prefix(package).and_then(|s| s.strip_prefix('/'))
                    {
                        candidates.extend([rest.to_owned(), format!("src/{rest}")]);
                    }
                }
            } else {
                let options = &value["compilerOptions"];
                let base = options["baseUrl"].as_str().unwrap_or(".");
                if let Some(paths) = options["paths"].as_object() {
                    let mut matches: Vec<_> = paths
                        .iter()
                        .filter_map(|(key, targets)| {
                            let prefix = key.strip_suffix('*')?;
                            Some((
                                prefix.len(),
                                path.strip_prefix(prefix)?,
                                targets.as_array()?,
                            ))
                        })
                        .collect();
                    matches.sort_by_key(|m| std::cmp::Reverse(m.0));
                    for (_, suffix, targets) in matches.into_iter().take(4) {
                        for target in targets.iter().filter_map(|t| t.as_str()).take(4) {
                            if let Some(dir) = target.strip_suffix('*') {
                                candidates.push(format!("{base}/{dir}{suffix}"));
                            }
                        }
                    }
                }
            }
            for candidate in candidates {
                let candidate = candidate.trim_start_matches("./");
                if !is_safe_rel_path(candidate) || candidate.contains([':', '\\']) {
                    continue;
                }
                for ext in ["", ".ts", ".tsx", ".js", ".jsx", "/index.ts", "/index.js"] {
                    let target = format!("{candidate}{ext}");
                    if self.indexed_stamp(&target).is_some() && self.search_hit_allowed(&target) {
                        return Some(target);
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intent_and_alias_are_repo_scoped() -> Result<()> {
        assert_eq!(
            classify(r"at foo (src\worker.ts:12:8)"),
            ("trace", "src/worker.ts".into())
        );
        assert_eq!(classify("unexpected error: failed").0, "error");
        assert_eq!(classify("read_config").0, "symbol");
        assert_eq!(classify("read config").0, "description");
        for dir in ["one", "two"] {
            let repo = tempfile::tempdir()?;
            let state = tempfile::tempdir()?;
            fs::create_dir(repo.path().join(dir))?;
            let target = format!("{dir}/worker.ts");
            fs::write(repo.path().join(&target), "export function task() {}")?;
            fs::write(
                repo.path().join("tsconfig.json"),
                format!(r#"{{"compilerOptions":{{"paths":{{"@lib/*":["./{dir}/*"]}}}}}}"#),
            )?;
            let config = IndexConfig::with_overrides(
                repo.path(),
                Some(state.path().to_path_buf()),
                vec![],
                vec![],
                true,
            )?;
            let index = Indexer::with_config(repo.path().to_path_buf(), config)?;
            index.reindex_all_blocking()?;
            for (query, reason) in [
                ("@lib/worker".to_owned(), "alias"),
                (format!("at task ({target}:1:1)"), "trace"),
                (target.clone(), "exact_path"),
            ] {
                let (hits, _) = index.search_with_mode(&query, 1, generated::Mode::On)?;
                assert_eq!(hits[0].rel_path, target);
                assert_eq!(
                    hits[0]
                        .retrieval_explanation
                        .as_ref()
                        .unwrap()
                        .reason
                        .as_deref(),
                    Some(reason)
                );
            }
        }
        Ok(())
    }
}
