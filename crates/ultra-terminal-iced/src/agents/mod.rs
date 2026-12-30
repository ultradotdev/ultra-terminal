mod process;
pub mod providers;

use std::collections::HashMap;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crossbeam_channel::Receiver;
use serde::{Deserialize, Serialize};

use crate::files::FileWatcher;

pub type AgentProviderFuture<T> =
    Pin<Box<dyn Future<Output = Result<T, AgentProviderError>> + Send + 'static>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct AgentProviderId(pub String);

impl AgentProviderId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

impl fmt::Display for AgentProviderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct AgentSessionKey {
    pub provider: AgentProviderId,
    pub native_id: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgentProviderCapabilities {
    pub rename: bool,
    pub archive: bool,
    pub delete: bool,
    pub model_metadata: bool,
    pub pagination: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentProviderDescriptor {
    pub id: AgentProviderId,
    pub display_name: String,
    pub executable_name: String,
    pub executable: Option<PathBuf>,
    pub unavailable_reason: Option<String>,
    pub capabilities: AgentProviderCapabilities,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentRefreshPolicy {
    pub pending_interval: Duration,
    pub running_interval: Duration,
    pub visible_interval: Duration,
    pub minimum_automatic_interval: Duration,
}

impl Default for AgentRefreshPolicy {
    fn default() -> Self {
        Self {
            pending_interval: Duration::from_secs(2),
            running_interval: Duration::from_secs(5),
            visible_interval: Duration::from_secs(5),
            minimum_automatic_interval: Duration::from_secs(2),
        }
    }
}

impl AgentProviderDescriptor {
    pub fn available(&self) -> bool {
        self.executable.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionRecord {
    pub key: AgentSessionKey,
    pub title: String,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub created_at_ms: Option<u64>,
    pub updated_at_ms: Option<u64>,
    pub archived: bool,
}

impl AgentSessionRecord {
    pub fn matches_query(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || self.key.provider.0.to_lowercase().contains(&query)
            || self.key.native_id.to_lowercase().contains(&query)
            || self.title.to_lowercase().contains(&query)
            || self.cwd.to_string_lossy().to_lowercase().contains(&query)
            || self
                .model
                .as_deref()
                .is_some_and(|model| model.to_lowercase().contains(&query))
    }

    pub fn fuzzy_score(&self, query: &str, extra_fields: &[&str]) -> Option<i64> {
        let cwd = self.cwd.to_string_lossy();
        [
            self.key.provider.0.as_str(),
            self.key.native_id.as_str(),
            self.title.as_str(),
            cwd.as_ref(),
            self.model.as_deref().unwrap_or_default(),
        ]
        .into_iter()
        .chain(extra_fields.iter().copied())
        .filter_map(|field| fuzzy_subsequence_score(field, query))
        .max()
    }
}

pub fn fuzzy_subsequence_score(candidate: &str, query: &str) -> Option<i64> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let candidate = candidate.to_lowercase();
    let mut score = 0i64;
    let mut previous_match = None;
    let mut search_from = 0usize;
    for query_character in query.chars() {
        let relative = candidate[search_from..]
            .char_indices()
            .find_map(|(index, character)| (character == query_character).then_some(index))?;
        let index = search_from + relative;
        if index == 0 {
            score += 80;
        }
        if index == 0
            || candidate[..index]
                .chars()
                .next_back()
                .is_some_and(|character| !character.is_alphanumeric())
        {
            score += 20;
        }
        if previous_match.is_some_and(|previous| previous + 1 == index) {
            score += 40;
        }
        score += 8;
        previous_match = Some(index);
        search_from = index + query_character.len_utf8();
    }
    Some(score - candidate.len() as i64)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRepositoryContext {
    pub root: PathBuf,
    pub branch: AgentBranchState,
    pub checkout: AgentCheckoutKind,
    pub changed_files: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentCheckoutKind {
    MainCheckout,
    LinkedWorktree { common_root: PathBuf },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentBranchState {
    Named(String),
    Detached(String),
}

pub fn canonical_path_is_within(path: &Path, root: &Path) -> bool {
    canonical_or_original(path).starts_with(canonical_or_original(root))
}

pub fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Clone, Debug)]
pub struct AgentDiscoveryContext {
    pub project_root: PathBuf,
    pub browse_root: PathBuf,
    pub query: Option<String>,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentDiscoveryPage {
    pub sessions: Vec<AgentSessionRecord>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentLaunchSpec {
    pub executable: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub cwd: PathBuf,
    pub pending_session: Option<AgentSessionKey>,
}

#[derive(Clone, Debug)]
pub struct AgentActionContext {
    pub project_root: PathBuf,
    pub cwd: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentProviderError {
    Unavailable(String),
    Transient(String),
    SessionUnavailable(String),
    Unsupported(&'static str),
    TimedOut {
        operation: String,
        timeout: Duration,
    },
    InvalidResponse(String),
    Io(String),
    Failed(String),
}

impl fmt::Display for AgentProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(reason) => write!(formatter, "provider unavailable: {reason}"),
            Self::Transient(message) => formatter.write_str(message),
            Self::SessionUnavailable(message) => formatter.write_str(message),
            Self::Unsupported(operation) => write!(formatter, "{operation} is not supported"),
            Self::TimedOut { operation, timeout } => {
                write!(
                    formatter,
                    "{operation} timed out after {} ms",
                    timeout.as_millis()
                )
            }
            Self::InvalidResponse(message) => formatter.write_str(message),
            Self::Io(message) => formatter.write_str(message),
            Self::Failed(message) => formatter.write_str(message),
        }
    }
}

impl Error for AgentProviderError {}

impl From<std::io::Error> for AgentProviderError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

pub trait AgentProviderAdapter: Send + Sync {
    fn descriptor(&self) -> AgentProviderDescriptor;
    fn refresh_policy(&self) -> AgentRefreshPolicy {
        AgentRefreshPolicy::default()
    }
    fn watch_roots(&self, _project_root: &Path) -> Vec<PathBuf> {
        Vec::new()
    }
    fn discover(&self, context: AgentDiscoveryContext) -> AgentProviderFuture<AgentDiscoveryPage>;
    fn prepare_new(&self, cwd: PathBuf) -> AgentProviderFuture<AgentLaunchSpec>;
    fn prepare_resume(&self, session: AgentSessionRecord) -> AgentProviderFuture<AgentLaunchSpec>;
    fn session_from_exit_output(
        &self,
        _output: &str,
        _cwd: &Path,
        _not_before_ms: Option<u64>,
    ) -> Option<AgentSessionKey> {
        None
    }
    fn rename(
        &self,
        _session: AgentSessionRecord,
        _title: String,
        _context: AgentActionContext,
    ) -> AgentProviderFuture<AgentSessionRecord> {
        Box::pin(async { Err(AgentProviderError::Unsupported("rename")) })
    }
    fn archive(
        &self,
        _session: AgentSessionRecord,
        _context: AgentActionContext,
    ) -> AgentProviderFuture<()> {
        Box::pin(async { Err(AgentProviderError::Unsupported("archive")) })
    }
    fn delete(
        &self,
        _session: AgentSessionRecord,
        _context: AgentActionContext,
    ) -> AgentProviderFuture<()> {
        Box::pin(async { Err(AgentProviderError::Unsupported("delete")) })
    }
}

pub struct AgentProviderRegistry {
    adapters: HashMap<AgentProviderId, Arc<dyn AgentProviderAdapter>>,
    order: Vec<AgentProviderId>,
    runtime_environment: Option<AgentRuntimeEnvironment>,
}

impl Default for AgentProviderRegistry {
    fn default() -> Self {
        Self {
            adapters: HashMap::new(),
            order: Vec::new(),
            runtime_environment: None,
        }
    }
}

impl AgentProviderRegistry {
    pub fn with_builtins(home: PathBuf) -> Self {
        let runtime_environment = AgentRuntimeEnvironment::resolving(&home);
        let mut registry = Self {
            runtime_environment: Some(runtime_environment.clone()),
            ..Self::default()
        };
        for adapter in providers::builtins(home, runtime_environment) {
            registry.register(adapter);
        }
        registry
    }

    pub fn register(&mut self, adapter: Arc<dyn AgentProviderAdapter>) {
        let id = adapter.descriptor().id;
        if !self.adapters.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.adapters.insert(id, adapter);
    }

    pub fn clear(&mut self) {
        self.adapters.clear();
        self.order.clear();
    }

    pub fn get(&self, id: &AgentProviderId) -> Option<Arc<dyn AgentProviderAdapter>> {
        self.adapters.get(id).cloned()
    }

    pub fn descriptors(&self) -> Vec<AgentProviderDescriptor> {
        self.order
            .iter()
            .filter_map(|id| self.adapters.get(id))
            .map(|adapter| adapter.descriptor())
            .collect()
    }

    pub fn runtime_environment(&self) -> Option<AgentRuntimeEnvironment> {
        self.runtime_environment.clone()
    }
}

#[derive(Clone, Debug)]
pub struct AgentProviderCatalog {
    pub descriptor: AgentProviderDescriptor,
    pub refresh_policy: AgentRefreshPolicy,
    pub generation: u64,
    pub in_flight: bool,
    pub dirty: bool,
    pub sessions: Vec<AgentSessionRecord>,
    pub error: Option<String>,
    pub refreshed_at: Option<SystemTime>,
    pub last_attempt: Option<Instant>,
    pub last_success: Option<Instant>,
    scheduled_followup: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentRefreshDeferred {
    pub token: u64,
    pub delay: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentRefreshDecision {
    Started { generation: u64 },
    Deferred(AgentRefreshDeferred),
    Coalesced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentProviderApply {
    pub accepted: bool,
    pub deferred: Option<AgentRefreshDeferred>,
}

#[derive(Default)]
pub struct AgentSessionRegistry {
    catalogs: HashMap<AgentProviderId, AgentProviderCatalog>,
    next_followup_token: u64,
    metadata_watchers: Vec<(AgentProviderId, PathBuf, FileWatcher)>,
    /// Set while the owning project is in the background; no metadata
    /// watchers exist (or are created) until it becomes active again.
    metadata_watchers_suspended: bool,
    repository_probe_generation: u64,
    repository_probe_cwd: Option<PathBuf>,
    repository_probe_in_flight: bool,
    repository_probe_error: Option<String>,
    repository_context_by_cwd: HashMap<PathBuf, Option<AgentRepositoryContext>>,
}

fn remaining_refresh_delay(
    last_attempt: Option<Instant>,
    now: Instant,
    minimum_interval: Duration,
) -> Option<Duration> {
    let elapsed = now.saturating_duration_since(last_attempt?);
    (elapsed < minimum_interval).then(|| minimum_interval - elapsed)
}

impl AgentSessionRegistry {
    pub fn ensure_metadata_watchers(
        &mut self,
        roots: impl IntoIterator<Item = (AgentProviderId, PathBuf)>,
    ) {
        if self.metadata_watchers_suspended {
            return;
        }
        for (provider, root) in roots {
            if self
                .metadata_watchers
                .iter()
                .any(|(watched_provider, watched, _)| {
                    watched_provider == &provider && watched == &root
                })
                || !root.exists()
            {
                continue;
            }
            if let Ok(watcher) = FileWatcher::start(&root) {
                self.metadata_watchers.push((provider, root, watcher));
            }
        }
    }

    pub fn release_metadata_watchers(&mut self) {
        self.metadata_watchers.clear();
        self.metadata_watchers_suspended = true;
    }

    pub fn resume_metadata_watchers(&mut self) {
        self.metadata_watchers_suspended = false;
    }

    pub fn metadata_event_receivers(&self) -> Vec<(AgentProviderId, PathBuf, Receiver<()>)> {
        self.metadata_watchers
            .iter()
            .map(|(provider, root, watcher)| {
                (provider.clone(), root.clone(), watcher.event_receiver())
            })
            .collect()
    }

    pub fn begin_provider_refresh(
        &mut self,
        descriptor: AgentProviderDescriptor,
        refresh_policy: AgentRefreshPolicy,
        automatic: bool,
    ) -> AgentRefreshDecision {
        self.begin_provider_refresh_at(descriptor, refresh_policy, automatic, Instant::now())
    }

    pub fn begin_scheduled_provider_refresh(
        &mut self,
        descriptor: AgentProviderDescriptor,
        refresh_policy: AgentRefreshPolicy,
        token: u64,
    ) -> AgentRefreshDecision {
        let Some(catalog) = self.catalogs.get_mut(&descriptor.id) else {
            return AgentRefreshDecision::Coalesced;
        };
        if catalog.scheduled_followup != Some(token) {
            return AgentRefreshDecision::Coalesced;
        }
        catalog.scheduled_followup = None;
        self.begin_provider_refresh_at(descriptor, refresh_policy, true, Instant::now())
    }

    fn begin_provider_refresh_at(
        &mut self,
        descriptor: AgentProviderDescriptor,
        refresh_policy: AgentRefreshPolicy,
        automatic: bool,
        now: Instant,
    ) -> AgentRefreshDecision {
        let provider = descriptor.id.clone();
        let catalog =
            self.catalogs
                .entry(provider.clone())
                .or_insert_with(|| AgentProviderCatalog {
                    descriptor: descriptor.clone(),
                    refresh_policy,
                    generation: 0,
                    in_flight: false,
                    dirty: false,
                    sessions: Vec::new(),
                    error: None,
                    refreshed_at: None,
                    last_attempt: None,
                    last_success: None,
                    scheduled_followup: None,
                });
        catalog.descriptor = descriptor;
        catalog.refresh_policy = refresh_policy;
        if !automatic {
            catalog.scheduled_followup = None;
        } else if catalog.scheduled_followup.is_some() {
            catalog.dirty = true;
            return AgentRefreshDecision::Coalesced;
        }
        if catalog.in_flight {
            catalog.dirty = true;
            return AgentRefreshDecision::Coalesced;
        }
        if automatic
            && let Some(delay) = remaining_refresh_delay(
                catalog.last_attempt,
                now,
                refresh_policy.minimum_automatic_interval,
            )
        {
            catalog.dirty = true;
            self.next_followup_token = self.next_followup_token.wrapping_add(1).max(1);
            let deferred = AgentRefreshDeferred {
                token: self.next_followup_token,
                delay,
            };
            catalog.scheduled_followup = Some(deferred.token);
            return AgentRefreshDecision::Deferred(deferred);
        }

        let catalog = self
            .catalogs
            .get_mut(&provider)
            .expect("Agent provider catalog must remain registered");
        catalog.generation = catalog.generation.wrapping_add(1).max(1);
        let generation = catalog.generation;
        catalog.in_flight = true;
        catalog.dirty = false;
        catalog.last_attempt = Some(now);
        AgentRefreshDecision::Started { generation }
    }

    pub fn apply_provider_result(
        &mut self,
        provider: &AgentProviderId,
        generation: u64,
        result: Result<AgentDiscoveryPage, AgentProviderError>,
    ) -> AgentProviderApply {
        self.apply_provider_result_at(provider, generation, result, Instant::now())
    }

    fn apply_provider_result_at(
        &mut self,
        provider: &AgentProviderId,
        generation: u64,
        result: Result<AgentDiscoveryPage, AgentProviderError>,
        now: Instant,
    ) -> AgentProviderApply {
        let Some(catalog) = self.catalogs.get_mut(provider) else {
            return AgentProviderApply {
                accepted: false,
                deferred: None,
            };
        };
        if catalog.generation != generation {
            return AgentProviderApply {
                accepted: false,
                deferred: None,
            };
        }
        catalog.in_flight = false;
        catalog.refreshed_at = Some(SystemTime::now());
        match result {
            Ok(page) => {
                catalog.sessions = page.sessions;
                catalog.error = None;
                catalog.last_success = Some(now);
            }
            Err(AgentProviderError::Transient(_)) => {
                catalog.error = None;
            }
            Err(error) => {
                catalog.error = Some(error.to_string());
            }
        }
        let deferred = if catalog.dirty && catalog.scheduled_followup.is_none() {
            self.next_followup_token = self.next_followup_token.wrapping_add(1).max(1);
            let deferred = AgentRefreshDeferred {
                token: self.next_followup_token,
                delay: remaining_refresh_delay(
                    catalog.last_attempt,
                    now,
                    catalog.refresh_policy.minimum_automatic_interval,
                )
                .unwrap_or_default(),
            };
            catalog.scheduled_followup = Some(deferred.token);
            Some(deferred)
        } else {
            None
        };
        AgentProviderApply {
            accepted: true,
            deferred,
        }
    }

    pub fn catalog(&self, provider: &AgentProviderId) -> Option<&AgentProviderCatalog> {
        self.catalogs.get(provider)
    }

    pub fn catalogs(&self) -> Vec<&AgentProviderCatalog> {
        let mut catalogs = self.catalogs.values().collect::<Vec<_>>();
        catalogs.sort_by(|left, right| {
            left.descriptor
                .display_name
                .cmp(&right.descriptor.display_name)
        });
        catalogs
    }

    pub fn sessions(&self) -> impl Iterator<Item = &AgentSessionRecord> {
        self.catalogs
            .values()
            .flat_map(|catalog| catalog.sessions.iter())
    }

    pub fn session(&self, key: &AgentSessionKey) -> Option<&AgentSessionRecord> {
        self.catalog(&key.provider)?
            .sessions
            .iter()
            .find(|session| &session.key == key)
    }

    pub fn refresh_in_flight(&self) -> bool {
        self.catalogs.values().any(|catalog| catalog.in_flight)
    }

    pub fn begin_repository_probe(&mut self, cwd: PathBuf) -> Option<u64> {
        let cwd = canonical_or_original(&cwd);
        if self.repository_context_by_cwd.contains_key(&cwd) {
            self.repository_probe_cwd = Some(cwd);
            self.repository_probe_in_flight = false;
            self.repository_probe_error = None;
            return None;
        }
        self.repository_probe_generation = self.repository_probe_generation.wrapping_add(1).max(1);
        self.repository_probe_cwd = Some(cwd);
        self.repository_probe_in_flight = true;
        self.repository_probe_error = None;
        Some(self.repository_probe_generation)
    }

    pub fn apply_repository_probe(
        &mut self,
        cwd: &Path,
        generation: u64,
        result: Result<Option<AgentRepositoryContext>, AgentProviderError>,
    ) -> bool {
        let cwd = canonical_or_original(cwd);
        if self.repository_probe_generation != generation
            || self.repository_probe_cwd.as_deref() != Some(cwd.as_path())
        {
            return false;
        }
        self.repository_probe_in_flight = false;
        match result {
            Ok(context) => {
                self.repository_context_by_cwd.insert(cwd, context);
                self.repository_probe_error = None;
            }
            Err(error) => {
                self.repository_probe_error = Some(error.to_string());
            }
        }
        true
    }

    pub fn repository_context(&self, cwd: &Path) -> Option<&AgentRepositoryContext> {
        self.repository_context_by_cwd
            .get(&canonical_or_original(cwd))
            .and_then(Option::as_ref)
    }

    pub fn repository_probe_in_flight_for(&self, cwd: &Path) -> bool {
        self.repository_probe_in_flight
            && self.repository_probe_cwd.as_deref() == Some(canonical_or_original(cwd).as_path())
    }

    pub fn repository_probe_error_for(&self, cwd: &Path) -> Option<&str> {
        (self.repository_probe_cwd.as_deref() == Some(canonical_or_original(cwd).as_path()))
            .then(|| self.repository_probe_error.as_deref())
            .flatten()
    }

    pub fn repository_probe_completed_for(&self, cwd: &Path) -> bool {
        self.repository_context_by_cwd
            .contains_key(&canonical_or_original(cwd))
    }
}

pub(crate) use process::{
    AgentRuntimeEnvironment, AgentRuntimeEnvironmentSnapshot, blocking_provider_future,
    resolve_login_shell_environment, run_command_bounded, run_command_bounded_in_environment,
};

pub fn probe_repository_context(
    cwd: PathBuf,
) -> AgentProviderFuture<Option<AgentRepositoryContext>> {
    blocking_provider_future(move || {
        let root = git_text(&cwd, &["rev-parse", "--show-toplevel"])?;
        let Some(root) = root else {
            return Ok(None);
        };
        let root = canonical_or_original(Path::new(root.trim()));
        let branch = match git_text(&cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"])? {
            Some(branch) if !branch.trim().is_empty() => {
                AgentBranchState::Named(branch.trim().to_owned())
            }
            _ => AgentBranchState::Detached(
                git_text(&cwd, &["rev-parse", "--short", "HEAD"])?
                    .unwrap_or_else(|| "unknown".to_owned())
                    .trim()
                    .to_owned(),
            ),
        };
        let git_dir = git_text(&cwd, &["rev-parse", "--git-dir"])?
            .map(|path| resolve_git_path(&cwd, path.trim()));
        let common_dir = git_text(&cwd, &["rev-parse", "--git-common-dir"])?
            .map(|path| resolve_git_path(&cwd, path.trim()));
        let checkout = match (git_dir, common_dir) {
            (Some(git_dir), Some(common_dir))
                if canonical_or_original(&git_dir) != canonical_or_original(&common_dir) =>
            {
                AgentCheckoutKind::LinkedWorktree {
                    common_root: canonical_or_original(
                        common_dir.parent().unwrap_or(common_dir.as_path()),
                    ),
                }
            }
            _ => AgentCheckoutKind::MainCheckout,
        };
        let changed_files = git_text(&cwd, &["status", "--porcelain"])?
            .map(|status| {
                status
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .count()
            })
            .unwrap_or_default();
        Ok(Some(AgentRepositoryContext {
            root,
            branch,
            checkout,
            changed_files,
        }))
    })
}

fn git_text(cwd: &Path, args: &[&str]) -> Result<Option<String>, AgentProviderError> {
    let output = run_command_bounded(
        Path::new("git"),
        &args.iter().map(OsString::from).collect::<Vec<_>>(),
        cwd,
        Duration::from_secs(2),
    )?;
    if output.status != 0 {
        return Ok(None);
    }
    String::from_utf8(output.stdout)
        .map(Some)
        .map_err(|error| AgentProviderError::InvalidResponse(error.to_string()))
}

fn resolve_git_path(cwd: &Path, path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(id: &str) -> AgentProviderDescriptor {
        AgentProviderDescriptor {
            id: AgentProviderId::new(id),
            display_name: id.to_owned(),
            executable_name: id.to_owned(),
            executable: Some(PathBuf::from(format!("/bin/{id}"))),
            unavailable_reason: None,
            capabilities: AgentProviderCapabilities::default(),
        }
    }

    fn session(provider: &str, native_id: &str, cwd: PathBuf) -> AgentSessionRecord {
        AgentSessionRecord {
            key: AgentSessionKey {
                provider: AgentProviderId::new(provider),
                native_id: native_id.to_owned(),
            },
            title: format!("{provider} session"),
            cwd,
            model: None,
            created_at_ms: None,
            updated_at_ms: None,
            archived: false,
        }
    }

    fn started(decision: AgentRefreshDecision) -> u64 {
        let AgentRefreshDecision::Started { generation } = decision else {
            panic!("expected provider refresh to start");
        };
        generation
    }

    #[test]
    fn stale_provider_results_cannot_replace_a_newer_catalog() {
        let mut registry = AgentSessionRegistry::default();
        let policy = AgentRefreshPolicy::default();
        let first = started(registry.begin_provider_refresh(descriptor("claude"), policy, false));
        assert!(
            registry
                .apply_provider_result(
                    &AgentProviderId::new("claude"),
                    first,
                    Ok(AgentDiscoveryPage {
                        sessions: Vec::new(),
                        next_cursor: None,
                    }),
                )
                .accepted
        );
        let second = started(registry.begin_provider_refresh(descriptor("claude"), policy, false));
        assert!(
            !registry
                .apply_provider_result(
                    &AgentProviderId::new("claude"),
                    first,
                    Err(AgentProviderError::Failed("stale".to_owned())),
                )
                .accepted
        );
        assert!(registry.refresh_in_flight());
        assert!(
            registry
                .apply_provider_result(
                    &AgentProviderId::new("claude"),
                    second,
                    Ok(AgentDiscoveryPage {
                        sessions: Vec::new(),
                        next_cursor: None,
                    }),
                )
                .accepted
        );
        assert!(!registry.refresh_in_flight());
    }

    #[test]
    fn provider_failure_preserves_last_good_rows_and_does_not_block_peers() {
        let mut registry = AgentSessionRegistry::default();
        let policy = AgentRefreshPolicy::default();
        let claude_first =
            started(registry.begin_provider_refresh(descriptor("claude"), policy, false));
        let codex_first =
            started(registry.begin_provider_refresh(descriptor("codex"), policy, false));
        assert_eq!(claude_first, 1);
        assert_eq!(codex_first, 1);
        assert!(
            registry
                .apply_provider_result(
                    &AgentProviderId::new("claude"),
                    claude_first,
                    Ok(AgentDiscoveryPage {
                        sessions: vec![session("claude", "saved", PathBuf::from("/tmp/project"))],
                        next_cursor: None,
                    }),
                )
                .accepted
        );
        assert!(registry.refresh_in_flight());
        assert!(
            registry
                .apply_provider_result(
                    &AgentProviderId::new("codex"),
                    codex_first,
                    Ok(AgentDiscoveryPage {
                        sessions: Vec::new(),
                        next_cursor: None,
                    }),
                )
                .accepted
        );

        let claude_second =
            started(registry.begin_provider_refresh(descriptor("claude"), policy, false));
        let codex_second =
            started(registry.begin_provider_refresh(descriptor("codex"), policy, false));
        assert_eq!(
            registry.begin_provider_refresh(descriptor("claude"), policy, true),
            AgentRefreshDecision::Coalesced
        );
        assert!(
            registry
                .apply_provider_result(
                    &AgentProviderId::new("claude"),
                    claude_second,
                    Err(AgentProviderError::Failed(
                        "temporarily unavailable".to_owned()
                    )),
                )
                .accepted
        );
        assert_eq!(
            registry
                .catalog(&AgentProviderId::new("claude"))
                .unwrap()
                .sessions
                .len(),
            1
        );
        assert!(
            registry
                .apply_provider_result(
                    &AgentProviderId::new("codex"),
                    codex_second,
                    Ok(AgentDiscoveryPage {
                        sessions: vec![session("codex", "fresh", PathBuf::from("/tmp/project"))],
                        next_cursor: None,
                    }),
                )
                .accepted
        );
        assert!(!registry.refresh_in_flight());
        assert_eq!(registry.sessions().count(), 2);
    }

    #[test]
    fn automatic_refreshes_coalesce_and_respect_the_provider_minimum_interval() {
        let mut registry = AgentSessionRegistry::default();
        let policy = AgentRefreshPolicy::default();
        let now = Instant::now();
        let generation =
            started(registry.begin_provider_refresh_at(descriptor("claude"), policy, false, now));
        assert_eq!(
            registry.begin_provider_refresh_at(
                descriptor("claude"),
                policy,
                true,
                now + Duration::from_millis(100),
            ),
            AgentRefreshDecision::Coalesced
        );
        let applied = registry.apply_provider_result_at(
            &AgentProviderId::new("claude"),
            generation,
            Ok(AgentDiscoveryPage {
                sessions: Vec::new(),
                next_cursor: None,
            }),
            now + Duration::from_millis(100),
        );
        let deferred = applied.deferred.expect("dirty refresh should be deferred");
        assert_eq!(deferred.delay, Duration::from_millis(1_900));
        assert_eq!(
            registry.begin_provider_refresh_at(
                descriptor("claude"),
                policy,
                true,
                now + Duration::from_millis(200),
            ),
            AgentRefreshDecision::Coalesced
        );
    }

    #[test]
    fn beginning_a_refresh_keeps_the_last_warning_until_success() {
        let mut registry = AgentSessionRegistry::default();
        let policy = AgentRefreshPolicy::default();
        let provider = AgentProviderId::new("opencode");
        let failed =
            started(registry.begin_provider_refresh(descriptor("opencode"), policy, false));
        registry.apply_provider_result(
            &provider,
            failed,
            Err(AgentProviderError::InvalidResponse(
                "empty catalog".to_owned(),
            )),
        );
        let next = started(registry.begin_provider_refresh(descriptor("opencode"), policy, false));
        assert_eq!(
            registry.catalog(&provider).unwrap().error.as_deref(),
            Some("empty catalog")
        );
        registry.apply_provider_result(
            &provider,
            next,
            Ok(AgentDiscoveryPage {
                sessions: Vec::new(),
                next_cursor: None,
            }),
        );
        assert!(registry.catalog(&provider).unwrap().error.is_none());
    }

    #[test]
    fn transient_provider_failure_preserves_rows_without_leaving_a_warning() {
        let mut registry = AgentSessionRegistry::default();
        let policy = AgentRefreshPolicy::default();
        let provider = AgentProviderId::new("opencode");
        let initial =
            started(registry.begin_provider_refresh(descriptor("opencode"), policy, false));
        registry.apply_provider_result(
            &provider,
            initial,
            Ok(AgentDiscoveryPage {
                sessions: vec![session("opencode", "saved", PathBuf::from("/tmp/project"))],
                next_cursor: None,
            }),
        );
        let transient =
            started(registry.begin_provider_refresh(descriptor("opencode"), policy, false));
        registry.apply_provider_result(
            &provider,
            transient,
            Err(AgentProviderError::Transient(
                "empty session catalog".to_owned(),
            )),
        );
        let catalog = registry.catalog(&provider).unwrap();
        assert_eq!(catalog.sessions.len(), 1);
        assert!(catalog.error.is_none());
    }

    #[test]
    fn context_filter_is_canonical_and_symlink_aware() {
        let fixture = tempfile::tempdir().unwrap();
        let project = fixture.path().join("project");
        let nested = project.join("src");
        std::fs::create_dir_all(&nested).unwrap();
        assert!(canonical_path_is_within(&nested, &project));
        assert!(!canonical_path_is_within(fixture.path(), &project));

        #[cfg(unix)]
        {
            let alias = fixture.path().join("project-alias");
            std::os::unix::fs::symlink(&project, &alias).unwrap();
            assert!(canonical_path_is_within(&alias.join("src"), &project));
        }
    }

    #[test]
    fn session_search_covers_provider_title_model_cwd_and_id() {
        let session = AgentSessionRecord {
            key: AgentSessionKey {
                provider: AgentProviderId::new("codex"),
                native_id: "thread-1234".to_owned(),
            },
            title: "Layer 7C implementation".to_owned(),
            cwd: PathBuf::from("/tmp/ultra-terminal"),
            model: Some("gpt-5.6".to_owned()),
            created_at_ms: None,
            updated_at_ms: None,
            archived: false,
        };
        for query in [
            "codex",
            "thread-1234",
            "layer 7c",
            "ultra-terminal",
            "gpt-5.6",
        ] {
            assert!(session.matches_query(query), "{query}");
        }
        assert!(!session.matches_query("gemini"));
    }

    #[test]
    fn fuzzy_search_rewards_prefix_word_boundary_and_contiguous_matches() {
        let prefix = fuzzy_subsequence_score("Layer 7C implementation", "lay").unwrap();
        let scattered = fuzzy_subsequence_score("Log async yield", "lay").unwrap();
        let boundary = fuzzy_subsequence_score("Review Layer routing", "l").unwrap();
        let embedded = fuzzy_subsequence_score("Review xlayer routing", "l").unwrap();
        assert!(prefix > scattered);
        assert!(boundary > embedded);
        assert!(fuzzy_subsequence_score("terminal", "xyz").is_none());
    }

    #[test]
    fn provider_descriptors_preserve_registration_order() {
        let mut registry = AgentProviderRegistry::default();
        registry.register(Arc::new(TestProvider(descriptor("second"))));
        registry.register(Arc::new(TestProvider(descriptor("first"))));
        assert_eq!(
            registry
                .descriptors()
                .into_iter()
                .map(|descriptor| descriptor.id.0)
                .collect::<Vec<_>>(),
            ["second", "first"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn finder_style_environment_discovers_every_builtin_agent_provider() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let local_bin = root.path().join(".local/bin");
        let nvm_bin = root.path().join(".nvm/versions/node/v24.15.0/bin");
        std::fs::create_dir_all(&local_bin).unwrap();
        std::fs::create_dir_all(&nvm_bin).unwrap();
        for executable in ["agy", "claude", "codex", "opencode"] {
            let path = local_bin.join(executable);
            std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
            let mut permissions = std::fs::metadata(&path).unwrap().permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).unwrap();
        }
        for executable in ["gemini", "node"] {
            let path = nvm_bin.join(executable);
            std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
            let mut permissions = std::fs::metadata(&path).unwrap().permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).unwrap();
        }

        let registry = AgentProviderRegistry::with_builtins(root.path().to_path_buf());
        let descriptors = registry.descriptors();

        assert_eq!(descriptors.len(), 5);
        assert!(descriptors.iter().all(AgentProviderDescriptor::available));
        assert_eq!(
            descriptors
                .iter()
                .map(|descriptor| descriptor.executable_name.as_str())
                .collect::<Vec<_>>(),
            ["agy", "claude", "codex", "gemini", "opencode"]
        );
        let path = registry
            .runtime_environment()
            .unwrap()
            .variable("PATH")
            .unwrap();
        assert!(std::env::split_paths(&path).any(|path| path == nvm_bin));
    }

    #[test]
    fn stale_repository_probe_cannot_replace_selected_context() {
        let mut registry = AgentSessionRegistry::default();
        let first_cwd = PathBuf::from("/tmp/first");
        let second_cwd = PathBuf::from("/tmp/second");
        let first = registry.begin_repository_probe(first_cwd.clone()).unwrap();
        let second = registry.begin_repository_probe(second_cwd.clone()).unwrap();
        assert!(!registry.apply_repository_probe(&first_cwd, first, Ok(None)));
        assert!(registry.apply_repository_probe(&second_cwd, second, Ok(None)));
    }

    struct TestProvider(AgentProviderDescriptor);

    impl AgentProviderAdapter for TestProvider {
        fn descriptor(&self) -> AgentProviderDescriptor {
            self.0.clone()
        }

        fn discover(
            &self,
            _context: AgentDiscoveryContext,
        ) -> AgentProviderFuture<AgentDiscoveryPage> {
            Box::pin(async {
                Ok(AgentDiscoveryPage {
                    sessions: Vec::new(),
                    next_cursor: None,
                })
            })
        }

        fn prepare_new(&self, cwd: PathBuf) -> AgentProviderFuture<AgentLaunchSpec> {
            Box::pin(async move {
                Ok(AgentLaunchSpec {
                    executable: PathBuf::from("/bin/true"),
                    args: Vec::new(),
                    env: Vec::new(),
                    cwd,
                    pending_session: None,
                })
            })
        }

        fn prepare_resume(
            &self,
            _session: AgentSessionRecord,
        ) -> AgentProviderFuture<AgentLaunchSpec> {
            self.prepare_new(PathBuf::from("/tmp"))
        }
    }
}
