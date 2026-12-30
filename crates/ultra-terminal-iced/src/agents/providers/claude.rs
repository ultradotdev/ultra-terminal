use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;
use uuid::Uuid;

use super::super::{
    AgentDiscoveryContext, AgentDiscoveryPage, AgentLaunchSpec, AgentProviderAdapter,
    AgentProviderCapabilities, AgentProviderDescriptor, AgentProviderFuture, AgentProviderId,
    AgentRuntimeEnvironment, AgentSessionKey, AgentSessionRecord, blocking_provider_future,
};

const PROVIDER_ID: &str = "claude-code";
const MAX_CATALOG_FILES: usize = 500;
const MAX_METADATA_BYTES: usize = 256 * 1024;

pub struct ClaudeCodeProvider {
    executable_name: String,
    metadata_root: PathBuf,
    environment: AgentRuntimeEnvironment,
}

impl ClaudeCodeProvider {
    pub fn new(home: PathBuf, environment: AgentRuntimeEnvironment) -> Self {
        Self {
            executable_name: "claude".to_owned(),
            metadata_root: home.join(".claude/projects"),
            environment,
        }
    }

    #[cfg(test)]
    fn with_paths(executable_name: String, metadata_root: PathBuf) -> Self {
        let environment = AgentRuntimeEnvironment::ready_for_home(
            metadata_root.parent().unwrap_or(Path::new("/")),
        );
        Self {
            executable_name,
            metadata_root,
            environment,
        }
    }
}

impl AgentProviderAdapter for ClaudeCodeProvider {
    fn descriptor(&self) -> AgentProviderDescriptor {
        let executable = self.environment.resolve_executable(&self.executable_name);
        AgentProviderDescriptor {
            id: AgentProviderId::new(PROVIDER_ID),
            display_name: "Claude Code".to_owned(),
            executable_name: self.executable_name.clone(),
            unavailable_reason: executable.is_none().then(|| {
                if self.environment.is_resolving() {
                    "Detecting the Claude Code CLI...".to_owned()
                } else {
                    "Claude Code CLI was not found in PATH".to_owned()
                }
            }),
            executable,
            capabilities: AgentProviderCapabilities {
                model_metadata: true,
                ..AgentProviderCapabilities::default()
            },
        }
    }

    fn watch_roots(&self, _project_root: &Path) -> Vec<PathBuf> {
        vec![self.metadata_root.clone()]
    }

    fn discover(&self, context: AgentDiscoveryContext) -> AgentProviderFuture<AgentDiscoveryPage> {
        let root = self.metadata_root.clone();
        blocking_provider_future(move || {
            let mut sessions = discover_sessions(&root)?;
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
            let executable = descriptor.executable.ok_or_else(|| {
                super::super::AgentProviderError::Unavailable(
                    descriptor
                        .unavailable_reason
                        .unwrap_or_else(|| "Claude Code is unavailable".to_owned()),
                )
            })?;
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
        let metadata_root = self.metadata_root.clone();
        let env = self.environment.launch_environment();
        blocking_provider_future(move || {
            let executable = descriptor.executable.ok_or_else(|| {
                super::super::AgentProviderError::Unavailable(
                    descriptor
                        .unavailable_reason
                        .unwrap_or_else(|| "Claude Code is unavailable".to_owned()),
                )
            })?;
            if !session_metadata_exists(&metadata_root, &session.key.native_id) {
                return Err(super::super::AgentProviderError::SessionUnavailable(
                    format!(
                        "Claude Code session {} is no longer available",
                        abbreviated(&session.key.native_id),
                    ),
                ));
            }
            Ok(AgentLaunchSpec {
                executable,
                args: vec![
                    OsString::from("--resume"),
                    OsString::from(&session.key.native_id),
                ],
                env,
                cwd: session.cwd,
                pending_session: Some(session.key),
            })
        })
    }
}

fn session_metadata_exists(root: &Path, native_id: &str) -> bool {
    if Uuid::parse_str(native_id).is_err() {
        return false;
    }
    let Ok(projects) = fs::read_dir(root) else {
        return false;
    };
    projects.flatten().any(|project| {
        project.file_type().is_ok_and(|kind| kind.is_dir())
            && project.path().join(format!("{native_id}.jsonl")).is_file()
    })
}

fn discover_sessions(
    root: &Path,
) -> Result<Vec<AgentSessionRecord>, super::super::AgentProviderError> {
    let mut paths = Vec::new();
    let Ok(projects) = fs::read_dir(root) else {
        return Ok(Vec::new());
    };
    for project in projects.flatten() {
        if !project.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(project.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_file())
                && entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "jsonl")
            {
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|metadata| metadata.modified().ok());
                paths.push((modified, entry.path()));
            }
        }
    }
    paths.sort_by(|left, right| right.0.cmp(&left.0));
    paths.truncate(MAX_CATALOG_FILES);
    let mut sessions = paths
        .into_iter()
        .filter_map(|(_, path)| session_from_metadata_file(&path).ok().flatten())
        .collect::<Vec<_>>();
    sessions.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
    Ok(sessions)
}

fn session_from_metadata_file(
    path: &Path,
) -> Result<Option<AgentSessionRecord>, super::super::AgentProviderError> {
    let records = read_bounded_json_lines(path)?;
    if records.is_empty() {
        return Ok(None);
    }
    let native_id = records
        .iter()
        .rev()
        .find_map(|record| string_field(record, "sessionId"))
        .or_else(|| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::to_owned)
        });
    let cwd = records
        .iter()
        .rev()
        .find_map(|record| string_field(record, "cwd"));
    let (Some(native_id), Some(cwd)) = (native_id, cwd) else {
        return Ok(None);
    };
    let title = records
        .iter()
        .rev()
        .find_map(|record| string_field(record, "customTitle"))
        .or_else(|| {
            records
                .iter()
                .rev()
                .find_map(|record| string_field(record, "slug"))
        })
        .unwrap_or_else(|| format!("Claude session {}", abbreviated(&native_id)));
    let model = records.iter().rev().find_map(|record| {
        nested_string_field(record, &["message", "model"]).or_else(|| string_field(record, "model"))
    });
    let metadata = fs::metadata(path).ok();
    let created_at_ms = records
        .iter()
        .find_map(|record| numeric_timestamp(record.get("timestamp")))
        .or_else(|| {
            metadata
                .as_ref()
                .and_then(|metadata| metadata.created().or_else(|_| metadata.modified()).ok())
                .and_then(|created| created.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
        });
    let updated_at_ms = records
        .iter()
        .rev()
        .find_map(|record| numeric_timestamp(record.get("timestamp")))
        .or_else(|| {
            metadata
                .and_then(|metadata| metadata.modified().ok())
                .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
        });
    Ok(Some(AgentSessionRecord {
        key: AgentSessionKey {
            provider: AgentProviderId::new(PROVIDER_ID),
            native_id,
        },
        title,
        cwd: PathBuf::from(cwd),
        model,
        created_at_ms,
        updated_at_ms,
        archived: false,
    }))
}

fn read_bounded_json_lines(path: &Path) -> Result<Vec<Value>, super::super::AgentProviderError> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len() as usize;
    let head_size = size.min(MAX_METADATA_BYTES / 2);
    let tail_size = size.saturating_sub(head_size).min(MAX_METADATA_BYTES / 2);
    let mut bytes = vec![0; head_size];
    file.read_exact(&mut bytes)?;
    if tail_size > 0 {
        file.seek(SeekFrom::End(-(tail_size as i64)))?;
        bytes.push(b'\n');
        let start = bytes.len();
        bytes.resize(start + tail_size, 0);
        file.read_exact(&mut bytes[start..])?;
    }
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|value| value.is_object())
        .collect())
}

fn string_field(record: &Value, field: &str) -> Option<String> {
    record
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn nested_string_field(record: &Value, fields: &[&str]) -> Option<String> {
    fields
        .iter()
        .try_fold(record, |value, field| value.get(field))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn numeric_timestamp(value: Option<&Value>) -> Option<u64> {
    value.and_then(Value::as_u64).or_else(|| {
        value
            .and_then(Value::as_f64)
            .map(|value| value.max(0.0) as u64)
    })
}

fn abbreviated(value: &str) -> &str {
    value.get(..8).unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::AgentProviderError;
    use futures::executor::block_on;

    #[test]
    fn bounded_discovery_extracts_only_session_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("session-1.jsonl"),
            concat!(
                "{\"sessionId\":\"session-1\",\"cwd\":\"/tmp/project\",\"slug\":\"First\",\"timestamp\":1}\n",
                "{\"type\":\"message\",\"transcript\":\"sensitive body\"}\n",
                "{\"sessionId\":\"session-1\",\"cwd\":\"/tmp/project/src\",\"customTitle\":\"Current title\",\"model\":\"opus\",\"timestamp\":2}\n"
            ),
        )
        .unwrap();

        let sessions = discover_sessions(temp.path()).unwrap();

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].title, "Current title");
        assert_eq!(sessions[0].cwd, PathBuf::from("/tmp/project/src"));
        assert_eq!(sessions[0].model.as_deref(), Some("opus"));
        assert_eq!(sessions[0].updated_at_ms, Some(2));
    }

    #[test]
    fn current_jsonl_shape_finds_metadata_between_endpoint_records() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("ff718a51-4a1b-41eb-a84c-66c25c357709.jsonl"),
            concat!(
                "{\"type\":\"mode\",\"sessionId\":\"ff718a51-4a1b-41eb-a84c-66c25c357709\",\"mode\":\"default\"}\n",
                "{\"type\":\"assistant\",\"sessionId\":\"ff718a51-4a1b-41eb-a84c-66c25c357709\",\"cwd\":\"/tmp/project\",\"slug\":\"Friendly greeting\",\"timestamp\":\"2026-08-10T16:53:10.175Z\",\"message\":{\"model\":\"opus\"}}\n",
                "{\"type\":\"file-history-snapshot\",\"isSnapshotUpdate\":true}\n"
            ),
        )
        .unwrap();

        let sessions = discover_sessions(temp.path()).unwrap();

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].title, "Friendly greeting");
        assert_eq!(sessions[0].cwd, PathBuf::from("/tmp/project"));
        assert_eq!(sessions[0].model.as_deref(), Some("opus"));
        assert!(sessions[0].created_at_ms.is_some());
        assert!(sessions[0].updated_at_ms.is_some());
    }

    #[test]
    fn descriptor_reports_an_isolated_fixture_executable() {
        let provider = ClaudeCodeProvider::with_paths(
            "/bin/sh".to_owned(),
            PathBuf::from("/tmp/no-claude-metadata"),
        );
        assert!(provider.descriptor().available());
    }

    #[test]
    fn resume_rejects_a_session_missing_from_the_native_store() {
        let root = tempfile::tempdir().unwrap();
        let provider =
            ClaudeCodeProvider::with_paths("/bin/sh".to_owned(), root.path().join("projects"));
        let native_id = "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890";
        let result = block_on(provider.prepare_resume(AgentSessionRecord {
            key: AgentSessionKey {
                provider: AgentProviderId::new(PROVIDER_ID),
                native_id: native_id.to_owned(),
            },
            title: "Missing session".to_owned(),
            cwd: root.path().to_path_buf(),
            model: None,
            created_at_ms: None,
            updated_at_ms: None,
            archived: false,
        }));
        assert!(matches!(
            result,
            Err(AgentProviderError::SessionUnavailable(_))
        ));
    }

    #[test]
    fn resume_uses_a_session_confirmed_by_the_native_store() {
        let root = tempfile::tempdir().unwrap();
        let metadata_root = root.path().join("projects");
        let project_root = metadata_root.join("fixture-project");
        fs::create_dir_all(&project_root).unwrap();
        let native_id = "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890";
        fs::write(project_root.join(format!("{native_id}.jsonl")), "{}\n").unwrap();
        let provider = ClaudeCodeProvider::with_paths("/bin/sh".to_owned(), metadata_root);
        let launch = block_on(provider.prepare_resume(AgentSessionRecord {
            key: AgentSessionKey {
                provider: AgentProviderId::new(PROVIDER_ID),
                native_id: native_id.to_owned(),
            },
            title: "Confirmed session".to_owned(),
            cwd: root.path().to_path_buf(),
            model: None,
            created_at_ms: None,
            updated_at_ms: None,
            archived: false,
        }))
        .unwrap();
        assert_eq!(
            launch.args,
            vec![OsString::from("--resume"), OsString::from(native_id)]
        );
    }
}
