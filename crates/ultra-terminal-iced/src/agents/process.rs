use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;

use futures::channel::oneshot;

use super::{AgentProviderError, AgentProviderFuture};

const LOGIN_ENVIRONMENT_TIMEOUT: Duration = Duration::from_secs(4);
const LOGIN_ENVIRONMENT_BEGIN: &[u8] = b"\0ULTRA_AGENT_ENV_BEGIN\0";
const LOGIN_ENVIRONMENT_END: &[u8] = b"\0ULTRA_AGENT_ENV_END\0";

#[derive(Clone, PartialEq, Eq)]
pub struct AgentRuntimeEnvironmentSnapshot {
    variables: HashMap<OsString, OsString>,
}

impl AgentRuntimeEnvironmentSnapshot {
    fn fallback(home: &Path) -> Self {
        Self::from_variables_with_fallbacks(std::env::vars_os().collect(), home)
    }

    fn from_variables_with_fallbacks(
        mut variables: HashMap<OsString, OsString>,
        home: &Path,
    ) -> Self {
        variables
            .entry(OsString::from("HOME"))
            .or_insert_with(|| home.as_os_str().to_os_string());
        let mut search_path = variables
            .get(&OsString::from("PATH"))
            .map(std::env::split_paths)
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        append_unique_path(&mut search_path, home.join(".local/bin"));
        append_unique_path(&mut search_path, home.join(".cargo/bin"));
        append_unique_path(&mut search_path, home.join(".bun/bin"));
        append_unique_path(&mut search_path, home.join(".volta/bin"));
        append_unique_path(&mut search_path, home.join(".asdf/shims"));
        append_unique_path(&mut search_path, home.join(".local/share/mise/shims"));
        append_unique_path(&mut search_path, home.join("Library/pnpm"));
        append_nvm_paths(&mut search_path, home);
        for path in [
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/opt/homebrew/sbin"),
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/bin"),
            PathBuf::from("/usr/sbin"),
            PathBuf::from("/sbin"),
        ] {
            append_unique_path(&mut search_path, path);
        }
        if let Ok(path) = std::env::join_paths(search_path) {
            variables.insert(OsString::from("PATH"), path);
        }
        Self { variables }
    }

    pub fn resolve_executable(&self, name: &str) -> Option<PathBuf> {
        let candidate = Path::new(name);
        if candidate.components().count() > 1 {
            return is_executable_file(candidate).then(|| candidate.to_path_buf());
        }
        self.variables
            .get(&OsString::from("PATH"))
            .and_then(|path| {
                std::env::split_paths(path)
                    .map(|directory| directory.join(name))
                    .find(|path| is_executable_file(path))
            })
    }

    pub fn launch_environment(&self) -> Vec<(OsString, OsString)> {
        self.variables
            .iter()
            .filter(|(key, _)| !is_volatile_shell_variable(key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    pub fn variable(&self, key: &str) -> Option<OsString> {
        self.variables.get(&OsString::from(key)).cloned()
    }

    pub fn apply_to_command(&self, command: &mut Command) {
        command.envs(&self.variables);
    }
}

#[derive(Clone)]
pub struct AgentRuntimeEnvironment {
    state: Arc<RwLock<AgentRuntimeEnvironmentState>>,
}

#[derive(Clone)]
struct AgentRuntimeEnvironmentState {
    snapshot: AgentRuntimeEnvironmentSnapshot,
    resolving: bool,
}

impl AgentRuntimeEnvironment {
    pub fn resolving(home: &Path) -> Self {
        Self {
            state: Arc::new(RwLock::new(AgentRuntimeEnvironmentState {
                snapshot: AgentRuntimeEnvironmentSnapshot::fallback(home),
                resolving: true,
            })),
        }
    }

    pub fn ready_for_home(home: &Path) -> Self {
        Self {
            state: Arc::new(RwLock::new(AgentRuntimeEnvironmentState {
                snapshot: AgentRuntimeEnvironmentSnapshot::fallback(home),
                resolving: false,
            })),
        }
    }

    pub fn snapshot(&self) -> AgentRuntimeEnvironmentSnapshot {
        self.state
            .read()
            .expect("Agent runtime environment lock poisoned")
            .snapshot
            .clone()
    }

    pub fn apply(&self, snapshot: AgentRuntimeEnvironmentSnapshot) {
        let mut state = self
            .state
            .write()
            .expect("Agent runtime environment lock poisoned");
        state.snapshot = snapshot;
        state.resolving = false;
    }

    pub fn finish_with_fallback(&self) {
        self.state
            .write()
            .expect("Agent runtime environment lock poisoned")
            .resolving = false;
    }

    pub fn is_resolving(&self) -> bool {
        self.state
            .read()
            .expect("Agent runtime environment lock poisoned")
            .resolving
    }

    pub fn resolve_executable(&self, name: &str) -> Option<PathBuf> {
        self.snapshot().resolve_executable(name)
    }

    pub fn launch_environment(&self) -> Vec<(OsString, OsString)> {
        self.snapshot().launch_environment()
    }

    pub fn variable(&self, key: &str) -> Option<OsString> {
        self.snapshot().variable(key)
    }
}

pub fn resolve_login_shell_environment(
    home: PathBuf,
    shell: PathBuf,
) -> AgentProviderFuture<AgentRuntimeEnvironmentSnapshot> {
    blocking_provider_future(move || capture_login_shell_environment(&home, &shell))
}

fn capture_login_shell_environment(
    home: &Path,
    shell: &Path,
) -> Result<AgentRuntimeEnvironmentSnapshot, AgentProviderError> {
    let script = format!(
        "printf '\\0{}\\0'; /usr/bin/env -0; printf '\\0{}\\0'",
        String::from_utf8_lossy(&LOGIN_ENVIRONMENT_BEGIN[1..LOGIN_ENVIRONMENT_BEGIN.len() - 1]),
        String::from_utf8_lossy(&LOGIN_ENVIRONMENT_END[1..LOGIN_ENVIRONMENT_END.len() - 1]),
    );
    let output = run_command_bounded(
        shell,
        &[
            OsString::from("-i"),
            OsString::from("-l"),
            OsString::from("-c"),
            OsString::from(script),
        ],
        home,
        LOGIN_ENVIRONMENT_TIMEOUT,
    )?;
    if output.status != 0 {
        return Err(AgentProviderError::Failed(format!(
            "login shell environment exited with status {}",
            output.status
        )));
    }
    parse_login_shell_environment(&output.stdout, home)
}

fn parse_login_shell_environment(
    output: &[u8],
    home: &Path,
) -> Result<AgentRuntimeEnvironmentSnapshot, AgentProviderError> {
    let begin = find_subslice(output, LOGIN_ENVIRONMENT_BEGIN)
        .map(|index| index + LOGIN_ENVIRONMENT_BEGIN.len())
        .ok_or_else(|| {
            AgentProviderError::InvalidResponse(
                "login shell environment marker was not found".to_owned(),
            )
        })?;
    let remainder = &output[begin..];
    let end = find_subslice(remainder, LOGIN_ENVIRONMENT_END).ok_or_else(|| {
        AgentProviderError::InvalidResponse(
            "login shell environment closing marker was not found".to_owned(),
        )
    })?;
    let mut variables = HashMap::new();
    for entry in remainder[..end].split(|byte| *byte == 0) {
        if entry.is_empty() {
            continue;
        }
        let Some(separator) = entry.iter().position(|byte| *byte == b'=') else {
            continue;
        };
        let key = bytes_to_os_string(entry[..separator].to_vec());
        let value = bytes_to_os_string(entry[separator + 1..].to_vec());
        variables.insert(key, value);
    }
    if variables.is_empty() {
        return Err(AgentProviderError::InvalidResponse(
            "login shell returned no environment variables".to_owned(),
        ));
    }
    Ok(AgentRuntimeEnvironmentSnapshot::from_variables_with_fallbacks(variables, home))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(unix)]
fn bytes_to_os_string(bytes: Vec<u8>) -> OsString {
    OsString::from_vec(bytes)
}

#[cfg(not(unix))]
fn bytes_to_os_string(bytes: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&bytes).into_owned())
}

fn append_unique_path(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.contains(&path) {
        paths.push(path);
    }
}

fn is_volatile_shell_variable(key: &OsString) -> bool {
    matches!(key.to_str(), Some("PWD" | "OLDPWD" | "SHLVL" | "_"))
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn append_nvm_paths(paths: &mut Vec<PathBuf>, home: &Path) {
    let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) else {
        return;
    };
    let mut bins = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("bin"))
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    bins.sort_by(|left, right| right.cmp(left));
    for bin in bins {
        append_unique_path(paths, bin);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub fn run_command_bounded_in_environment(
    executable: &Path,
    args: &[OsString],
    cwd: &Path,
    timeout: Duration,
    environment: &AgentRuntimeEnvironmentSnapshot,
) -> Result<CommandOutput, AgentProviderError> {
    run_command_bounded_with_environment(executable, args, cwd, timeout, Some(environment))
}

pub fn run_command_bounded(
    executable: &Path,
    args: &[OsString],
    cwd: &Path,
    timeout: Duration,
) -> Result<CommandOutput, AgentProviderError> {
    run_command_bounded_with_environment(executable, args, cwd, timeout, None)
}

fn run_command_bounded_with_environment(
    executable: &Path,
    args: &[OsString],
    cwd: &Path,
    timeout: Duration,
    environment: Option<&AgentRuntimeEnvironmentSnapshot>,
) -> Result<CommandOutput, AgentProviderError> {
    let mut command = Command::new(executable);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(environment) = environment {
        environment.apply_to_command(&mut command);
        command.env("PWD", cwd);
    }
    let (mut child, owner) = ultra_terminal_core::shutdown::Owner::spawn(&mut command)?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AgentProviderError::Io("missing command stdout".to_owned()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| AgentProviderError::Io("missing command stderr".to_owned()))?;
    let stdout_reader = thread::spawn(move || {
        let mut reader = stdout;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut reader, &mut bytes).map(|_| bytes)
    });
    let stderr_reader = thread::spawn(move || {
        let mut reader = stderr;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut reader, &mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            drop(owner);
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            return Err(AgentProviderError::TimedOut {
                operation: executable.display().to_string(),
                timeout,
            });
        }
        thread::sleep(Duration::from_millis(10));
    };
    drop(owner);
    let stdout = stdout_reader
        .join()
        .map_err(|_| AgentProviderError::Io("stdout reader panicked".to_owned()))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| AgentProviderError::Io("stderr reader panicked".to_owned()))??;
    Ok(CommandOutput {
        status: status.code().unwrap_or(-1),
        stdout,
        stderr,
    })
}

pub fn blocking_provider_future<T, F>(operation: F) -> AgentProviderFuture<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, AgentProviderError> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    thread::spawn(move || {
        let _ = sender.send(operation());
    });
    Box::pin(async move {
        receiver
            .await
            .map_err(|_| AgentProviderError::Failed("provider worker stopped".to_owned()))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn bounded_runner_preserves_argv_and_output() {
        let output = run_command_bounded(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from("printf '%s' \"$1\""),
                OsString::from("sh"),
                OsString::from("agent value"),
            ],
            Path::new("/tmp"),
            Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(output.status, 0);
        assert_eq!(output.stdout, b"agent value");
    }

    #[test]
    fn bounded_runner_terminates_timed_out_processes() {
        let result = run_command_bounded(
            Path::new("/bin/sleep"),
            &[OsString::from("2")],
            Path::new("/tmp"),
            Duration::from_millis(25),
        );
        assert!(matches!(result, Err(AgentProviderError::TimedOut { .. })));
    }

    #[test]
    fn finder_fallback_resolves_user_home_homebrew_and_nvm_bins() {
        let root = tempfile::tempdir().unwrap();
        let local_bin = root.path().join(".local/bin");
        let nvm_bin = root.path().join(".nvm/versions/node/v24.15.0/bin");
        std::fs::create_dir_all(&local_bin).unwrap();
        std::fs::create_dir_all(&nvm_bin).unwrap();
        std::fs::write(local_bin.join("claude"), b"fixture").unwrap();
        std::fs::write(nvm_bin.join("gemini"), b"fixture").unwrap();
        for path in [local_bin.join("claude"), nvm_bin.join("gemini")] {
            let mut permissions = std::fs::metadata(&path).unwrap().permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).unwrap();
        }

        let environment = AgentRuntimeEnvironmentSnapshot::from_variables_with_fallbacks(
            HashMap::from([(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))]),
            root.path(),
        );

        assert_eq!(
            environment.resolve_executable("claude"),
            Some(local_bin.join("claude"))
        );
        assert_eq!(
            environment.resolve_executable("gemini"),
            Some(nvm_bin.join("gemini"))
        );
        assert!(
            std::env::split_paths(&environment.variable("PATH").unwrap())
                .any(|path| path == Path::new("/opt/homebrew/bin"))
        );
    }

    #[test]
    fn login_shell_parser_ignores_startup_noise_and_preserves_values() {
        let output = b"starship warning\n\0ULTRA_AGENT_ENV_BEGIN\0PATH=/custom/bin:/usr/bin\0TOKEN=not-logged\0\0ULTRA_AGENT_ENV_END\0trailing";
        let environment = parse_login_shell_environment(output, Path::new("/Users/test")).unwrap();
        assert_eq!(
            environment.variable("TOKEN"),
            Some(OsString::from("not-logged"))
        );
        assert_eq!(environment.resolve_executable("missing"), None);
        assert!(
            std::env::split_paths(&environment.variable("PATH").unwrap())
                .any(|path| path == Path::new("/Users/test/.local/bin"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn login_shell_capture_uses_marked_environment_without_persisting_output() {
        let root = tempfile::tempdir().unwrap();
        let shell = root.path().join("fixture-shell");
        std::fs::write(
            &shell,
            b"#!/bin/sh\nprintf 'startup noise\\n'\nAGENT_TOKEN=memory-only\nexport AGENT_TOKEN\nfor argument in \"$@\"; do command=$argument; done\nexec /bin/sh -c \"$command\"\n",
        )
        .unwrap();
        let mut permissions = std::fs::metadata(&shell).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&shell, permissions).unwrap();

        let environment = capture_login_shell_environment(root.path(), &shell).unwrap();

        assert_eq!(
            environment.variable("AGENT_TOKEN"),
            Some(OsString::from("memory-only"))
        );
        assert!(
            environment
                .launch_environment()
                .iter()
                .any(|(key, value)| key == "AGENT_TOKEN" && value == "memory-only")
        );
    }

    #[test]
    fn child_environment_drops_stale_shell_process_variables() {
        let environment = AgentRuntimeEnvironmentSnapshot::from_variables_with_fallbacks(
            HashMap::from([
                (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
                (OsString::from("PWD"), OsString::from("/stale")),
                (OsString::from("SHLVL"), OsString::from("9")),
                (OsString::from("TOKEN"), OsString::from("preserved")),
            ]),
            Path::new("/tmp"),
        );
        let variables = environment.launch_environment();
        assert!(!variables.iter().any(|(key, _)| key == "PWD"));
        assert!(!variables.iter().any(|(key, _)| key == "SHLVL"));
        assert!(
            variables
                .iter()
                .any(|(key, value)| key == "TOKEN" && value == "preserved")
        );
    }

    #[test]
    fn bounded_runner_receives_the_resolved_child_environment() {
        let environment = AgentRuntimeEnvironmentSnapshot::from_variables_with_fallbacks(
            HashMap::from([
                (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
                (
                    OsString::from("ULTRA_AGENT_ENV_TEST"),
                    OsString::from("resolved"),
                ),
            ]),
            Path::new("/tmp"),
        );
        let output = run_command_bounded_in_environment(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from("printf '%s' \"$ULTRA_AGENT_ENV_TEST\""),
            ],
            Path::new("/tmp"),
            Duration::from_secs(1),
            &environment,
        )
        .unwrap();
        assert_eq!(output.stdout, b"resolved");
    }
}
