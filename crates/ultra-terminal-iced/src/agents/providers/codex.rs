use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::{
    AgentActionContext, AgentDiscoveryContext, AgentDiscoveryPage, AgentLaunchSpec,
    AgentProviderAdapter, AgentProviderCapabilities, AgentProviderDescriptor, AgentProviderError,
    AgentProviderFuture, AgentProviderId, AgentRuntimeEnvironment, AgentRuntimeEnvironmentSnapshot,
    AgentSessionKey, AgentSessionRecord, blocking_provider_future,
    run_command_bounded_in_environment,
};

const PROVIDER_ID: &str = "codex";
const APP_SERVER_TIMEOUT: Duration = Duration::from_secs(5);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);

pub struct CodexProvider {
    executable_name: String,
    watch_roots: Vec<PathBuf>,
    environment: AgentRuntimeEnvironment,
}

impl CodexProvider {
    pub fn new(home: PathBuf, environment: AgentRuntimeEnvironment) -> Self {
        Self {
            executable_name: "codex".to_owned(),
            watch_roots: vec![
                home.join(".codex/sessions"),
                home.join(".codex/archived_sessions"),
            ],
            environment,
        }
    }
}

impl AgentProviderAdapter for CodexProvider {
    fn descriptor(&self) -> AgentProviderDescriptor {
        let executable = self.environment.resolve_executable(&self.executable_name);
        AgentProviderDescriptor {
            id: AgentProviderId::new(PROVIDER_ID),
            display_name: "Codex".to_owned(),
            executable_name: self.executable_name.clone(),
            unavailable_reason: executable.is_none().then(|| {
                if self.environment.is_resolving() {
                    "Detecting the Codex CLI...".to_owned()
                } else {
                    "Codex CLI was not found in PATH".to_owned()
                }
            }),
            executable,
            capabilities: AgentProviderCapabilities {
                rename: true,
                archive: true,
                delete: true,
                model_metadata: true,
                pagination: true,
            },
        }
    }

    fn watch_roots(&self, _project_root: &Path) -> Vec<PathBuf> {
        self.watch_roots.clone()
    }

    fn discover(&self, context: AgentDiscoveryContext) -> AgentProviderFuture<AgentDiscoveryPage> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            let value = app_server_request(
                &executable,
                &context.project_root,
                &environment,
                "thread/list",
                json!({
                    "cursor": context.cursor,
                    "limit": 100,
                    "sortKey": "updated_at",
                    "sortDirection": "desc",
                    "searchTerm": context.query,
                }),
            )?;
            let sessions = value
                .get("data")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|record| normalize_thread(record, &context.project_root))
                .collect();
            Ok(AgentDiscoveryPage {
                sessions,
                next_cursor: value
                    .get("nextCursor")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
        })
    }

    fn prepare_new(&self, cwd: PathBuf) -> AgentProviderFuture<AgentLaunchSpec> {
        let descriptor = self.descriptor();
        let env = self.environment.launch_environment();
        Box::pin(async move {
            Ok(AgentLaunchSpec {
                executable: require_executable(descriptor)?,
                args: vec![OsString::from("-C"), cwd.clone().into_os_string()],
                env,
                cwd,
                pending_session: None,
            })
        })
    }

    fn prepare_resume(&self, session: AgentSessionRecord) -> AgentProviderFuture<AgentLaunchSpec> {
        let descriptor = self.descriptor();
        let env = self.environment.launch_environment();
        Box::pin(async move {
            let cwd = session.cwd.clone();
            Ok(AgentLaunchSpec {
                executable: require_executable(descriptor)?,
                args: vec![
                    OsString::from("resume"),
                    OsString::from(&session.key.native_id),
                    OsString::from("-C"),
                    cwd.clone().into_os_string(),
                ],
                env,
                cwd,
                pending_session: Some(session.key),
            })
        })
    }

    fn rename(
        &self,
        session: AgentSessionRecord,
        title: String,
        context: AgentActionContext,
    ) -> AgentProviderFuture<AgentSessionRecord> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            app_server_request(
                &executable,
                &context.project_root,
                &environment,
                "thread/name/set",
                json!({
                    "threadId": session.key.native_id,
                    "name": title,
                }),
            )?;
            let mut updated = session;
            updated.title = title;
            Ok(updated)
        })
    }

    fn archive(
        &self,
        session: AgentSessionRecord,
        context: AgentActionContext,
    ) -> AgentProviderFuture<()> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            app_server_request(
                &executable,
                &context.project_root,
                &environment,
                "thread/archive",
                json!({ "threadId": session.key.native_id }),
            )?;
            Ok(())
        })
    }

    fn delete(
        &self,
        session: AgentSessionRecord,
        context: AgentActionContext,
    ) -> AgentProviderFuture<()> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            let output = run_command_bounded_in_environment(
                &executable,
                &[
                    OsString::from("delete"),
                    OsString::from("--force"),
                    OsString::from(session.key.native_id),
                ],
                &context.cwd,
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

fn normalize_thread(record: &Value, fallback_cwd: &Path) -> Option<AgentSessionRecord> {
    let native_id = record.get("id")?.as_str()?.trim();
    if native_id.is_empty() {
        return None;
    }
    let title = record
        .get("name")
        .or_else(|| record.get("preview"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Codex session {}", abbreviated(native_id)));
    let cwd = record
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| fallback_cwd.to_path_buf());
    let archived = record
        .get("status")
        .and_then(|status| status.get("type"))
        .and_then(Value::as_str)
        .is_some_and(|status| status.eq_ignore_ascii_case("archived"));
    let created_at_ms =
        uuid_v7_timestamp_ms(native_id).or_else(|| unix_timestamp_ms(record.get("createdAt")));
    Some(AgentSessionRecord {
        key: AgentSessionKey {
            provider: AgentProviderId::new(PROVIDER_ID),
            native_id: native_id.to_owned(),
        },
        title,
        cwd,
        model: record
            .get("model")
            .or_else(|| record.get("modelProvider"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        created_at_ms,
        updated_at_ms: unix_timestamp_ms(record.get("updatedAt")),
        archived,
    })
}

fn uuid_v7_timestamp_ms(value: &str) -> Option<u64> {
    let uuid = uuid::Uuid::parse_str(value).ok()?;
    (uuid.get_version_num() == 7).then(|| {
        uuid.as_bytes()[..6]
            .iter()
            .fold(0_u64, |timestamp, byte| (timestamp << 8) | u64::from(*byte))
    })
}

fn unix_timestamp_ms(value: Option<&Value>) -> Option<u64> {
    let timestamp = value?.as_u64()?;
    if timestamp < 100_000_000_000 {
        timestamp.checked_mul(1_000)
    } else {
        Some(timestamp)
    }
}

struct AppServer {
    child: Child,
    _owner: ultra_terminal_core::shutdown::Owner,
    stdin: ChildStdin,
    responses: Receiver<Value>,
    next_id: u64,
}

impl AppServer {
    fn start(
        executable: &Path,
        cwd: &Path,
        environment: &AgentRuntimeEnvironmentSnapshot,
    ) -> Result<Self, AgentProviderError> {
        let mut command = Command::new(executable);
        command
            .args(["app-server", "--stdio"])
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        environment.apply_to_command(&mut command);
        command.env("PWD", cwd);
        let (mut child, owner) = ultra_terminal_core::shutdown::Owner::spawn(&mut command)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| AgentProviderError::Io("missing Codex app-server stdin".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AgentProviderError::Io("missing Codex app-server stdout".to_owned()))?;
        let (sender, responses) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    let _ = sender.send(value);
                }
            }
        });
        let mut server = Self {
            child,
            _owner: owner,
            stdin,
            responses,
            next_id: 1,
        };
        server.request(
            "initialize",
            json!({
                "clientInfo": {
                    "name": "ultra_terminal",
                    "title": "Ultra Terminal",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        )?;
        server.write(&json!({ "method": "initialized" }))?;
        Ok(server)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, AgentProviderError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({
            "method": method,
            "id": id,
            "params": params,
        }))?;
        let deadline = Instant::now() + APP_SERVER_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(AgentProviderError::TimedOut {
                    operation: format!("Codex app-server {method}"),
                    timeout: APP_SERVER_TIMEOUT,
                });
            }
            let response = self.responses.recv_timeout(remaining).map_err(|_| {
                AgentProviderError::TimedOut {
                    operation: format!("Codex app-server {method}"),
                    timeout: APP_SERVER_TIMEOUT,
                }
            })?;
            if response.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = response.get("error") {
                return Err(AgentProviderError::Failed(
                    error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Codex app-server request failed")
                        .to_owned(),
                ));
            }
            return Ok(response.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    fn write(&mut self, value: &Value) -> Result<(), AgentProviderError> {
        serde_json::to_writer(&mut self.stdin, value)
            .map_err(|error| AgentProviderError::Io(error.to_string()))?;
        self.stdin.write_all(b"\n")?;
        self.stdin.flush()?;
        Ok(())
    }
}

impl Drop for AppServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn app_server_request(
    executable: &Path,
    cwd: &Path,
    environment: &AgentRuntimeEnvironmentSnapshot,
    method: &str,
    params: Value,
) -> Result<Value, AgentProviderError> {
    let mut server = AppServer::start(executable, cwd, environment)?;
    server.request(method, params)
}

fn require_executable(descriptor: AgentProviderDescriptor) -> Result<PathBuf, AgentProviderError> {
    descriptor.executable.ok_or_else(|| {
        AgentProviderError::Unavailable(
            descriptor
                .unavailable_reason
                .unwrap_or_else(|| "Codex is unavailable".to_owned()),
        )
    })
}

fn command_error(stderr: &[u8]) -> String {
    let message = String::from_utf8_lossy(stderr).trim().to_owned();
    if message.is_empty() {
        "Codex command failed".to_owned()
    } else {
        message
    }
}

fn abbreviated(value: &str) -> &str {
    value.get(..8).unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_app_server_threads() {
        let record = json!({
            "id": "thread-123",
            "name": "Layer 7C",
            "cwd": "/tmp/project",
            "model": "gpt-5.6",
            "createdAt": 10,
            "updatedAt": 20,
            "status": {"type": "active"}
        });
        let session = normalize_thread(&record, Path::new("/fallback")).unwrap();
        assert_eq!(session.key.native_id, "thread-123");
        assert_eq!(session.title, "Layer 7C");
        assert_eq!(session.model.as_deref(), Some("gpt-5.6"));
        assert_eq!(session.created_at_ms, Some(10_000));
        assert_eq!(session.updated_at_ms, Some(20_000));
        assert!(!session.archived);
    }

    #[test]
    fn preserves_already_normalized_millisecond_thread_timestamps() {
        assert_eq!(
            unix_timestamp_ms(Some(&json!(1_786_380_961_123_u64))),
            Some(1_786_380_961_123)
        );
    }

    #[test]
    fn codex_uuid_v7_identity_preserves_millisecond_creation_time() {
        assert_eq!(
            uuid_v7_timestamp_ms("019fec94-2e20-76d2-af91-c44a9e7647a2"),
            Some(1_786_380_561_952)
        );
        assert_eq!(uuid_v7_timestamp_ms("thread-123"), None);
    }
}
