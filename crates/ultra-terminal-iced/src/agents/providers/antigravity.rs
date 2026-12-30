use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rusqlite::{Connection, OpenFlags, params};

use super::super::{
    AgentDiscoveryContext, AgentDiscoveryPage, AgentLaunchSpec, AgentProviderAdapter,
    AgentProviderCapabilities, AgentProviderDescriptor, AgentProviderError, AgentProviderFuture,
    AgentProviderId, AgentRuntimeEnvironment, AgentSessionKey, AgentSessionRecord,
    blocking_provider_future,
};

const PROVIDER_ID: &str = "antigravity";
const MAX_SESSIONS: usize = 500;

pub struct AntigravityProvider {
    executable_name: String,
    metadata_root: PathBuf,
    summaries_db: PathBuf,
    conversations_dir: PathBuf,
    environment: AgentRuntimeEnvironment,
}

impl AntigravityProvider {
    pub fn new(home: PathBuf, environment: AgentRuntimeEnvironment) -> Self {
        let metadata_root = home.join(".gemini/antigravity-cli");
        Self {
            executable_name: "agy".to_owned(),
            summaries_db: metadata_root.join("conversation_summaries.db"),
            conversations_dir: metadata_root.join("conversations"),
            metadata_root,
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
            summaries_db: metadata_root.join("conversation_summaries.db"),
            conversations_dir: metadata_root.join("conversations"),
            metadata_root,
            environment,
        }
    }
}

impl AgentProviderAdapter for AntigravityProvider {
    fn descriptor(&self) -> AgentProviderDescriptor {
        let executable = self.environment.resolve_executable(&self.executable_name);
        AgentProviderDescriptor {
            id: AgentProviderId::new(PROVIDER_ID),
            display_name: "Antigravity".to_owned(),
            executable_name: self.executable_name.clone(),
            unavailable_reason: executable.is_none().then(|| {
                if self.environment.is_resolving() {
                    "Detecting the Google Antigravity CLI...".to_owned()
                } else {
                    "Google Antigravity CLI (`agy`) was not found in PATH".to_owned()
                }
            }),
            executable,
            capabilities: AgentProviderCapabilities::default(),
        }
    }

    fn watch_roots(&self, _project_root: &Path) -> Vec<PathBuf> {
        vec![self.metadata_root.clone()]
    }

    fn discover(&self, context: AgentDiscoveryContext) -> AgentProviderFuture<AgentDiscoveryPage> {
        let summaries_db = self.summaries_db.clone();
        let conversations_dir = self.conversations_dir.clone();
        blocking_provider_future(move || {
            let mut sessions =
                read_sessions(&summaries_db, &conversations_dir, &context.project_root)?;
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
        let summaries_db = self.summaries_db.clone();
        let conversations_dir = self.conversations_dir.clone();
        let env = self.environment.launch_environment();
        blocking_provider_future(move || {
            let executable = require_executable(descriptor)?;
            if !session_exists(&summaries_db, &conversations_dir, &session.key.native_id)? {
                return Err(AgentProviderError::SessionUnavailable(format!(
                    "Antigravity conversation {} is no longer available",
                    abbreviated(&session.key.native_id),
                )));
            }
            Ok(AgentLaunchSpec {
                executable,
                args: vec![
                    OsString::from("--conversation"),
                    OsString::from(&session.key.native_id),
                ],
                env,
                cwd: session.cwd,
                pending_session: Some(session.key),
            })
        })
    }

    fn session_from_exit_output(
        &self,
        output: &str,
        cwd: &Path,
        not_before_ms: Option<u64>,
    ) -> Option<AgentSessionKey> {
        parse_resume_conversation_id(output)
            .or_else(|| {
                latest_session_for_launch(
                    &self.summaries_db,
                    &self.conversations_dir,
                    cwd,
                    not_before_ms?,
                )
            })
            .map(|native_id| AgentSessionKey {
                provider: AgentProviderId::new(PROVIDER_ID),
                native_id,
            })
    }
}

fn read_sessions(
    summaries_database: &Path,
    conversations_dir: &Path,
    fallback_cwd: &Path,
) -> Result<Vec<AgentSessionRecord>, AgentProviderError> {
    let mut sessions = read_conversation_sessions(conversations_dir, fallback_cwd)?
        .into_iter()
        .map(|session| (session.key.native_id.clone(), session))
        .collect::<HashMap<_, _>>();
    for summary in read_summary_sessions(summaries_database, fallback_cwd)? {
        sessions
            .entry(summary.key.native_id.clone())
            .and_modify(|session| merge_summary(session, &summary))
            .or_insert(summary);
    }
    let mut sessions = sessions.into_values().collect::<Vec<_>>();
    sessions.sort_by(|left, right| {
        right
            .updated_at_ms
            .cmp(&left.updated_at_ms)
            .then_with(|| left.key.native_id.cmp(&right.key.native_id))
    });
    sessions.truncate(MAX_SESSIONS);
    Ok(sessions)
}

fn read_summary_sessions(
    database: &Path,
    fallback_cwd: &Path,
) -> Result<Vec<AgentSessionRecord>, AgentProviderError> {
    if !database.is_file() {
        return Ok(Vec::new());
    }
    let connection = open_read_only(database)?;
    let mut statement = connection
        .prepare(
            "SELECT conversation_id, title, workspace_uris, agent_name, \
                    CAST(strftime('%s', last_modified_time) AS INTEGER) \
             FROM conversation_summaries \
             WHERE killed = 0 \
             ORDER BY last_modified_time DESC \
             LIMIT ?1",
        )
        .map_err(sql_error)?;
    let records = statement
        .query_map(params![MAX_SESSIONS as i64], |row| {
            let native_id: String = row.get(0)?;
            let title: String = row.get(1)?;
            let workspace_uris: String = row.get(2)?;
            let agent_name: String = row.get(3)?;
            let updated_seconds: Option<i64> = row.get(4)?;
            Ok((
                native_id,
                title,
                workspace_uris,
                agent_name,
                updated_seconds,
            ))
        })
        .map_err(sql_error)?;
    let mut sessions = Vec::new();
    for record in records {
        let (native_id, title, workspace_uris, agent_name, updated_seconds) =
            record.map_err(sql_error)?;
        if native_id.trim().is_empty() {
            continue;
        }
        let cwd = workspace_path(&workspace_uris).unwrap_or_else(|| fallback_cwd.to_path_buf());
        let title = if title.trim().is_empty() {
            format!("Antigravity conversation {}", abbreviated(&native_id))
        } else {
            title.trim().to_owned()
        };
        sessions.push(AgentSessionRecord {
            key: AgentSessionKey {
                provider: AgentProviderId::new(PROVIDER_ID),
                native_id,
            },
            title,
            cwd,
            model: (!agent_name.trim().is_empty()).then(|| agent_name.trim().to_owned()),
            created_at_ms: None,
            updated_at_ms: updated_seconds
                .filter(|seconds| *seconds >= 0)
                .map(|seconds| seconds as u64 * 1_000),
            archived: false,
        });
    }
    Ok(sessions)
}

fn read_conversation_sessions(
    conversations_dir: &Path,
    fallback_cwd: &Path,
) -> Result<Vec<AgentSessionRecord>, AgentProviderError> {
    let entries = match fs::read_dir(conversations_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(AgentProviderError::Io(error.to_string())),
    };
    let mut paths = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "db"))
        .collect::<Vec<_>>();
    paths.sort();
    let mut sessions = Vec::new();
    for path in paths {
        if let Ok(Some(session)) = read_conversation_session(&path, fallback_cwd) {
            sessions.push(session);
        }
    }
    Ok(sessions)
}

fn read_conversation_session(
    database: &Path,
    fallback_cwd: &Path,
) -> Result<Option<AgentSessionRecord>, AgentProviderError> {
    let connection = open_read_only(database)?;
    let native_id = connection
        .query_row(
            "SELECT cascade_id FROM trajectory_meta \
             WHERE cascade_id IS NOT NULL AND cascade_id != '' LIMIT 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .or_else(|_| {
            database
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|stem| uuid::Uuid::parse_str(stem).is_ok())
                .map(str::to_owned)
                .ok_or(rusqlite::Error::QueryReturnedNoRows)
        })
        .map_err(sql_error)?;
    if uuid::Uuid::parse_str(&native_id).is_err() {
        return Ok(None);
    }
    let metadata_blob = connection
        .query_row(
            "SELECT data FROM trajectory_metadata_blob WHERE id = 'main' LIMIT 1",
            [],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .ok();
    let cwd = metadata_blob
        .as_deref()
        .and_then(workspace_path_from_metadata_blob)
        .unwrap_or_else(|| fallback_cwd.to_path_buf());
    let metadata = fs::metadata(database).ok();
    let created_at_ms = metadata
        .as_ref()
        .and_then(|metadata| metadata.created().or_else(|_| metadata.modified()).ok())
        .and_then(|created| created.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64);
    let updated_at_ms = metadata
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64);
    Ok(Some(AgentSessionRecord {
        key: AgentSessionKey {
            provider: AgentProviderId::new(PROVIDER_ID),
            native_id: native_id.clone(),
        },
        title: format!("Antigravity conversation {}", abbreviated(&native_id)),
        cwd,
        model: None,
        created_at_ms,
        updated_at_ms,
        archived: false,
    }))
}

fn merge_summary(session: &mut AgentSessionRecord, summary: &AgentSessionRecord) {
    if !summary.title.trim().is_empty() {
        session.title = summary.title.clone();
    }
    if summary.model.is_some() {
        session.model.clone_from(&summary.model);
    }
    session.created_at_ms = summary.created_at_ms.or(session.created_at_ms);
    session.updated_at_ms = summary.updated_at_ms.max(session.updated_at_ms);
}

fn session_exists(
    summaries_database: &Path,
    conversations_dir: &Path,
    native_id: &str,
) -> Result<bool, AgentProviderError> {
    if conversation_exists(conversations_dir, native_id)? {
        return Ok(true);
    }
    if !summaries_database.is_file() {
        return Ok(false);
    }
    let connection = open_read_only(summaries_database)?;
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_summaries \
             WHERE conversation_id = ?1 AND killed = 0)",
            params![native_id],
            |row| row.get::<_, bool>(0),
        )
        .map_err(sql_error)
}

fn conversation_exists(
    conversations_dir: &Path,
    native_id: &str,
) -> Result<bool, AgentProviderError> {
    let direct = conversations_dir.join(format!("{native_id}.db"));
    if direct.is_file()
        && read_conversation_session(&direct, Path::new("/"))?
            .is_some_and(|session| session.key.native_id == native_id)
    {
        return Ok(true);
    }
    Ok(
        read_conversation_sessions(conversations_dir, Path::new("/"))?
            .iter()
            .any(|session| session.key.native_id == native_id),
    )
}

fn latest_session_for_launch(
    summaries_database: &Path,
    conversations_dir: &Path,
    cwd: &Path,
    not_before_ms: u64,
) -> Option<String> {
    let earliest_update = not_before_ms.saturating_sub(2_000);
    read_sessions(summaries_database, conversations_dir, cwd)
        .ok()?
        .into_iter()
        .filter(|session| same_path(&session.cwd, cwd))
        .filter(|session| {
            session
                .updated_at_ms
                .is_some_and(|updated| updated >= earliest_update)
        })
        .max_by_key(|session| session.updated_at_ms)
        .map(|session| session.key.native_id)
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn workspace_path_from_metadata_blob(blob: &[u8]) -> Option<PathBuf> {
    const PREFIX: &[u8] = b"file://";
    let start = blob
        .windows(PREFIX.len())
        .position(|window| window == PREFIX)?;
    let value = &blob[start..];
    let end = value
        .iter()
        .position(|byte| byte.is_ascii_control() || !byte.is_ascii())
        .unwrap_or(value.len());
    let value = std::str::from_utf8(&value[..end]).ok()?;
    workspace_path(value)
}

fn open_read_only(path: &Path) -> Result<Connection, AgentProviderError> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(sql_error)
}

fn workspace_path(value: &str) -> Option<PathBuf> {
    let candidates =
        serde_json::from_str::<Vec<String>>(value).unwrap_or_else(|_| vec![value.to_owned()]);
    candidates.into_iter().find_map(|candidate| {
        let candidate = candidate.trim();
        if candidate.is_empty() {
            return None;
        }
        let path = candidate
            .strip_prefix("file://")
            .map(percent_decode)
            .unwrap_or_else(|| candidate.to_owned());
        Some(PathBuf::from(path))
    })
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            decoded.push(high << 4 | low);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn parse_resume_conversation_id(output: &str) -> Option<String> {
    output.lines().rev().find_map(|line| {
        let words = shell_words::split(line).ok()?;
        let command_index = words.iter().position(|word| {
            Path::new(word)
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name == "agy")
        })?;
        let arguments = &words[command_index + 1..];
        for (index, argument) in arguments.iter().enumerate() {
            let native_id = if argument == "--conversation" {
                arguments.get(index + 1).map(String::as_str)
            } else {
                argument.strip_prefix("--conversation=")
            };
            if let Some(native_id) = native_id
                && uuid::Uuid::parse_str(native_id).is_ok()
            {
                return Some(native_id.to_owned());
            }
        }
        None
    })
}

fn require_executable(descriptor: AgentProviderDescriptor) -> Result<PathBuf, AgentProviderError> {
    descriptor.executable.ok_or_else(|| {
        AgentProviderError::Unavailable(
            descriptor
                .unavailable_reason
                .unwrap_or_else(|| "Antigravity is unavailable".to_owned()),
        )
    })
}

fn sql_error(error: rusqlite::Error) -> AgentProviderError {
    AgentProviderError::InvalidResponse(format!(
        "Antigravity conversation catalog is unavailable: {error}"
    ))
}

fn abbreviated(value: &str) -> &str {
    value.get(..8).unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use tempfile::TempDir;

    fn provider() -> (TempDir, AntigravityProvider) {
        let root = tempfile::tempdir().unwrap();
        let metadata_root = root.path().join(".gemini/antigravity-cli");
        std::fs::create_dir_all(metadata_root.join("conversations")).unwrap();
        let database = Connection::open(metadata_root.join("conversation_summaries.db")).unwrap();
        database
            .execute_batch(
                "CREATE TABLE conversation_summaries (
                    conversation_id TEXT PRIMARY KEY,
                    title TEXT NOT NULL DEFAULT '',
                    workspace_uris TEXT NOT NULL,
                    agent_name TEXT NOT NULL DEFAULT '',
                    last_modified_time DATETIME NOT NULL,
                    killed NUMERIC NOT NULL DEFAULT false
                );",
            )
            .unwrap();
        (
            root,
            AntigravityProvider::with_paths("/bin/sh".to_owned(), metadata_root),
        )
    }

    fn create_conversation(provider: &AntigravityProvider, native_id: &str, cwd: &Path) {
        let database_path = provider.conversations_dir.join(format!("{native_id}.db"));
        let database = Connection::open(database_path).unwrap();
        database
            .execute_batch(
                "CREATE TABLE trajectory_meta (
                    trajectory_id TEXT,
                    cascade_id TEXT,
                    trajectory_type INTEGER,
                    source INTEGER,
                    PRIMARY KEY (trajectory_id)
                );
                CREATE TABLE trajectory_metadata_blob (
                    id TEXT DEFAULT 'main',
                    data BLOB,
                    PRIMARY KEY (id)
                );",
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO trajectory_meta (
                    trajectory_id, cascade_id, trajectory_type, source
                ) VALUES (?1, ?2, 4, 17)",
                params![uuid::Uuid::new_v4().to_string(), native_id],
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO trajectory_metadata_blob (id, data) VALUES ('main', ?1)",
                params![format!("metadata\0file://{}\u{1a}other", cwd.display()).into_bytes()],
            )
            .unwrap();
    }

    #[test]
    fn discovers_bounded_metadata_without_transcripts() {
        let (root, provider) = provider();
        let database = Connection::open(&provider.summaries_db).unwrap();
        database
            .execute(
                "INSERT INTO conversation_summaries (
                    conversation_id, title, workspace_uris, agent_name,
                    last_modified_time, killed
                ) VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                params![
                    "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890",
                    "Implement auth pipeline",
                    "[\"file:///tmp/agent%20workspace\"]",
                    "default",
                    "2026-08-03 12:00:00",
                ],
            )
            .unwrap();

        let sessions = read_sessions(
            &provider.summaries_db,
            &provider.conversations_dir,
            root.path(),
        )
        .unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].title, "Implement auth pipeline");
        assert_eq!(sessions[0].cwd, PathBuf::from("/tmp/agent workspace"));
        assert_eq!(sessions[0].model.as_deref(), Some("default"));
    }

    #[test]
    fn discovers_native_conversation_databases_without_a_summary_row() {
        let (root, provider) = provider();
        let id = "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890";
        let cwd = root.path().join("workspace");
        std::fs::create_dir_all(&cwd).unwrap();
        create_conversation(&provider, id, &cwd);

        let sessions = read_sessions(
            &provider.summaries_db,
            &provider.conversations_dir,
            root.path(),
        )
        .unwrap();

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].key.native_id, id);
        assert_eq!(sessions[0].cwd, cwd);
        assert_eq!(sessions[0].title, "Antigravity conversation 9a8b7c6d");
        assert!(sessions[0].created_at_ms.is_some());
        assert!(sessions[0].updated_at_ms.is_some());
        assert!(session_exists(&provider.summaries_db, &provider.conversations_dir, id).unwrap());
    }

    #[test]
    fn summary_metadata_enriches_the_native_conversation() {
        let (root, provider) = provider();
        let id = "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890";
        let cwd = root.path().join("workspace");
        std::fs::create_dir_all(&cwd).unwrap();
        create_conversation(&provider, id, &cwd);
        let database = Connection::open(&provider.summaries_db).unwrap();
        database
            .execute(
                "INSERT INTO conversation_summaries (
                    conversation_id, title, workspace_uris, agent_name,
                    last_modified_time, killed
                ) VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                params![
                    id,
                    "Review native session discovery",
                    format!("[\"file://{}\"]", cwd.display()),
                    "default",
                    "2026-08-03 12:00:00",
                ],
            )
            .unwrap();

        let sessions = read_sessions(
            &provider.summaries_db,
            &provider.conversations_dir,
            root.path(),
        )
        .unwrap();

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].title, "Review native session discovery");
        assert_eq!(sessions[0].model.as_deref(), Some("default"));
        assert_eq!(sessions[0].cwd, cwd);
    }

    #[test]
    fn exit_binds_the_latest_native_session_from_this_launch_and_cwd() {
        let (root, provider) = provider();
        let id = "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890";
        let cwd = root.path().join("workspace");
        std::fs::create_dir_all(&cwd).unwrap();
        create_conversation(&provider, id, &cwd);

        let key = provider
            .session_from_exit_output("", &cwd, Some(0))
            .expect("new native conversation should bind on exit");
        assert_eq!(key.native_id, id);
        assert!(
            provider
                .session_from_exit_output("", &cwd, Some(u64::MAX))
                .is_none()
        );
    }

    #[test]
    fn parses_the_documented_resume_command_from_exit_output() {
        let id = "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890";
        assert_eq!(
            parse_resume_conversation_id(&format!(
                "Resume this conversation with:\nagy --conversation {id}\n"
            ))
            .as_deref(),
            Some(id),
        );
        assert_eq!(
            parse_resume_conversation_id(&format!("agy --conversation={id}")).as_deref(),
            Some(id),
        );
    }

    #[test]
    fn missing_conversation_is_not_advertised_as_resumable() {
        let (_root, provider) = provider();
        assert!(
            !session_exists(
                &provider.summaries_db,
                &provider.conversations_dir,
                "9a8b7c6d-5e4f-3a2b-1c0d-ef1234567890"
            )
            .unwrap()
        );
    }
}
