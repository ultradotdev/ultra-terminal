use std::fs;
use std::path::PathBuf;

use uuid::Uuid;

use super::super::{
    AgentActionContext, AgentDiscoveryContext, AgentDiscoveryPage, AgentLaunchSpec,
    AgentProviderAdapter, AgentProviderCapabilities, AgentProviderDescriptor, AgentProviderError,
    AgentProviderFuture, AgentProviderId, AgentSessionKey, AgentSessionRecord,
    blocking_provider_future,
};

const PROVIDER_ID: &str = "mock";
const CATALOG_FILE: &str = "sessions.json";

pub struct MockAgentProvider {
    provider_id: AgentProviderId,
    display_name: String,
    metadata_root: PathBuf,
    executable: PathBuf,
}

impl MockAgentProvider {
    pub fn new(metadata_root: PathBuf, executable: PathBuf) -> Self {
        Self::named(PROVIDER_ID, "Fixture Agent", metadata_root, executable)
    }

    pub fn named(
        provider_id: impl Into<String>,
        display_name: impl Into<String>,
        metadata_root: PathBuf,
        executable: PathBuf,
    ) -> Self {
        Self {
            provider_id: AgentProviderId::new(provider_id),
            display_name: display_name.into(),
            metadata_root,
            executable,
        }
    }

    fn read_sessions(&self) -> Result<Vec<AgentSessionRecord>, AgentProviderError> {
        let path = self.metadata_root.join(CATALOG_FILE);
        let bytes = fs::read(&path)?;
        serde_json::from_slice(&bytes).map_err(|error| {
            AgentProviderError::InvalidResponse(format!(
                "invalid mock Agent catalog {}: {error}",
                path.display()
            ))
        })
    }

    fn write_sessions(
        metadata_root: PathBuf,
        sessions: &[AgentSessionRecord],
    ) -> Result<(), AgentProviderError> {
        fs::create_dir_all(&metadata_root)?;
        let path = metadata_root.join(CATALOG_FILE);
        let temporary = metadata_root.join(format!("{CATALOG_FILE}.tmp"));
        let bytes = serde_json::to_vec_pretty(sessions)
            .map_err(|error| AgentProviderError::Failed(error.to_string()))?;
        fs::write(&temporary, bytes)?;
        fs::rename(temporary, path)?;
        Ok(())
    }

    fn launch_spec(&self, cwd: PathBuf, mode: &str, session: AgentSessionKey) -> AgentLaunchSpec {
        AgentLaunchSpec {
            executable: self.executable.clone(),
            args: vec![mode.into(), session.native_id.clone().into()],
            env: vec![
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
            ],
            cwd,
            pending_session: Some(session),
        }
    }
}

impl AgentProviderAdapter for MockAgentProvider {
    fn descriptor(&self) -> AgentProviderDescriptor {
        AgentProviderDescriptor {
            id: self.provider_id.clone(),
            display_name: self.display_name.clone(),
            executable_name: self.executable.display().to_string(),
            executable: self.executable.is_file().then(|| self.executable.clone()),
            unavailable_reason: (!self.executable.is_file()).then(|| {
                format!(
                    "fixture executable {} is missing",
                    self.executable.display()
                )
            }),
            capabilities: AgentProviderCapabilities {
                rename: true,
                archive: true,
                delete: true,
                model_metadata: true,
                pagination: false,
            },
        }
    }

    fn watch_roots(&self, _project_root: &std::path::Path) -> Vec<PathBuf> {
        vec![self.metadata_root.clone()]
    }

    fn discover(&self, context: AgentDiscoveryContext) -> AgentProviderFuture<AgentDiscoveryPage> {
        let result = self.read_sessions().map(|sessions| AgentDiscoveryPage {
            sessions: sessions
                .into_iter()
                .filter(|session| {
                    context
                        .query
                        .as_deref()
                        .is_none_or(|query| session.matches_query(query))
                })
                .collect(),
            next_cursor: None,
        });
        Box::pin(async move { result })
    }

    fn prepare_new(&self, cwd: PathBuf) -> AgentProviderFuture<AgentLaunchSpec> {
        let native_id = format!("fixture-{}", Uuid::new_v4());
        let launch = self.launch_spec(
            cwd,
            "--new",
            AgentSessionKey {
                provider: self.provider_id.clone(),
                native_id,
            },
        );
        Box::pin(async move { Ok(launch) })
    }

    fn prepare_resume(&self, session: AgentSessionRecord) -> AgentProviderFuture<AgentLaunchSpec> {
        let launch = self.launch_spec(session.cwd, "--resume", session.key);
        Box::pin(async move { Ok(launch) })
    }

    fn rename(
        &self,
        session: AgentSessionRecord,
        title: String,
        _context: AgentActionContext,
    ) -> AgentProviderFuture<AgentSessionRecord> {
        let metadata_root = self.metadata_root.clone();
        blocking_provider_future(move || {
            let path = metadata_root.join(CATALOG_FILE);
            let bytes = fs::read(&path)?;
            let mut sessions: Vec<AgentSessionRecord> = serde_json::from_slice(&bytes)
                .map_err(|error| AgentProviderError::InvalidResponse(error.to_string()))?;
            let record = sessions
                .iter_mut()
                .find(|candidate| candidate.key == session.key)
                .ok_or_else(|| AgentProviderError::Failed("mock session is missing".to_owned()))?;
            record.title = title;
            let updated = record.clone();
            Self::write_sessions(metadata_root, &sessions)?;
            Ok(updated)
        })
    }

    fn archive(
        &self,
        session: AgentSessionRecord,
        _context: AgentActionContext,
    ) -> AgentProviderFuture<()> {
        let metadata_root = self.metadata_root.clone();
        blocking_provider_future(move || {
            let path = metadata_root.join(CATALOG_FILE);
            let bytes = fs::read(&path)?;
            let mut sessions: Vec<AgentSessionRecord> = serde_json::from_slice(&bytes)
                .map_err(|error| AgentProviderError::InvalidResponse(error.to_string()))?;
            let record = sessions
                .iter_mut()
                .find(|candidate| candidate.key == session.key)
                .ok_or_else(|| AgentProviderError::Failed("mock session is missing".to_owned()))?;
            record.archived = true;
            Self::write_sessions(metadata_root, &sessions)
        })
    }

    fn delete(
        &self,
        session: AgentSessionRecord,
        _context: AgentActionContext,
    ) -> AgentProviderFuture<()> {
        let metadata_root = self.metadata_root.clone();
        blocking_provider_future(move || {
            let path = metadata_root.join(CATALOG_FILE);
            let bytes = fs::read(&path)?;
            let mut sessions: Vec<AgentSessionRecord> = serde_json::from_slice(&bytes)
                .map_err(|error| AgentProviderError::InvalidResponse(error.to_string()))?;
            sessions.retain(|candidate| candidate.key != session.key);
            Self::write_sessions(metadata_root, &sessions)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use futures::executor::block_on;

    use super::*;

    fn record(root: &std::path::Path) -> AgentSessionRecord {
        AgentSessionRecord {
            key: AgentSessionKey {
                provider: AgentProviderId::new(PROVIDER_ID),
                native_id: "fixture-session".to_owned(),
            },
            title: "Fixture session".to_owned(),
            cwd: root.to_path_buf(),
            model: Some("fixture-model".to_owned()),
            created_at_ms: Some(1),
            updated_at_ms: Some(2),
            archived: false,
        }
    }

    fn provider() -> (tempfile::TempDir, MockAgentProvider, AgentSessionRecord) {
        let root = tempfile::tempdir().unwrap();
        let executable = root.path().join("mock-agent");
        fs::write(&executable, "#!/bin/sh\nexit 0\n").unwrap();
        let metadata_root = root.path().join("metadata");
        fs::create_dir_all(&metadata_root).unwrap();
        let session = record(root.path());
        fs::write(
            metadata_root.join(CATALOG_FILE),
            serde_json::to_vec_pretty(&vec![session.clone()]).unwrap(),
        )
        .unwrap();
        (
            root,
            MockAgentProvider::new(metadata_root, executable),
            session,
        )
    }

    #[test]
    fn fixture_provider_supports_bounded_discovery_new_and_resume() {
        let (root, provider, session) = provider();

        let page = block_on(provider.discover(AgentDiscoveryContext {
            project_root: root.path().to_path_buf(),
            browse_root: root.path().to_path_buf(),
            query: Some("fixture-model".to_owned()),
            cursor: None,
        }))
        .unwrap();
        assert_eq!(page.sessions, vec![session.clone()]);
        assert!(page.next_cursor.is_none());

        let new_launch = block_on(provider.prepare_new(root.path().to_path_buf())).unwrap();
        assert_eq!(new_launch.args[0], "--new");
        assert!(
            new_launch
                .pending_session
                .as_ref()
                .unwrap()
                .native_id
                .starts_with("fixture-")
        );
        let second_new_launch = block_on(provider.prepare_new(root.path().to_path_buf())).unwrap();
        assert_ne!(
            new_launch.pending_session, second_new_launch.pending_session,
            "each new Agent launch must receive an independent native identity"
        );

        let resume_launch = block_on(provider.prepare_resume(session.clone())).unwrap();
        assert_eq!(resume_launch.args[0], "--resume");
        assert_eq!(resume_launch.pending_session, Some(session.key));
    }

    #[test]
    fn fixture_provider_mutations_update_only_metadata() {
        let (root, provider, session) = provider();
        let context = AgentActionContext {
            project_root: root.path().to_path_buf(),
            cwd: root.path().to_path_buf(),
        };

        let renamed = block_on(provider.rename(
            session.clone(),
            "Renamed fixture".to_owned(),
            context.clone(),
        ))
        .unwrap();
        assert_eq!(renamed.title, "Renamed fixture");

        block_on(provider.archive(renamed.clone(), context.clone())).unwrap();
        let archived = block_on(provider.discover(AgentDiscoveryContext {
            project_root: root.path().to_path_buf(),
            browse_root: root.path().to_path_buf(),
            query: None,
            cursor: None,
        }))
        .unwrap();
        assert!(archived.sessions[0].archived);

        block_on(provider.delete(renamed, context)).unwrap();
        let remaining = block_on(provider.discover(AgentDiscoveryContext {
            project_root: root.path().to_path_buf(),
            browse_root: root.path().to_path_buf(),
            query: None,
            cursor: None,
        }))
        .unwrap();
        assert!(remaining.sessions.is_empty());
    }
}
