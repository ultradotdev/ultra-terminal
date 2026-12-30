use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use uuid::Uuid;

use super::super::{
    AgentActionContext, AgentDiscoveryContext, AgentDiscoveryPage, AgentLaunchSpec,
    AgentProviderAdapter, AgentProviderCapabilities, AgentProviderDescriptor, AgentProviderError,
    AgentProviderFuture, AgentProviderId, AgentRuntimeEnvironment, AgentRuntimeEnvironmentSnapshot,
    AgentSessionKey, AgentSessionRecord, blocking_provider_future,
    run_command_bounded_in_environment,
};

const PROVIDER_ID: &str = "gemini";
const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);

pub struct GeminiProvider {
    executable_name: String,
    watch_root: PathBuf,
    environment: AgentRuntimeEnvironment,
}

impl GeminiProvider {
    pub fn new(home: PathBuf, environment: AgentRuntimeEnvironment) -> Self {
        Self {
            executable_name: "gemini".to_owned(),
            watch_root: home.join(".gemini/tmp"),
            environment,
        }
    }
}

impl AgentProviderAdapter for GeminiProvider {
    fn descriptor(&self) -> AgentProviderDescriptor {
        let executable = self.environment.resolve_executable(&self.executable_name);
        AgentProviderDescriptor {
            id: AgentProviderId::new(PROVIDER_ID),
            display_name: "Gemini".to_owned(),
            executable_name: self.executable_name.clone(),
            unavailable_reason: executable.is_none().then(|| {
                if self.environment.is_resolving() {
                    "Detecting the Gemini CLI...".to_owned()
                } else {
                    "Gemini CLI was not found in PATH".to_owned()
                }
            }),
            executable,
            capabilities: AgentProviderCapabilities {
                delete: true,
                ..AgentProviderCapabilities::default()
            },
        }
    }

    fn watch_roots(&self, _project_root: &Path) -> Vec<PathBuf> {
        vec![self.watch_root.clone()]
    }

    fn discover(&self, context: AgentDiscoveryContext) -> AgentProviderFuture<AgentDiscoveryPage> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            let output = run_command_bounded_in_environment(
                &executable,
                &[OsString::from("--list-sessions")],
                &context.project_root,
                COMMAND_TIMEOUT,
                &environment,
            )?;
            if output.status != 0 {
                return Err(AgentProviderError::Failed(command_error(&output.stderr)));
            }
            let text = String::from_utf8_lossy(&output.stdout);
            let mut sessions = parse_sessions(&text, &context.project_root);
            if let Some(query) = context.query {
                sessions.retain(|session| session.matches_query(&query));
            }
            Ok(AgentDiscoveryPage {
                sessions,
                next_cursor: None,
            })
        })
    }

    fn prepare_new(&self, cwd: PathBuf) -> AgentProviderFuture<AgentLaunchSpec> {
        let descriptor = self.descriptor();
        let env = self.environment.launch_environment();
        Box::pin(async move {
            let executable = require_executable(descriptor)?;
            let native_id = Uuid::new_v4().to_string();
            Ok(AgentLaunchSpec {
                executable,
                args: vec![OsString::from("--session-id"), OsString::from(&native_id)],
                env,
                cwd,
                pending_session: Some(AgentSessionKey {
                    provider: AgentProviderId::new(PROVIDER_ID),
                    native_id,
                }),
            })
        })
    }

    fn prepare_resume(&self, session: AgentSessionRecord) -> AgentProviderFuture<AgentLaunchSpec> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            let index = resolve_native_session_index(&executable, &session, &environment)?;
            Ok(AgentLaunchSpec {
                executable,
                args: vec![
                    OsString::from("--resume"),
                    OsString::from(index.to_string()),
                ],
                env: environment.launch_environment(),
                cwd: session.cwd,
                pending_session: Some(session.key),
            })
        })
    }

    fn delete(
        &self,
        session: AgentSessionRecord,
        _context: AgentActionContext,
    ) -> AgentProviderFuture<()> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            let index = resolve_native_session_index(&executable, &session, &environment)?;
            let output = run_command_bounded_in_environment(
                &executable,
                &[
                    OsString::from("--delete-session"),
                    OsString::from(index.to_string()),
                ],
                &session.cwd,
                COMMAND_TIMEOUT,
                &environment,
            )?;
            if output.status == 0 {
                Ok(())
            } else {
                Err(AgentProviderError::Failed(command_error(&output.stderr)))
            }
        })
    }
}

fn parse_sessions(output: &str, cwd: &Path) -> Vec<AgentSessionRecord> {
    parse_session_entries(output, cwd)
        .into_iter()
        .map(|(_, session)| session)
        .collect()
}

fn parse_session_entries(output: &str, cwd: &Path) -> Vec<(usize, AgentSessionRecord)> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (index, remainder) = line.split_once(". ")?;
            let index = index.trim().parse::<usize>().ok()?;
            let open = remainder.rfind('[')?;
            let close = remainder[open..].find(']')? + open;
            let native_id = remainder.get(open + 1..close)?.trim();
            if native_id.len() < 8
                || !native_id
                    .chars()
                    .all(|character| character.is_ascii_hexdigit() || character == '-')
            {
                return None;
            }
            let mut title = remainder[..open].trim();
            if title.ends_with(')')
                && let Some(metadata_start) = title.rfind(" (")
            {
                title = title[..metadata_start].trim();
            }
            Some((
                index,
                AgentSessionRecord {
                    key: AgentSessionKey {
                        provider: AgentProviderId::new(PROVIDER_ID),
                        native_id: native_id.to_owned(),
                    },
                    title: if title.is_empty() {
                        format!("Gemini session {}", &native_id[..8])
                    } else {
                        title.to_owned()
                    },
                    cwd: cwd.to_path_buf(),
                    model: None,
                    created_at_ms: None,
                    updated_at_ms: None,
                    archived: false,
                },
            ))
        })
        .collect()
}

fn resolve_native_session_index(
    executable: &Path,
    session: &AgentSessionRecord,
    environment: &AgentRuntimeEnvironmentSnapshot,
) -> Result<usize, AgentProviderError> {
    let output = run_command_bounded_in_environment(
        executable,
        &[OsString::from("--list-sessions")],
        &session.cwd,
        COMMAND_TIMEOUT,
        environment,
    )?;
    if output.status != 0 {
        return Err(AgentProviderError::Failed(command_error(&output.stderr)));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_session_entries(&text, &session.cwd)
        .into_iter()
        .find_map(|(index, candidate)| {
            (candidate.key.native_id == session.key.native_id).then_some(index)
        })
        .ok_or_else(|| {
            AgentProviderError::SessionUnavailable(format!(
                "Gemini session {} is no longer available",
                abbreviated(&session.key.native_id),
            ))
        })
}

fn abbreviated(value: &str) -> &str {
    value.get(..8).unwrap_or(value)
}

fn require_executable(descriptor: AgentProviderDescriptor) -> Result<PathBuf, AgentProviderError> {
    descriptor.executable.ok_or_else(|| {
        AgentProviderError::Unavailable(
            descriptor
                .unavailable_reason
                .unwrap_or_else(|| "Gemini is unavailable".to_owned()),
        )
    })
}

fn command_error(stderr: &[u8]) -> String {
    let message = String::from_utf8_lossy(stderr).trim().to_owned();
    if message.is_empty() {
        "Gemini command failed".to_owned()
    } else {
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_native_list_output_without_transcript_content() {
        let sessions = parse_sessions(
            "  1. Review parser (2 hours ago) [11111111]\n\
             2. Fix routing [22222222]\n\
             not a session\n",
            Path::new("/tmp/project"),
        );
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].key.native_id, "11111111");
        assert!(sessions[0].title.starts_with("Review parser"));
        assert_eq!(sessions[1].title, "Fix routing");
    }

    #[test]
    fn native_session_indices_are_preserved_for_resume_and_delete() {
        let sessions = parse_session_entries(
            "  3. Review parser [11111111]\n\
             8. Fix routing [22222222]\n",
            Path::new("/tmp/project"),
        );

        assert_eq!(sessions[0].0, 3);
        assert_eq!(sessions[0].1.key.native_id, "11111111");
        assert_eq!(sessions[1].0, 8);
        assert_eq!(sessions[1].1.key.native_id, "22222222");
    }
}
