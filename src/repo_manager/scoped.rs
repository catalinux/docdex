//! Request-local authorization for evidence joined across repository operations.
use crate::auth::{AuthContext, AuthRuntime, RepoAccessBinding, RepoAccessStore, RepoOperation};
use crate::error::{AppError, ERR_SCOPE_DENIED};
use crate::search::RepoContext;
use axum::http::HeaderMap;
use sha2::{Digest, Sha256};

/// Created from a successful authorization, never from a task or a cached record.
pub struct RepoScope {
    store: RepoAccessStore,
    context: AuthContext,
    repo_id: String,
    operation: RepoOperation,
    owner: [u8; 32],
}

/// Keep the producer's identity with a cached result or reference until resolution.
/// Deliberately opaque: exporting the payload requires an authorized consumer.
pub struct ScopedSource<T> {
    owner: [u8; 32],
    operation: RepoOperation,
    value: T,
}

impl RepoScope {
    pub async fn authorize(
        runtime: &AuthRuntime,
        headers: &HeaderMap,
        resolved_repo_id: &str,
        operation: RepoOperation,
    ) -> Result<Self, AppError> {
        let (context, binding) = runtime
            .authorize_repo_binding(headers, resolved_repo_id, operation)
            .await?;
        Ok(Self::from_binding(
            runtime.access_store(),
            context,
            binding,
            operation,
        ))
    }

    fn from_binding(
        store: &RepoAccessStore,
        context: AuthContext,
        binding: RepoAccessBinding,
        operation: RepoOperation,
    ) -> Self {
        let mut digest = Sha256::new();
        digest.update(b"docdex.repo.source.v1");
        for field in [
            &binding.repo_id,
            &context.issuer,
            &context.principal_id,
            &context.credential_id,
        ] {
            digest.update((field.len() as u64).to_be_bytes());
            digest.update(field.as_bytes());
        }
        Self {
            store: store.clone(),
            context,
            repo_id: binding.repo_id,
            operation,
            owner: digest.finalize().into(),
        }
    }

    pub fn repo_id(&self) -> &str {
        &self.repo_id
    }

    pub fn revalidate(&self) -> Result<(), AppError> {
        self.check_operation(self.operation)
    }

    pub(crate) fn for_operation(&self, operation: RepoOperation) -> Result<Self, AppError> {
        let binding = self
            .store
            .authorize(&self.context, &self.repo_id, operation)?;
        Ok(Self::from_binding(
            &self.store,
            self.context.clone(),
            binding,
            operation,
        ))
    }

    pub(crate) fn revalidate_all(scopes: &[Self]) -> Result<(), AppError> {
        scopes.iter().try_for_each(Self::revalidate)
    }

    pub(crate) async fn authorize_export(
        runtime: &AuthRuntime,
        headers: &HeaderMap,
        repo: &RepoContext,
        operation: RepoOperation,
    ) -> Result<Option<Self>, AppError> {
        if !repo.indexer.config().repo_encryption().is_enabled() {
            return Ok(None);
        }
        let scope = Self::authorize(runtime, headers, &repo.repo_id, operation).await?;
        scope.validate_repo(repo)?;
        if operation == RepoOperation::Admin {
            Self::validate_conversations(repo)?;
        }
        Ok(Some(scope))
    }

    fn validate_repo(&self, repo: &RepoContext) -> Result<(), AppError> {
        let producer = super::repo_fingerprint_sha256(repo.indexer.repo_root())
            .map_err(|_| source_denied())?;
        if producer != repo.repo_id || producer != self.repo_id {
            return Err(source_denied());
        }
        Ok(())
    }

    fn validate_conversations(repo: &RepoContext) -> Result<(), AppError> {
        let state = repo.indexer.state_dir();
        if repo.conversations.as_ref().is_some_and(|conversations| {
            conversations.store.path() != crate::conversations::conversation_path(state)
                || conversations.knowledge.path() != crate::knowledge::knowledge_path(state)
        }) {
            return Err(source_denied());
        }
        Ok(())
    }

    /// Validate the producers before the waterfall reads anything. Search, symbols,
    /// impact and project maps all use this indexer's root and state directory.
    pub(crate) fn resolve_chat<'r>(
        &self,
        repo: &'r RepoContext,
        include_libs: bool,
    ) -> Result<&'r RepoContext, AppError> {
        self.validate_repo(repo)?;
        if self.operation != RepoOperation::ChatContext {
            return Err(source_denied());
        }
        let state = repo.indexer.state_dir();
        if include_libs
            && repo.libs_indexer.as_ref().is_some_and(|libs| {
                libs.state_dir() != crate::libs::libs_state_dir_from_index_state_dir(state)
            })
        {
            return Err(source_denied());
        }
        if repo.memory.as_ref().is_some_and(|memory| {
            memory.repo_id != repo.repo_id
                || memory.store.path() != crate::memory::memory_path(state)
        }) {
            return Err(source_denied());
        }
        Self::validate_conversations(repo)?;
        let sources = [self.source(&repo.repo_id, repo)?];
        Ok(*self.resolve_sources(&sources)?[0])
    }

    fn check_operation(&self, operation: RepoOperation) -> Result<(), AppError> {
        self.store
            .authorize(&self.context, &self.repo_id, operation)
            .map(|_| ())
            .map_err(|_| source_denied())
    }

    pub fn cache_key(&self, domain: &str, key: &str) -> Result<String, AppError> {
        self.revalidate()?;
        let mut digest = Sha256::new();
        digest.update(self.owner);
        digest.update(self.operation.as_str());
        digest.update([0]);
        digest.update((domain.len() as u64).to_be_bytes());
        digest.update(domain);
        digest.update(key);
        Ok(hex::encode(digest.finalize()))
    }

    /// Capture provenance at production, before insertion into a cache or reference table.
    fn source<T>(&self, producer_repo_id: &str, value: T) -> Result<ScopedSource<T>, AppError> {
        if producer_repo_id != self.repo_id {
            return Err(source_denied());
        }
        Ok(ScopedSource {
            owner: self.owner,
            operation: self.operation,
            value,
        })
    }

    /// Validate the complete batch before returning any payload. A grant for the
    /// consuming operation does not imply access to every contributing operation.
    pub fn resolve_sources<'s, T>(
        &self,
        sources: &'s [ScopedSource<T>],
    ) -> Result<Vec<&'s T>, AppError> {
        let mut operations = vec![self.operation];
        for source in sources {
            if source.owner != self.owner {
                return Err(source_denied());
            }
            if !operations.contains(&source.operation) {
                operations.push(source.operation);
            }
        }
        for operation in operations {
            self.check_operation(operation)?;
        }
        Ok(sources.iter().map(|source| &source.value).collect())
    }
}

fn source_denied() -> AppError {
    AppError::new(ERR_SCOPE_DENIED, "repository source access denied")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{AuthMethod, PrincipalStatus};
    use crate::project_map::{load_project_map_for_scope, write_project_map_for_scope, ProjectMap};

    fn grant(store: &RepoAccessStore, repo: &str, user: &str, op: RepoOperation) -> RepoScope {
        let context = AuthContext {
            auth_method: AuthMethod::ExternalApiKeyIntrospection,
            issuer: "test".into(),
            subject: None,
            principal_id: user.into(),
            credential_id: format!("credential-{user}"),
            credential_fingerprint: "synthetic".into(),
            scopes: vec![],
            status: PrincipalStatus::Active,
            expires_at_ms: None,
            claims_json: None,
        };
        store
            .upsert_binding(RepoAccessBinding {
                id: format!("{repo}-{user}-{}", op.as_str()),
                repo_id: repo.into(),
                issuer: context.issuer.clone(),
                principal_type: "principal".into(),
                principal_id: user.into(),
                credential_id: None,
                required_scopes: vec![],
                allowed_operations: vec![op.as_str().into()],
                status: "active".into(),
                expires_at_ms: None,
                metadata_json: serde_json::json!({}),
            })
            .unwrap();
        let binding = store.authorize(&context, repo, op).unwrap();
        RepoScope::from_binding(store, context, binding, op)
    }

    #[test]
    fn project_maps_and_cache_keys_are_partitioned_by_repository_and_principal() {
        let temp = tempfile::tempdir().unwrap();
        let store = RepoAccessStore::open(temp.path()).unwrap();
        // Share even the backing directory to exercise isolation independently of layout.
        let state = temp.path().join("index");
        let a = grant(&store, "repo-a", "alice", RepoOperation::ChatContext);
        let b = grant(&store, "repo-b", "alice", RepoOperation::ChatContext);
        let other = grant(&store, "repo-a", "bob", RepoOperation::ChatContext);
        let map = ProjectMap {
            agent_id: "same-agent".into(),
            keywords: vec!["private-a".into()],
            generated_at_ms: 0,
            nodes: vec![],
        };
        write_project_map_for_scope(&state, &map, Some(&a)).unwrap();
        for (scope, marker) in [(&b, "private-b"), (&other, "private-bob")] {
            assert_ne!(
                a.cache_key("file", "src/lib.rs").unwrap(),
                scope.cache_key("file", "src/lib.rs").unwrap()
            );
            assert!(
                load_project_map_for_scope(&state, &map.agent_id, Some(scope))
                    .unwrap()
                    .is_none()
            );
            let mut independent = map.clone();
            independent.keywords = vec![marker.into()];
            write_project_map_for_scope(&state, &independent, Some(scope)).unwrap();
        }
        assert!(load_project_map_for_scope(&state, &map.agent_id, None)
            .unwrap()
            .is_none());
        let cached = load_project_map_for_scope(&state, &map.agent_id, Some(&a))
            .unwrap()
            .unwrap();
        assert_eq!(cached.keywords, map.keywords);
        store.delete_bindings_for_repo("repo-a").unwrap();
        assert_eq!(
            load_project_map_for_scope(&state, &map.agent_id, Some(&b))
                .unwrap()
                .unwrap()
                .keywords,
            ["private-b"]
        );
        let err = load_project_map_for_scope(&state, &map.agent_id, Some(&a)).unwrap_err();
        assert_eq!(err.code, ERR_SCOPE_DENIED);
        assert!(write_project_map_for_scope(&state, &map, Some(&a)).is_err());
        let a = grant(&store, "repo-a", "alice", RepoOperation::ChatContext);
        crate::project_map::invalidate_project_map_cache(&state).unwrap();
        assert!(load_project_map_for_scope(&state, &map.agent_id, Some(&a))
            .unwrap()
            .is_none());
    }

    #[test]
    fn mixed_references_and_revoked_operations_fail_before_export() {
        let temp = tempfile::tempdir().unwrap();
        let store = RepoAccessStore::open(temp.path()).unwrap();
        let read = grant(&store, "repo-a", "alice", RepoOperation::Open);
        let export = grant(&store, "repo-a", "alice", RepoOperation::Admin);
        let local = || read.source("repo-a", ("src/lib.rs", "private-a")).unwrap();
        assert_eq!(
            export.resolve_sources(&[local()]).unwrap(),
            vec![&("src/lib.rs", "private-a")]
        );
        assert!(read.source("repo-b", "private-b").is_err());
        for (repo, user) in [("repo-b", "alice"), ("repo-a", "bob")] {
            let foreign = grant(&store, repo, user, RepoOperation::Open);
            let mixed = [
                local(),
                foreign.source(repo, ("src/lib.rs", "private-b")).unwrap(),
            ];
            let err = export.resolve_sources(&mixed).unwrap_err();
            assert_eq!(err.code, ERR_SCOPE_DENIED);
            assert_eq!(err.message, "repository source access denied");
            assert!(err.details.is_none());
        }
        let cached = [local()];
        store.delete_bindings_for_repo("repo-a").unwrap();
        let renewed = grant(&store, "repo-a", "alice", RepoOperation::Admin);
        assert_eq!(
            renewed.resolve_sources(&cached).unwrap_err().code,
            ERR_SCOPE_DENIED
        );

        store.delete_bindings_for_repo("repo-a").unwrap();
        let _read = grant(&store, "repo-a", "alice", RepoOperation::Open);
        assert_eq!(
            renewed.resolve_sources(&cached).unwrap_err().code,
            ERR_SCOPE_DENIED
        );
    }
}
