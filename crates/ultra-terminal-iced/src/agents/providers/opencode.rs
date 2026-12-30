use std::ffi::OsString;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::{
    AgentActionContext, AgentDiscoveryContext, AgentDiscoveryPage, AgentLaunchSpec,
    AgentProviderAdapter, AgentProviderCapabilities, AgentProviderDescriptor, AgentProviderError,
    AgentProviderFuture, AgentProviderId, AgentRefreshPolicy, AgentRuntimeEnvironment,
    AgentRuntimeEnvironmentSnapshot, AgentSessionKey, AgentSessionRecord, blocking_provider_future,
    run_command_bounded_in_environment,
};

const PROVIDER_ID: &str = "opencode";
const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);
const API_START_TIMEOUT: Duration = Duration::from_secs(3);
const DISCOVERY_RETRY_DELAY: Duration = Duration::from_millis(100);

pub struct OpenCodeProvider {
    executable_name: String,
    environment: AgentRuntimeEnvironment,
}

impl OpenCodeProvider {
    pub fn new(_home: PathBuf, environment: AgentRuntimeEnvironment) -> Self {
        Self {
            executable_name: "opencode".to_owned(),
            environment,
        }
    }
}

impl AgentProviderAdapter for OpenCodeProvider {
    fn descriptor(&self) -> AgentProviderDescriptor {
        let executable = self.environment.resolve_executable(&self.executable_name);
        AgentProviderDescriptor {
            id: AgentProviderId::new(PROVIDER_ID),
            display_name: "OpenCode".to_owned(),
            executable_name: self.executable_name.clone(),
            unavailable_reason: executable.is_none().then(|| {
                if self.environment.is_resolving() {
                    "Detecting the OpenCode CLI...".to_owned()
                } else {
                    "OpenCode CLI was not found in PATH".to_owned()
                }
            }),
            executable,
            capabilities: AgentProviderCapabilities {
                rename: true,
                delete: true,
                model_metadata: true,
                ..AgentProviderCapabilities::default()
            },
        }
    }

    fn refresh_policy(&self) -> AgentRefreshPolicy {
        AgentRefreshPolicy {
            running_interval: Duration::from_secs(2),
            ..AgentRefreshPolicy::default()
        }
    }

    fn discover(&self, context: AgentDiscoveryContext) -> AgentProviderFuture<AgentDiscoveryPage> {
        let descriptor = self.descriptor();
        let environment = self.environment.snapshot();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            let mut sessions =
                discover_sessions_with_retry(&executable, &context.project_root, &environment)?;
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
            Ok(AgentLaunchSpec {
                executable: require_executable(descriptor)?,
                args: Vec::new(),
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
            Ok(AgentLaunchSpec {
                executable: require_executable(descriptor)?,
                args: vec![
                    OsString::from("--session"),
                    OsString::from(&session.key.native_id),
                ],
                env,
                cwd: session.cwd,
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
            with_api(&executable, &context.cwd, &environment, |api| {
                let path = format!("/session/{}", encode_path(&session.key.native_id));
                let value = api.request("PATCH", &path, Some(json!({ "title": title })))?;
                let mut updated = session;
                updated.title = value
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or(title);
                Ok(updated)
            })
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
            with_api(&executable, &context.cwd, &environment, |api| {
                let path = format!("/session/{}", encode_path(&session.key.native_id));
                api.request("DELETE", &path, None)?;
                Ok(())
            })
        })
    }
}

fn discover_sessions_with_retry(
    executable: &Path,
    project_root: &Path,
    environment: &AgentRuntimeEnvironmentSnapshot,
) -> Result<Vec<AgentSessionRecord>, AgentProviderError> {
    match discover_sessions_once(executable, project_root, environment) {
        Ok(sessions) => Ok(sessions),
        Err(error) if should_retry_discovery(&error) => {
            thread::sleep(DISCOVERY_RETRY_DELAY);
            discover_sessions_once(executable, project_root, environment)
        }
        Err(error) => Err(error),
    }
}

fn discover_sessions_once(
    executable: &Path,
    project_root: &Path,
    environment: &AgentRuntimeEnvironmentSnapshot,
) -> Result<Vec<AgentSessionRecord>, AgentProviderError> {
    let output = run_command_bounded_in_environment(
        executable,
        &[
            OsString::from("session"),
            OsString::from("list"),
            OsString::from("--format"),
            OsString::from("json"),
        ],
        project_root,
        COMMAND_TIMEOUT,
        environment,
    )?;
    if output.status != 0 {
        return Err(AgentProviderError::Failed(command_error(&output.stderr)));
    }
    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        return Err(AgentProviderError::Transient(
            "OpenCode returned an empty session catalog".to_owned(),
        ));
    }
    parse_sessions(&output.stdout, project_root)
}

fn should_retry_discovery(error: &AgentProviderError) -> bool {
    matches!(
        error,
        AgentProviderError::Transient(_)
            | AgentProviderError::InvalidResponse(_)
            | AgentProviderError::Failed(_)
    )
}

fn parse_sessions(
    output: &[u8],
    fallback_cwd: &Path,
) -> Result<Vec<AgentSessionRecord>, AgentProviderError> {
    let value: Value = serde_json::from_slice(output)
        .map_err(|error| AgentProviderError::InvalidResponse(error.to_string()))?;
    let records = value
        .as_array()
        .or_else(|| value.get("sessions").and_then(Value::as_array))
        .cloned()
        .unwrap_or_default();
    Ok(records
        .into_iter()
        .filter_map(|record| {
            let native_id = record.get("id")?.as_str()?.trim();
            if native_id.is_empty() {
                return None;
            }
            let title = record
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("OpenCode session {}", abbreviated(native_id)));
            let cwd = record
                .get("directory")
                .or_else(|| record.get("cwd"))
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .unwrap_or_else(|| fallback_cwd.to_path_buf());
            let model = record
                .get("modelID")
                .or_else(|| record.get("model"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let times = record.get("time");
            Some(AgentSessionRecord {
                key: AgentSessionKey {
                    provider: AgentProviderId::new(PROVIDER_ID),
                    native_id: native_id.to_owned(),
                },
                title,
                cwd,
                model,
                created_at_ms: times
                    .and_then(|value| value.get("created"))
                    .or_else(|| record.get("createdAt"))
                    .or_else(|| record.get("created"))
                    .and_then(Value::as_u64),
                updated_at_ms: times
                    .and_then(|value| value.get("updated"))
                    .or_else(|| record.get("updatedAt"))
                    .or_else(|| record.get("updated"))
                    .and_then(Value::as_u64),
                archived: false,
            })
        })
        .collect())
}

struct OpenCodeApi {
    child: Child,
    _owner: ultra_terminal_core::shutdown::Owner,
    origin: String,
    authorization: String,
}

impl OpenCodeApi {
    fn start(
        executable: &Path,
        cwd: &Path,
        environment: &AgentRuntimeEnvironmentSnapshot,
    ) -> Result<Self, AgentProviderError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        drop(listener);
        let username = "ultra";
        let password = Uuid::new_v4().simple().to_string();
        let mut command = Command::new(executable);
        environment.apply_to_command(&mut command);
        command
            .args([
                "serve",
                "--hostname",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ])
            .current_dir(cwd)
            .env("OPENCODE_SERVER_USERNAME", username)
            .env("OPENCODE_SERVER_PASSWORD", &password)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command.env("PWD", cwd);
        let (child, owner) = ultra_terminal_core::shutdown::Owner::spawn(&mut command)?;
        let authorization = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"))
        );
        let mut api = Self {
            child,
            _owner: owner,
            origin: format!("http://127.0.0.1:{port}"),
            authorization,
        };
        let deadline = Instant::now() + API_START_TIMEOUT;
        loop {
            if api.request("GET", "/global/health", None).is_ok() {
                return Ok(api);
            }
            if Instant::now() >= deadline {
                let _ = api.child.kill();
                let _ = api.child.wait();
                return Err(AgentProviderError::TimedOut {
                    operation: "OpenCode loopback API startup".to_owned(),
                    timeout: API_START_TIMEOUT,
                });
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, AgentProviderError> {
        let url = format!("{}{}", self.origin, path);
        let request = ureq::request(method, &url)
            .set("Authorization", &self.authorization)
            .set("Content-Type", "application/json");
        let response = match body {
            Some(body) => request.send_json(body),
            None => request.call(),
        }
        .map_err(|error| AgentProviderError::Failed(error.to_string()))?;
        if response.status() == 204 {
            return Ok(Value::Null);
        }
        response
            .into_json()
            .map_err(|error| AgentProviderError::InvalidResponse(error.to_string()))
    }
}

impl Drop for OpenCodeApi {
    fn drop(&mut self) {
        let _ = self.request("POST", "/instance/dispose", None);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn with_api<T>(
    executable: &Path,
    cwd: &Path,
    environment: &AgentRuntimeEnvironmentSnapshot,
    operation: impl FnOnce(&OpenCodeApi) -> Result<T, AgentProviderError>,
) -> Result<T, AgentProviderError> {
    let api = OpenCodeApi::start(executable, cwd, environment)?;
    operation(&api)
}

fn require_executable(descriptor: AgentProviderDescriptor) -> Result<PathBuf, AgentProviderError> {
    descriptor.executable.ok_or_else(|| {
        AgentProviderError::Unavailable(
            descriptor
                .unavailable_reason
                .unwrap_or_else(|| "OpenCode is unavailable".to_owned()),
        )
    })
}

fn command_error(stderr: &[u8]) -> String {
    let message = String::from_utf8_lossy(stderr).trim().to_owned();
    if message.is_empty() {
        "OpenCode command failed".to_owned()
    } else {
        message
    }
}

fn abbreviated(value: &str) -> &str {
    value.get(..8).unwrap_or(value)
}

fn encode_path(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(unix)]
    fn write_executable(path: &Path, contents: &str) {
        std::fs::write(path, contents).unwrap();
        let mut permissions = std::fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn parses_native_json_catalog() {
        let sessions = parse_sessions(
            br#"[
                {
                    "id": "ses_123",
                    "title": "Refactor tests",
                    "directory": "/tmp/project",
                    "modelID": "provider/model",
                    "time": {"created": 10, "updated": 20}
                },
                {
                    "id": "ses_456",
                    "title": "Current OpenCode shape",
                    "directory": "/tmp/project",
                    "created": 30,
                    "updated": 40
                }
            ]"#,
            Path::new("/fallback"),
        )
        .unwrap();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].key.native_id, "ses_123");
        assert_eq!(sessions[0].title, "Refactor tests");
        assert_eq!(sessions[0].model.as_deref(), Some("provider/model"));
        assert_eq!(sessions[0].created_at_ms, Some(10));
        assert_eq!(sessions[0].updated_at_ms, Some(20));
        assert_eq!(sessions[1].key.native_id, "ses_456");
        assert_eq!(sessions[1].created_at_ms, Some(30));
        assert_eq!(sessions[1].updated_at_ms, Some(40));
    }

    #[test]
    fn encodes_session_ids_for_loopback_paths() {
        assert_eq!(encode_path("session/a b"), "session%2Fa%20b");
    }

    #[test]
    fn running_refresh_is_two_seconds_and_metadata_watching_is_disabled() {
        let fixture = tempfile::tempdir().unwrap();
        let provider = OpenCodeProvider::new(
            fixture.path().to_path_buf(),
            AgentRuntimeEnvironment::ready_for_home(fixture.path()),
        );
        assert_eq!(
            provider.refresh_policy().running_interval,
            Duration::from_secs(2)
        );
        assert!(provider.watch_roots(fixture.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn empty_catalog_output_is_retried_once() {
        let fixture = tempfile::tempdir().unwrap();
        let executable = fixture.path().join("opencode-test");
        let attempts = fixture.path().join("attempts");
        write_executable(
            &executable,
            &format!(
                "#!/bin/sh\ncount=0\n[ -f '{attempts}' ] && count=$(/bin/cat '{attempts}')\ncount=$((count + 1))\nprintf '%s' \"$count\" > '{attempts}'\n[ \"$count\" -eq 1 ] && exit 0\nprintf '%s' '[{{\"id\":\"ses_retry\",\"title\":\"Recovered\"}}]'\n",
                attempts = attempts.display()
            ),
        );
        let environment = AgentRuntimeEnvironment::ready_for_home(fixture.path()).snapshot();
        let sessions =
            discover_sessions_with_retry(&executable, fixture.path(), &environment).unwrap();
        assert_eq!(sessions[0].key.native_id, "ses_retry");
        assert_eq!(std::fs::read_to_string(attempts).unwrap(), "2");
    }

    #[cfg(unix)]
    #[test]
    fn repeated_invalid_catalog_output_returns_one_stable_failure() {
        let fixture = tempfile::tempdir().unwrap();
        let executable = fixture.path().join("opencode-test");
        let attempts = fixture.path().join("attempts");
        write_executable(
            &executable,
            &format!(
                "#!/bin/sh\ncount=0\n[ -f '{attempts}' ] && count=$(/bin/cat '{attempts}')\ncount=$((count + 1))\nprintf '%s' \"$count\" > '{attempts}'\nprintf '%s' '{{'\n",
                attempts = attempts.display()
            ),
        );
        let environment = AgentRuntimeEnvironment::ready_for_home(fixture.path()).snapshot();
        let error = discover_sessions_with_retry(&executable, fixture.path(), &environment)
            .expect_err("invalid JSON should remain a discovery failure");
        assert!(matches!(error, AgentProviderError::InvalidResponse(_)));
        assert_eq!(std::fs::read_to_string(attempts).unwrap(), "2");
    }

    #[cfg(unix)]
    #[test]
    fn repeated_empty_catalog_output_is_a_silent_transient_failure() {
        let fixture = tempfile::tempdir().unwrap();
        let executable = fixture.path().join("opencode-test");
        let attempts = fixture.path().join("attempts");
        write_executable(
            &executable,
            &format!(
                "#!/bin/sh\ncount=0\n[ -f '{attempts}' ] && count=$(/bin/cat '{attempts}')\ncount=$((count + 1))\nprintf '%s' \"$count\" > '{attempts}'\n",
                attempts = attempts.display()
            ),
        );
        let environment = AgentRuntimeEnvironment::ready_for_home(fixture.path()).snapshot();
        let error = discover_sessions_with_retry(&executable, fixture.path(), &environment)
            .expect_err("empty output should remain transient after one retry");
        assert!(matches!(error, AgentProviderError::Transient(_)));
        assert_eq!(std::fs::read_to_string(attempts).unwrap(), "2");
    }

    #[test]
    fn retries_only_cli_status_and_response_failures() {
        assert!(should_retry_discovery(&AgentProviderError::Failed(
            "status".to_owned()
        )));
        assert!(should_retry_discovery(&AgentProviderError::Transient(
            "empty".to_owned()
        )));
        assert!(should_retry_discovery(
            &AgentProviderError::InvalidResponse("json".to_owned())
        ));
        assert!(!should_retry_discovery(&AgentProviderError::TimedOut {
            operation: "test".to_owned(),
            timeout: Duration::from_secs(1),
        }));
        assert!(!should_retry_discovery(&AgentProviderError::Unavailable(
            "missing".to_owned()
        )));
        assert!(!should_retry_discovery(&AgentProviderError::Io(
            "broken pipe".to_owned()
        )));
    }
}
