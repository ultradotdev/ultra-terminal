mod antigravity;
mod claude;
mod codex;
mod gemini;
mod mock;
mod opencode;

use std::path::PathBuf;
use std::sync::Arc;

use super::{AgentProviderAdapter, AgentRuntimeEnvironment};

pub fn builtins(
    home: PathBuf,
    runtime_environment: AgentRuntimeEnvironment,
) -> Vec<Arc<dyn AgentProviderAdapter>> {
    vec![
        Arc::new(antigravity::AntigravityProvider::new(
            home.clone(),
            runtime_environment.clone(),
        )),
        Arc::new(claude::ClaudeCodeProvider::new(
            home.clone(),
            runtime_environment.clone(),
        )),
        Arc::new(codex::CodexProvider::new(
            home.clone(),
            runtime_environment.clone(),
        )),
        Arc::new(gemini::GeminiProvider::new(
            home.clone(),
            runtime_environment.clone(),
        )),
        Arc::new(opencode::OpenCodeProvider::new(home, runtime_environment)),
    ]
}

pub fn fixture_mock(metadata_root: PathBuf, executable: PathBuf) -> Arc<dyn AgentProviderAdapter> {
    Arc::new(mock::MockAgentProvider::new(metadata_root, executable))
}

pub fn fixture_mock_named(
    provider_id: impl Into<String>,
    display_name: impl Into<String>,
    metadata_root: PathBuf,
    executable: PathBuf,
) -> Arc<dyn AgentProviderAdapter> {
    Arc::new(mock::MockAgentProvider::named(
        provider_id,
        display_name,
        metadata_root,
        executable,
    ))
}
