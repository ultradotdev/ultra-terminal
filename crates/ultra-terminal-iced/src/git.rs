use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use futures::channel::mpsc;
use futures::{SinkExt, executor};
use notify_debouncer_mini::Debouncer;
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::git_shared;
use crate::workspace::{InspectorWorkspaceScope, ProjectId, RootGeneration};

pub const GIT_STATUS_BATCH_SIZE: usize = 100;
pub const GIT_STATUS_STREAM_CHUNK_SIZE: usize = 200;
pub const GIT_CATALOG_RECORD_BUDGET: usize = 1_000;
pub const GIT_CATALOG_TIME_BUDGET_MS: u64 = 4;
const GIT_CATALOG_WORK_DEADLINE_MS: u64 = 3;
pub const DEFAULT_EXPANDED_REVIEW_LIMIT: usize = 8;
pub const MAX_GIT_STAT_JOBS: usize = 4;
pub const MAX_GIT_PATCH_JOBS: usize = 2;
pub const MAX_GIT_STAT_CACHE_ENTRIES: usize = 2_048;
pub const MAX_GIT_PATCH_CACHE_ENTRIES: usize = 64;
pub const GIT_BULK_SECTION_THRESHOLD: usize = 100;
pub const GIT_COLLAPSED_DIRECTORY_THRESHOLD: usize = 20;
const GIT_PATH_INDEX_SHARDS: usize = 256;
const MAX_UNTRACKED_STATS_BYTES: u64 = 1024 * 1024;
const GIT_METADATA_DEBOUNCE_MS: u64 = 500;
const GIT_NETWORK_OPERATION_TIMEOUT: Duration = Duration::from_secs(120);
const GIT_DIAGNOSTIC_TAIL_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitRepositoryDiscovery {
    Found { root: PathBuf },
    NotRepository,
    Unavailable { error: String },
}

impl GitRepositoryDiscovery {
    pub fn root(&self) -> Option<&Path> {
        match self {
            Self::Found { root } => Some(root),
            Self::NotRepository | Self::Unavailable { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitRepositoryInitializationOutcome {
    Initialized { root: PathBuf },
    Existing { root: PathBuf },
}

impl GitRepositoryInitializationOutcome {
    pub fn root(&self) -> &Path {
        match self {
            Self::Initialized { root } | Self::Existing { root } => root,
        }
    }
}

fn canonical_directory(path: &Path) -> Result<PathBuf, String> {
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("Cannot inspect {}: {error}", path.display()))?;
    if !canonical.is_dir() {
        return Err(format!(
            "Git target is not a directory: {}",
            canonical.display()
        ));
    }
    Ok(canonical)
}

fn has_ancestor_git_marker(path: &Path) -> bool {
    path.ancestors()
        .any(|ancestor| ancestor.join(".git").exists())
}

fn git_discovery_command(
    root: &Path,
    environment: &[(OsString, OsString)],
) -> Result<std::process::Output, String> {
    let mut command = Command::new("git");
    command
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(root);
    for (key, value) in environment {
        command.env(key, value);
    }
    command
        .output()
        .map_err(|error| format!("Git is unavailable: {error}"))
}

fn discover_git_repository_with_environment(
    root: &Path,
    environment: &[(OsString, OsString)],
) -> GitRepositoryDiscovery {
    let root = match canonical_directory(root) {
        Ok(root) => root,
        Err(error) => return GitRepositoryDiscovery::Unavailable { error },
    };
    let output = match git_discovery_command(&root, environment) {
        Ok(output) => output,
        Err(error) => return GitRepositoryDiscovery::Unavailable { error },
    };
    if output.status.success() {
        let discovered = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        return match canonical_directory(&discovered) {
            Ok(root) => GitRepositoryDiscovery::Found { root },
            Err(error) => GitRepositoryDiscovery::Unavailable { error },
        };
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if has_ancestor_git_marker(&root) {
        return GitRepositoryDiscovery::Unavailable {
            error: if stderr.is_empty() {
                "Git found repository metadata but could not open it.".to_owned()
            } else {
                stderr
            },
        };
    }
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not a git repository") || lower.contains("not a git repo") {
        GitRepositoryDiscovery::NotRepository
    } else {
        GitRepositoryDiscovery::Unavailable {
            error: if stderr.is_empty() {
                format!("Git repository discovery exited with {}", output.status)
            } else {
                stderr
            },
        }
    }
}

pub fn discover_git_repository(root: &Path) -> GitRepositoryDiscovery {
    discover_git_repository_with_environment(root, &[])
}

fn initialize_git_repository_with_environment(
    target: &Path,
    environment: &[(OsString, OsString)],
) -> Result<GitRepositoryInitializationOutcome, String> {
    let target = canonical_directory(target)?;
    for _ in 0..2 {
        match discover_git_repository_with_environment(&target, environment) {
            GitRepositoryDiscovery::Found { root } => {
                return Ok(GitRepositoryInitializationOutcome::Existing { root });
            }
            GitRepositoryDiscovery::Unavailable { error } => return Err(error),
            GitRepositoryDiscovery::NotRepository => {}
        }
    }

    let mut command = Command::new("git");
    command.args(["init", "--quiet", "."]).current_dir(&target);
    for (key, value) in environment {
        command.env(key, value);
    }
    let output = command
        .output()
        .map_err(|error| format!("Git is unavailable: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("git init exited with {}", output.status)
        } else {
            stderr
        });
    }

    match discover_git_repository_with_environment(&target, environment) {
        GitRepositoryDiscovery::Found { root } if root == target => {
            Ok(GitRepositoryInitializationOutcome::Initialized { root })
        }
        GitRepositoryDiscovery::Found { root } => Err(format!(
            "Git initialized an unexpected repository at {} instead of {}.",
            root.display(),
            target.display()
        )),
        GitRepositoryDiscovery::NotRepository => {
            Err("Git initialization completed without creating a repository.".to_owned())
        }
        GitRepositoryDiscovery::Unavailable { error } => Err(error),
    }
}

pub fn initialize_git_repository(
    target: &Path,
) -> Result<GitRepositoryInitializationOutcome, String> {
    initialize_git_repository_with_environment(target, &[])
}

pub struct GitMetadataWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
    receiver: crossbeam_channel::Receiver<()>,
}

impl GitMetadataWatcher {
    pub fn start(worktree_root: &Path) -> Result<Self, String> {
        let roots = git_metadata_roots(worktree_root)?;
        let (sender, receiver) = crossbeam_channel::bounded(1);
        let watched_roots = roots.clone();
        let mut debouncer = notify_debouncer_mini::new_debouncer(
            Duration::from_millis(GIT_METADATA_DEBOUNCE_MS),
            move |events: Result<
                Vec<notify_debouncer_mini::DebouncedEvent>,
                notify_debouncer_mini::notify::Error,
            >| {
                if events.as_ref().is_ok_and(|events| {
                    events.iter().any(|event| {
                        watched_roots
                            .iter()
                            .any(|root| git_metadata_path_is_relevant(root, &event.path))
                    })
                }) {
                    let _ = sender.try_send(());
                }
            },
        )
        .map_err(|error| format!("Cannot watch Git metadata: {error}"))?;
        for root in roots {
            debouncer
                .watcher()
                .watch(&root, RecursiveMode::Recursive)
                .map_err(|error| format!("Cannot watch {}: {error}", root.display()))?;
        }
        Ok(Self {
            _debouncer: debouncer,
            receiver,
        })
    }

    pub fn event_receiver(&self) -> crossbeam_channel::Receiver<()> {
        self.receiver.clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitRepositoryFingerprint(u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitSnapshotFingerprint(pub u64);

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitObjectId(pub String);

impl GitObjectId {
    pub fn abbreviated(&self) -> String {
        self.0.chars().take(8).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitRemoteDescriptor {
    pub name: String,
    pub fetch_url_display: String,
    pub push_url_display: String,
    pub fetch_available: bool,
    pub push_available: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitLocalBranchRef {
    pub name: String,
    pub oid: GitObjectId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitRemoteBranchRef {
    pub remote: String,
    pub branch: String,
    pub oid: GitObjectId,
}

impl GitRemoteBranchRef {
    pub fn short_name(&self) -> String {
        format!("{}/{}", self.remote, self.branch)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitLocalTrackingBranch {
    pub local: GitLocalBranchRef,
    pub upstream: GitRemoteBranchRef,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GitTrackingRelationship {
    #[default]
    NoBranch,
    NoUpstream,
    InSync,
    Ahead {
        commits: usize,
    },
    Behind {
        commits: usize,
    },
    Diverged {
        ahead: usize,
        behind: usize,
    },
    UpstreamMissing,
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitTrackingProjection {
    pub local: Option<GitLocalBranchRef>,
    pub upstream: Option<GitRemoteBranchRef>,
    pub ahead: usize,
    pub behind: usize,
    pub relationship: GitTrackingRelationship,
    pub last_successful_fetch: Option<SystemTime>,
}

impl GitTrackingProjection {
    pub fn has_upstream(&self) -> bool {
        self.upstream.is_some()
    }

    pub fn pull_enabled(&self) -> bool {
        self.upstream.is_some()
            && matches!(self.relationship, GitTrackingRelationship::Behind { .. })
    }

    pub fn push_enabled(&self) -> bool {
        self.local.is_some()
            && self.upstream.is_some()
            && matches!(self.relationship, GitTrackingRelationship::Ahead { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitHunkFingerprint(pub [u8; 32]);

impl GitHunkFingerprint {
    pub fn abbreviated(self) -> String {
        self.0[..6]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Untracked,
    Conflicted,
    Submodule,
}

impl FileChangeKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Modified => "Modified",
            Self::Deleted => "Deleted",
            Self::Renamed => "Renamed",
            Self::Copied => "Copied",
            Self::Untracked => "Untracked",
            Self::Conflicted => "Conflicted",
            Self::Submodule => "Submodule",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFileStatus {
    pub path: PathBuf,
    pub kind: FileChangeKind,
    pub staged: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GitLineStats {
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GitLineStatsState {
    #[default]
    Pending,
    Text {
        added: usize,
        removed: usize,
    },
    Binary,
    MetadataOnly,
    Submodule,
    Unavailable,
}

impl GitLineStatsState {
    pub fn from_loaded(stats: GitLineStats) -> Self {
        if stats.binary {
            Self::Binary
        } else if stats.added == 0 && stats.removed == 0 {
            Self::MetadataOnly
        } else {
            Self::Text {
                added: stats.added,
                removed: stats.removed,
            }
        }
    }

    pub const fn counts(self) -> Option<(usize, usize)> {
        match self {
            Self::Text { added, removed } => Some((added, removed)),
            Self::MetadataOnly => Some((0, 0)),
            Self::Pending | Self::Binary | Self::Submodule | Self::Unavailable => None,
        }
    }
}

impl GitLineStats {
    pub fn total(self) -> usize {
        self.added.saturating_add(self.removed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFileReview {
    pub path: PathBuf,
    pub staged_kind: Option<FileChangeKind>,
    pub unstaged_kind: Option<FileChangeKind>,
    pub staged_stats: GitLineStats,
    pub unstaged_stats: GitLineStats,
    pub conflicted: bool,
}

pub type GitReviewRecord = GitFileReview;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitCatalogGeneration(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitPresentationGeneration(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GitCatalogFingerprint(pub u64);

#[derive(Clone, Debug, Default)]
pub struct GitCatalogCancellation(Arc<AtomicBool>);

impl GitCatalogCancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, Default)]
pub struct GitNetworkCancellation(Arc<AtomicBool>);

impl GitNetworkCancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GitCatalogPhase {
    #[default]
    LoadingInitial,
    Indexing {
        discovered: usize,
    },
    Complete {
        total: usize,
    },
    Failed {
        last_good: usize,
        error: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStatusCatalog {
    pub generation: GitCatalogGeneration,
    pub records: Vec<GitReviewRecord>,
    pub phase: GitCatalogPhase,
    pub fingerprint: GitCatalogFingerprint,
    index_by_path: GitPathIndex,
    staged_indices: Vec<usize>,
    modified_indices: Vec<usize>,
    untracked_indices: Vec<usize>,
}

impl GitStatusCatalog {
    pub fn loading(generation: u64) -> Self {
        Self {
            generation: GitCatalogGeneration(generation),
            records: Vec::new(),
            phase: GitCatalogPhase::LoadingInitial,
            fingerprint: GitCatalogFingerprint::default(),
            index_by_path: GitPathIndex::default(),
            staged_indices: Vec::new(),
            modified_indices: Vec::new(),
            untracked_indices: Vec::new(),
        }
    }

    pub fn discovered(&self) -> usize {
        match self.phase {
            GitCatalogPhase::LoadingInitial => self.records.len(),
            GitCatalogPhase::Indexing { discovered } => discovered,
            GitCatalogPhase::Complete { total } => total,
            GitCatalogPhase::Failed { last_good, .. } => last_good,
        }
    }

    pub fn index_of_path(&self, path: &Path) -> Option<usize> {
        self.index_by_path.get(path)
    }

    pub fn record(&self, path: &Path) -> Option<&GitReviewRecord> {
        self.index_of_path(path)
            .and_then(|index| self.records.get(index))
    }

    pub fn record_mut(&mut self, path: &Path) -> Option<&mut GitReviewRecord> {
        let index = self.index_of_path(path)?;
        self.records.get_mut(index)
    }

    pub fn staged_indices(&self) -> &[usize] {
        &self.staged_indices
    }

    pub fn modified_indices(&self) -> &[usize] {
        &self.modified_indices
    }

    pub fn untracked_indices(&self) -> &[usize] {
        &self.untracked_indices
    }

    pub fn default_expanded_paths(&self) -> HashSet<PathBuf> {
        self.records
            .iter()
            .filter(|review| review.expands_by_default())
            .take(DEFAULT_EXPANDED_REVIEW_LIMIT)
            .map(|review| review.path.clone())
            .collect()
    }

    fn push_batch(
        &mut self,
        records: Vec<GitReviewRecord>,
        stats: &HashMap<PathBuf, GitStatsState>,
    ) {
        for record in records {
            self.push_record(record, stats);
        }
        let discovered = self.records.len();
        self.phase = GitCatalogPhase::Indexing { discovered };
    }

    fn push_record(&mut self, record: GitReviewRecord, stats: &HashMap<PathBuf, GitStatsState>) {
        if let Some(index) = self.index_by_path.get(&record.path) {
            let entry = &mut self.records[index];
            let was_staged = entry.staged_kind.is_some();
            let was_modified = entry
                .unstaged_kind
                .as_ref()
                .is_some_and(|kind| kind != &FileChangeKind::Untracked);
            let was_untracked = entry.unstaged_kind.as_ref() == Some(&FileChangeKind::Untracked);
            let previous_fingerprint = fingerprint_record(entry);
            entry.staged_kind = entry.staged_kind.take().or(record.staged_kind);
            entry.unstaged_kind = entry.unstaged_kind.take().or(record.unstaged_kind);
            entry.conflicted |= record.conflicted;
            apply_cached_stats_to_record(entry, stats);
            self.fingerprint.0 ^= previous_fingerprint ^ fingerprint_record(entry);
            if !was_staged && entry.staged_kind.is_some() {
                self.staged_indices.push(index);
            }
            if !was_modified
                && entry
                    .unstaged_kind
                    .as_ref()
                    .is_some_and(|kind| kind != &FileChangeKind::Untracked)
            {
                self.modified_indices.push(index);
            }
            if !was_untracked && entry.unstaged_kind.as_ref() == Some(&FileChangeKind::Untracked) {
                self.untracked_indices.push(index);
            }
            return;
        }

        let index = self.records.len();
        let mut record = record;
        apply_cached_stats_to_record(&mut record, stats);
        if record.staged_kind.is_some() {
            self.staged_indices.push(index);
        }
        if record
            .unstaged_kind
            .as_ref()
            .is_some_and(|kind| kind != &FileChangeKind::Untracked)
        {
            self.modified_indices.push(index);
        }
        if record.unstaged_kind.as_ref() == Some(&FileChangeKind::Untracked) {
            self.untracked_indices.push(index);
        }
        self.fingerprint.0 ^= fingerprint_record(&record);
        self.index_by_path.insert(record.path.clone(), index);
        self.records.push(record);
    }

    fn apply_cached_stats(&mut self, stats: &HashMap<PathBuf, GitStatsState>) {
        for review in &mut self.records {
            apply_cached_stats_to_record(review, stats);
        }
    }

    fn replace_path_record(&mut self, path: &Path, replacement: Option<GitReviewRecord>) {
        let existing_index = self.index_by_path.get(path);
        match (existing_index, replacement) {
            (Some(index), Some(record)) => {
                self.fingerprint.0 ^= fingerprint_record(&self.records[index]);
                self.records[index] = record;
                self.fingerprint.0 ^= fingerprint_record(&self.records[index]);
                self.remove_category_index(index);
                self.add_category_index(index);
            }
            (Some(index), None) => {
                let last_index = self.records.len().saturating_sub(1);
                self.fingerprint.0 ^= fingerprint_record(&self.records[index]);
                self.records.swap_remove(index);
                self.index_by_path.remove(path);
                self.remove_category_index(index);
                if index < self.records.len() {
                    let moved_path = self.records[index].path.clone();
                    self.index_by_path.insert(moved_path, index);
                    self.replace_category_index(last_index, index);
                }
            }
            (None, Some(record)) => {
                let index = self.records.len();
                self.fingerprint.0 ^= fingerprint_record(&record);
                self.index_by_path.insert(record.path.clone(), index);
                self.records.push(record);
                self.add_category_index(index);
            }
            (None, None) => {}
        }
        if matches!(self.phase, GitCatalogPhase::Complete { .. }) {
            self.phase = GitCatalogPhase::Complete {
                total: self.records.len(),
            };
        }
    }

    fn add_category_index(&mut self, index: usize) {
        let Some(record) = self.records.get(index) else {
            return;
        };
        if record.staged_kind.is_some() {
            self.staged_indices.push(index);
        }
        if record
            .unstaged_kind
            .as_ref()
            .is_some_and(|kind| kind != &FileChangeKind::Untracked)
        {
            self.modified_indices.push(index);
        }
        if record.unstaged_kind.as_ref() == Some(&FileChangeKind::Untracked) {
            self.untracked_indices.push(index);
        }
    }

    fn remove_category_index(&mut self, index: usize) {
        self.staged_indices.retain(|candidate| *candidate != index);
        self.modified_indices
            .retain(|candidate| *candidate != index);
        self.untracked_indices
            .retain(|candidate| *candidate != index);
    }

    fn replace_category_index(&mut self, from: usize, to: usize) {
        for indices in [
            &mut self.staged_indices,
            &mut self.modified_indices,
            &mut self.untracked_indices,
        ] {
            for index in indices {
                if *index == from {
                    *index = to;
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GitPathIndex {
    shards: Vec<HashMap<PathBuf, usize>>,
    len: usize,
}

impl Default for GitPathIndex {
    fn default() -> Self {
        Self {
            shards: (0..GIT_PATH_INDEX_SHARDS).map(|_| HashMap::new()).collect(),
            len: 0,
        }
    }
}

impl GitPathIndex {
    fn shard(path: &Path) -> usize {
        use std::hash::{Hash, Hasher};

        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut hasher);
        hasher.finish() as usize % GIT_PATH_INDEX_SHARDS
    }

    fn get(&self, path: &Path) -> Option<usize> {
        self.shards[Self::shard(path)].get(path).copied()
    }

    fn insert(&mut self, path: PathBuf, index: usize) {
        let shard = &mut self.shards[Self::shard(&path)];
        if shard.insert(path, index).is_none() {
            self.len = self.len.saturating_add(1);
        }
    }

    fn remove(&mut self, path: &Path) {
        let shard = &mut self.shards[Self::shard(path)];
        if shard.remove(path).is_some() {
            self.len = self.len.saturating_sub(1);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.len
    }
}

fn apply_cached_stats_to_record(
    review: &mut GitReviewRecord,
    stats: &HashMap<PathBuf, GitStatsState>,
) {
    let Some(GitStatsState::Loaded(stats)) = stats.get(&review.path) else {
        return;
    };
    review.staged_stats = stats.staged;
    review.unstaged_stats = stats.unstaged;
}

#[derive(Clone, Debug)]
pub enum GitCatalogEvent {
    Header {
        generation: GitCatalogGeneration,
        snapshot: GitSnapshot,
    },
    Batch {
        generation: GitCatalogGeneration,
        records: Vec<GitReviewRecord>,
    },
    Continue {
        generation: GitCatalogGeneration,
    },
    Complete {
        generation: GitCatalogGeneration,
    },
    Failed {
        generation: GitCatalogGeneration,
        error: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitCatalogApplyResult {
    pub requested_patches: Vec<GitPatchJob>,
    pub visible_changed: bool,
    pub completed: bool,
    pub continue_ingestion: bool,
    pub error: Option<String>,
    pub retry_refresh: bool,
}

impl GitCatalogEvent {
    pub fn generation(&self) -> GitCatalogGeneration {
        match self {
            Self::Header { generation, .. }
            | Self::Batch { generation, .. }
            | Self::Continue { generation }
            | Self::Complete { generation }
            | Self::Failed { generation, .. } => *generation,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GitFileActionAvailability {
    pub stage: bool,
    pub unstage: bool,
    pub discard: bool,
    pub delete: bool,
}

impl GitFileReview {
    pub fn has_source(&self, source: DiffSource) -> bool {
        match source {
            DiffSource::Staged => self.staged_kind.is_some(),
            DiffSource::Unstaged => self.unstaged_kind.is_some(),
        }
    }

    pub fn stats(&self, source: DiffSource) -> GitLineStats {
        match source {
            DiffSource::Staged => self.staged_stats,
            DiffSource::Unstaged => self.unstaged_stats,
        }
    }

    pub fn stats_state(
        &self,
        source: DiffSource,
        cached: Option<&GitStatsState>,
    ) -> GitLineStatsState {
        match cached {
            Some(GitStatsState::Loaded(stats)) => GitLineStatsState::from_loaded(match source {
                DiffSource::Staged => stats.staged,
                DiffSource::Unstaged => stats.unstaged,
            }),
            Some(GitStatsState::Failed(_)) => GitLineStatsState::Unavailable,
            Some(GitStatsState::Loading) | None => GitLineStatsState::Pending,
        }
    }

    pub fn combined_stats_state(&self, cached: Option<&GitStatsState>) -> GitLineStatsState {
        if self.staged_kind == Some(FileChangeKind::Submodule)
            || self.unstaged_kind == Some(FileChangeKind::Submodule)
        {
            return GitLineStatsState::Submodule;
        }
        let Some(GitStatsState::Loaded(stats)) = cached else {
            return if matches!(cached, Some(GitStatsState::Failed(_))) {
                GitLineStatsState::Unavailable
            } else {
                GitLineStatsState::Pending
            };
        };
        if stats.staged.binary || stats.unstaged.binary {
            GitLineStatsState::Binary
        } else {
            let added = stats.staged.added.saturating_add(stats.unstaged.added);
            let removed = stats.staged.removed.saturating_add(stats.unstaged.removed);
            if added == 0 && removed == 0 {
                GitLineStatsState::MetadataOnly
            } else {
                GitLineStatsState::Text { added, removed }
            }
        }
    }

    pub fn total_changes(&self) -> usize {
        self.staged_stats
            .total()
            .saturating_add(self.unstaged_stats.total())
    }

    pub fn expands_by_default(&self) -> bool {
        !self.conflicted
            && !self.staged_stats.binary
            && !self.unstaged_stats.binary
            && self.total_changes() <= 120
    }

    pub fn action_availability(&self) -> GitFileActionAvailability {
        let untracked = matches!(self.unstaged_kind.as_ref(), Some(FileChangeKind::Untracked));
        GitFileActionAvailability {
            stage: self.unstaged_kind.is_some(),
            unstage: self.staged_kind.is_some(),
            discard: (self.staged_kind.is_some() || self.unstaged_kind.is_some()) && !untracked,
            delete: untracked,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
pub enum DiffSource {
    Staged,
    Unstaged,
}

impl DiffSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Staged => "Staged",
            Self::Unstaged => "Working tree",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Added,
    Removed,
    Context,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineRange {
    pub start: u32,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub kind: DiffLineKind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub old_range: LineRange,
    pub new_range: LineRange,
    pub lines: Vec<DiffLine>,
    pub raw: Vec<u8>,
    pub fingerprint: GitHunkFingerprint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDiff {
    pub path: PathBuf,
    pub source: DiffSource,
    pub file_header: Vec<u8>,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitPatchEnvelope {
    pub path: PathBuf,
    pub source: DiffSource,
    pub file_header: Vec<u8>,
    pub hunks: Vec<DiffHunk>,
}

impl From<&GitDiff> for GitPatchEnvelope {
    fn from(diff: &GitDiff) -> Self {
        Self {
            path: diff.path.clone(),
            source: diff.source,
            file_header: diff.file_header.clone(),
            hunks: diff.hunks.clone(),
        }
    }
}

impl GitPatchEnvelope {
    pub fn patch_for(&self, fingerprint: GitHunkFingerprint) -> Option<Vec<u8>> {
        let hunk = self
            .hunks
            .iter()
            .find(|hunk| hunk.fingerprint == fingerprint)?;
        let mut patch = Vec::with_capacity(self.file_header.len() + hunk.raw.len());
        patch.extend_from_slice(&self.file_header);
        patch.extend_from_slice(&hunk.raw);
        Some(patch)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitWorktreeRecord {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub head: String,
    pub current: bool,
    pub locked: bool,
    pub prunable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitSnapshot {
    pub branch: String,
    pub ahead: usize,
    pub behind: usize,
    pub has_upstream: bool,
    pub branches: Vec<String>,
    pub remote_branches: Vec<String>,
    pub remote_branch_catalog: Vec<GitRemoteBranchRef>,
    pub local_tracking_branches: Vec<GitLocalTrackingBranch>,
    pub worktrees: Vec<GitWorktreeRecord>,
    pub remotes: Vec<String>,
    pub remote_catalog: Vec<GitRemoteDescriptor>,
    pub tracking: GitTrackingProjection,
    pub merge_in_progress: bool,
    pub files: Vec<GitFileStatus>,
    pub reviews: Vec<GitFileReview>,
    pub diffs: Vec<GitDiff>,
    pub status_truncated: bool,
}

impl GitSnapshot {
    pub fn current_branch(&self) -> Option<&str> {
        (!self.branch.is_empty()).then_some(self.branch.as_str())
    }

    pub fn is_detached(&self) -> bool {
        self.branch.is_empty()
    }

    pub fn remote(&self, name: &str) -> Option<&GitRemoteDescriptor> {
        self.remote_catalog
            .iter()
            .find(|remote| remote.name == name)
    }

    pub fn remote_branch(&self, short_name: &str) -> Option<&GitRemoteBranchRef> {
        self.remote_branch_catalog
            .iter()
            .find(|branch| branch.short_name() == short_name)
    }

    pub fn local_tracking_branch_for(
        &self,
        remote_branch: &GitRemoteBranchRef,
    ) -> Option<&GitLocalTrackingBranch> {
        self.local_tracking_branches.iter().find(|tracking| {
            tracking.upstream.remote == remote_branch.remote
                && tracking.upstream.branch == remote_branch.branch
        })
    }

    pub fn worktree_for_branch(&self, branch: &str) -> Option<&GitWorktreeRecord> {
        self.worktrees
            .iter()
            .find(|worktree| worktree.branch.as_deref() == Some(branch))
    }

    pub fn has_conflicts(&self) -> bool {
        self.files
            .iter()
            .any(|file| file.kind == FileChangeKind::Conflicted)
            || self.reviews.iter().any(|review| review.conflicted)
    }

    pub fn line_change_counts(&self) -> (usize, usize) {
        self.reviews
            .iter()
            .fold((0, 0), |(added, removed), review| {
                (
                    added
                        .saturating_add(review.staged_stats.added)
                        .saturating_add(review.unstaged_stats.added),
                    removed
                        .saturating_add(review.staged_stats.removed)
                        .saturating_add(review.unstaged_stats.removed),
                )
            })
    }

    pub fn default_expanded_paths(&self) -> HashSet<PathBuf> {
        self.reviews
            .iter()
            .filter(|review| review.expands_by_default())
            .take(DEFAULT_EXPANDED_REVIEW_LIMIT)
            .map(|review| review.path.clone())
            .collect()
    }

    fn review_metadata_eq(&self, other: &Self) -> bool {
        self.branch == other.branch
            && self.ahead == other.ahead
            && self.behind == other.behind
            && self.has_upstream == other.has_upstream
            && self.branches == other.branches
            && self.remote_branches == other.remote_branches
            && self.remote_branch_catalog == other.remote_branch_catalog
            && self.local_tracking_branches == other.local_tracking_branches
            && self.worktrees == other.worktrees
            && self.remotes == other.remotes
            && self.remote_catalog == other.remote_catalog
            && self.tracking == other.tracking
            && self.merge_in_progress == other.merge_in_progress
            && self.files == other.files
            && self.reviews == other.reviews
            && self.status_truncated == other.status_truncated
    }

    fn repository_metadata_eq(&self, other: &Self) -> bool {
        self.branch == other.branch
            && self.ahead == other.ahead
            && self.behind == other.behind
            && self.has_upstream == other.has_upstream
            && self.branches == other.branches
            && self.remote_branches == other.remote_branches
            && self.remote_branch_catalog == other.remote_branch_catalog
            && self.local_tracking_branches == other.local_tracking_branches
            && self.worktrees == other.worktrees
            && self.remotes == other.remotes
            && self.remote_catalog == other.remote_catalog
            && self.tracking == other.tracking
            && self.merge_in_progress == other.merge_in_progress
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GitPatchKey {
    pub path: PathBuf,
    pub source: DiffSource,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GitPatchDestination {
    #[default]
    Stable,
    Transaction(GitPresentationGeneration),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GitPatchJob {
    pub key: GitPatchKey,
    pub destination: GitPatchDestination,
}

impl GitPatchJob {
    pub fn stable(key: GitPatchKey) -> Self {
        Self {
            key,
            destination: GitPatchDestination::Stable,
        }
    }

    fn transaction(key: GitPatchKey, generation: GitPresentationGeneration) -> Self {
        Self {
            key,
            destination: GitPatchDestination::Transaction(generation),
        }
    }
}

impl GitPatchKey {
    pub fn new(path: PathBuf, source: DiffSource) -> Self {
        Self { path, source }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitPatchState {
    Loading,
    Loaded(GitDiff),
    Refreshing(GitDiff),
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GitReviewStats {
    pub staged: GitLineStats,
    pub unstaged: GitLineStats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GitDiffViewport {
    pub offset: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitStatsState {
    Loading,
    Loaded(GitReviewStats),
    Failed(String),
}

impl GitPatchState {
    pub fn visible_diff(&self) -> Option<&GitDiff> {
        match self {
            Self::Loaded(diff) | Self::Refreshing(diff) => Some(diff),
            Self::Loading | Self::Failed(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
struct GitPresentationTransaction {
    generation: GitPresentationGeneration,
    catalog: GitStatusCatalog,
    header: GitSnapshot,
    required_patches: HashSet<GitPatchKey>,
    replacement_patches: HashMap<GitPatchKey, GitPatchState>,
    anchor: Option<GitPresentationAnchor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GitPresentationAnchor {
    pub path: PathBuf,
    pub absolute_scroll_y: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitPresentationApplyResult {
    pub visible_changed: bool,
    pub completed: bool,
    pub anchor: Option<GitPresentationAnchor>,
    pub error: Option<String>,
    pub retry_refresh: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitMutationScope {
    pub project_id: ProjectId,
    pub inspector: InspectorWorkspaceScope,
    pub repository_generation: RootGeneration,
    pub repository_fingerprint: GitSnapshotFingerprint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRepositoryInitializationScope {
    pub project_id: ProjectId,
    pub inspector: InspectorWorkspaceScope,
    pub context_generation: RootGeneration,
    pub inspected_path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRepositoryDiscoveryResult {
    pub scope: GitRepositoryInitializationScope,
    pub discovery: GitRepositoryDiscovery,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRepositoryInitializationResult {
    pub scope: GitRepositoryInitializationScope,
    pub result: Result<GitRepositoryInitializationOutcome, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHunkTarget {
    pub path: PathBuf,
    pub source: DiffSource,
    pub fingerprint: GitHunkFingerprint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitFileMutation {
    Stage(PathBuf),
    Unstage(PathBuf),
    Revert(PathBuf),
    DeleteUntracked(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitHunkMutation {
    Stage(GitHunkTarget),
    Unstage(GitHunkTarget),
    RevertWorkingTree(GitHunkTarget),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitIndexMutation {
    StageAll,
    UnstageAll,
    DiscardAll,
    DeleteAllUntracked(Vec<PathBuf>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitConflictSide {
    Target,
    Incoming,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitConflictMutation {
    Keep {
        path: PathBuf,
        side: GitConflictSide,
    },
    MarkResolved {
        path: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCommitRequest {
    pub subject: String,
    pub body: String,
    pub staged_fingerprint: GitSnapshotFingerprint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitBranchRef {
    pub name: String,
    pub oid: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRevisionRef {
    /// Revision passed to Git. This is a branch name for ordinary sources and
    /// the exact HEAD object ID for a detached worktree.
    pub revision: String,
    /// Human-facing identity retained through conflict recovery.
    pub label: String,
    pub oid: String,
    pub worktree: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitMergeRequest {
    pub root: PathBuf,
    pub source: GitRevisionRef,
    pub target: GitBranchRef,
    pub repository_fingerprint: GitSnapshotFingerprint,
    pub cleanup: GitMergeCleanup,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GitMergeCleanup {
    #[default]
    KeepSource,
    DeleteSourceBranch,
    RemoveSourceWorktree,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitMergePreviewRequest {
    pub root: PathBuf,
    pub source: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitBranchMutation {
    Create {
        name: String,
        start_point: Option<String>,
        switch_after_creation: bool,
    },
    Switch {
        name: String,
    },
    Rename {
        current_name: String,
        new_name: String,
    },
    DeleteMerged {
        name: String,
    },
    Merge(GitMergeRequest),
    ContinueMerge,
    AbortMerge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitWorktreeBranch {
    Existing(String),
    New {
        name: String,
        start_point: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitWorktreeMutation {
    Create {
        path: PathBuf,
        branch: GitWorktreeBranch,
    },
    RemoveClean {
        path: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFetchRequest {
    pub remote: GitRemoteDescriptor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitPushRequest {
    pub local: GitLocalBranchRef,
    pub destination: GitRemoteBranchRef,
    pub set_upstream: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitPullRequest {
    pub local: GitLocalBranchRef,
    pub upstream: GitRemoteBranchRef,
    pub relationship: GitTrackingRelationship,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitTrackingBranchRequest {
    pub remote_branch: GitRemoteBranchRef,
    pub local_branch: String,
    pub switch_after_creation: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitRemoteMutation {
    Fetch(GitFetchRequest),
    Push(GitPushRequest),
    PullFastForwardOnly(GitPullRequest),
    CreateTrackingBranch(GitTrackingBranchRequest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitRepositoryMutation {
    Branch(GitBranchMutation),
    Worktree(GitWorktreeMutation),
    Remote(GitRemoteMutation),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitMutation {
    File(GitFileMutation),
    Hunk(GitHunkMutation),
    Conflict(GitConflictMutation),
    Index(GitIndexMutation),
    Commit(GitCommitRequest),
    Repository(GitRepositoryMutation),
}

pub type GitBackendMutation = GitMutation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitOperationKind {
    RepositoryState,
    BranchCatalog,
    MergePreview,
    ConflictRead,
    Mutation,
    Fetch,
    Push,
    Pull,
    CreateTrackingBranch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitBackendErrorKind {
    Busy,
    Stale,
    InvalidReference,
    DirtyWorktree,
    BranchCheckedOutElsewhere,
    UnmergedBranch,
    Conflict,
    Cancelled,
    Authentication,
    UnavailableRemote,
    Diverged,
    NoUpstream,
    Timeout,
    Unsupported,
    CommandFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitBackendError {
    pub kind: GitBackendErrorKind,
    pub operation: GitOperationKind,
    pub summary: String,
    pub remediation: Option<String>,
    pub diagnostic: Option<String>,
}

impl GitBackendError {
    pub fn user_message(&self) -> String {
        self.remediation.as_ref().map_or_else(
            || self.summary.clone(),
            |help| format!("{}\n{help}", self.summary),
        )
    }

    fn command(operation: GitOperationKind, diagnostic: String) -> Self {
        let lower = diagnostic.to_ascii_lowercase();
        let (kind, summary, remediation) = if lower.contains("operation cancelled") {
            (
                GitBackendErrorKind::Cancelled,
                "Git operation cancelled.".to_owned(),
                None,
            )
        } else if lower.contains("authentication failed")
            || lower.contains("could not read username")
            || lower.contains("permission denied (publickey)")
        {
            (
                GitBackendErrorKind::Authentication,
                "Git authentication was not accepted by the selected remote.".to_owned(),
                Some("Check the system credential helper or SSH key for this remote, then try again.".to_owned()),
            )
        } else if lower.contains("could not resolve host")
            || lower.contains("repository not found")
            || lower.contains("does not appear to be a git repository")
            || lower.contains("unable to access")
        {
            (
                GitBackendErrorKind::UnavailableRemote,
                "The selected Git remote is unavailable.".to_owned(),
                Some("Check the remote URL and network connection, then try again.".to_owned()),
            )
        } else if lower.contains("timed out") {
            (
                GitBackendErrorKind::Timeout,
                "The Git network operation timed out.".to_owned(),
                Some("Try again, or use a terminal if this remote requires a longer interactive operation.".to_owned()),
            )
        } else if lower.contains("non-fast-forward") || lower.contains("have diverged") {
            (
                GitBackendErrorKind::Diverged,
                "The local branch and remote branch have diverged.".to_owned(),
                Some(
                    "Fetch, then merge or rebase explicitly before pushing or pulling.".to_owned(),
                ),
            )
        } else if lower.contains("resolve every conflicted file") {
            (
                GitBackendErrorKind::Conflict,
                "Every conflicted file must be resolved before the merge can continue.".to_owned(),
                Some(
                    "Choose a side or resolve each file in the editor, then continue the merge."
                        .to_owned(),
                ),
            )
        } else if lower.contains("hunk changed") || lower.contains("changed before the operation") {
            (
                GitBackendErrorKind::Stale,
                "The selected Git content changed before the operation could run.".to_owned(),
                Some("Refresh and try the operation again.".to_owned()),
            )
        } else if lower.contains("not fully merged") {
            (
                GitBackendErrorKind::UnmergedBranch,
                "This branch is not fully merged into the selected target.".to_owned(),
                Some("Merge it into the intended target before deleting it.".to_owned()),
            )
        } else if lower.contains("already checked out") {
            (
                GitBackendErrorKind::BranchCheckedOutElsewhere,
                "This branch is checked out in another worktree.".to_owned(),
                Some("Open that worktree to operate on the branch.".to_owned()),
            )
        } else if lower.contains("would be overwritten by checkout")
            || lower.contains("local changes")
        {
            (
                GitBackendErrorKind::DirtyWorktree,
                "Local changes prevent switching to the selected target branch.".to_owned(),
                Some("Commit or discard the blocking changes, then try again.".to_owned()),
            )
        } else if lower.contains("clean worktree") {
            (
                GitBackendErrorKind::DirtyWorktree,
                "This worktree is not clean and cannot be removed safely.".to_owned(),
                Some("Commit, move, or discard its changes before removing it.".to_owned()),
            )
        } else if lower.contains("cannot remove itself") {
            (
                GitBackendErrorKind::Unsupported,
                "The active worktree cannot remove itself.".to_owned(),
                Some("Open a different worktree, then remove this one.".to_owned()),
            )
        } else if lower.contains("unknown revision")
            || lower.contains("not a valid branch")
            || lower.contains("ambiguous argument")
        {
            (
                GitBackendErrorKind::InvalidReference,
                "The selected Git reference is no longer valid.".to_owned(),
                Some("Refresh the branch catalog and choose it again.".to_owned()),
            )
        } else {
            (
                GitBackendErrorKind::CommandFailed,
                "Git could not complete the repository operation.".to_owned(),
                None,
            )
        };
        Self {
            kind,
            operation,
            summary,
            remediation,
            diagnostic: Some(redact_git_diagnostic(&diagnostic)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitMergeState {
    pub source: String,
    pub target: String,
    pub conflicts: Vec<PathBuf>,
    pub entries: Vec<GitConflictEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitOperationOutcome {
    NoChange,
    Changed,
    MergeConflicted(GitMergeState),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRepositoryStateRequest {
    pub root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitBranchCatalogRequest {
    pub root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConflictRequest {
    pub root: PathBuf,
    pub source: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConflictEntry {
    pub path: PathBuf,
    pub target_text: Option<String>,
    pub incoming_text: Option<String>,
    pub binary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConflictComparisonRow {
    pub target_line: Option<usize>,
    pub target_text: Option<String>,
    pub incoming_line: Option<usize>,
    pub incoming_text: Option<String>,
    pub equal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConflictComparison {
    pub rows: Vec<GitConflictComparisonRow>,
    pub truncated: bool,
}

pub fn compare_conflict_text(target: &str, incoming: &str) -> GitConflictComparison {
    const MAX_SIDE_LINES: usize = 300;
    let target_lines = target.lines().take(MAX_SIDE_LINES).collect::<Vec<_>>();
    let incoming_lines = incoming.lines().take(MAX_SIDE_LINES).collect::<Vec<_>>();
    let truncated =
        target.lines().count() > MAX_SIDE_LINES || incoming.lines().count() > MAX_SIDE_LINES;
    let n = target_lines.len();
    let m = incoming_lines.len();
    let mut lcs = vec![vec![0_u16; m + 1]; n + 1];
    for left in (0..n).rev() {
        for right in (0..m).rev() {
            lcs[left][right] = if target_lines[left] == incoming_lines[right] {
                lcs[left + 1][right + 1].saturating_add(1)
            } else {
                lcs[left + 1][right].max(lcs[left][right + 1])
            };
        }
    }

    let mut rows = Vec::new();
    let (mut left, mut right) = (0, 0);
    while left < n || right < m {
        if left < n && right < m && target_lines[left] == incoming_lines[right] {
            rows.push(GitConflictComparisonRow {
                target_line: Some(left + 1),
                target_text: Some(target_lines[left].to_owned()),
                incoming_line: Some(right + 1),
                incoming_text: Some(incoming_lines[right].to_owned()),
                equal: true,
            });
            left += 1;
            right += 1;
            continue;
        }

        let (block_left, block_right) = (left, right);
        while left < n || right < m {
            if left < n && right < m && target_lines[left] == incoming_lines[right] {
                break;
            }
            if right == m || (left < n && lcs[left + 1][right] >= lcs[left][right + 1]) {
                left += 1;
            } else {
                right += 1;
            }
        }
        let width = (left - block_left).max(right - block_right);
        for offset in 0..width {
            let target_index = block_left + offset;
            let incoming_index = block_right + offset;
            rows.push(GitConflictComparisonRow {
                target_line: (target_index < left).then_some(target_index + 1),
                target_text: (target_index < left).then(|| target_lines[target_index].to_owned()),
                incoming_line: (incoming_index < right).then_some(incoming_index + 1),
                incoming_text: (incoming_index < right)
                    .then(|| incoming_lines[incoming_index].to_owned()),
                equal: false,
            });
        }
    }
    GitConflictComparison { rows, truncated }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConflictSet {
    pub source: String,
    pub target: String,
    pub entries: Vec<GitConflictEntry>,
}

#[derive(Clone, Debug)]
pub struct GitBranchCatalog {
    pub local: Vec<String>,
    pub remote: Vec<String>,
    pub worktrees: Vec<GitWorktreeRecord>,
}

pub trait GitBackend: Send + Sync {
    fn repository_state(
        &self,
        request: GitRepositoryStateRequest,
    ) -> Result<GitSnapshot, GitBackendError>;

    fn branch_catalog(
        &self,
        request: GitBranchCatalogRequest,
    ) -> Result<GitBranchCatalog, GitBackendError>;

    fn merge_preview(
        &self,
        request: GitMergePreviewRequest,
    ) -> Result<GitMergePreview, GitBackendError>;

    fn conflicts(&self, request: GitConflictRequest) -> Result<GitConflictSet, GitBackendError>;

    fn mutate(
        &self,
        root: &Path,
        request: &GitBackendMutation,
    ) -> Result<GitOperationOutcome, GitBackendError>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemGitBackend;

impl GitMutation {
    pub fn description(&self) -> String {
        match self {
            Self::File(GitFileMutation::Stage(path)) => format!("Staging {}", path.display()),
            Self::File(GitFileMutation::Unstage(path)) => {
                format!("Unstaging {}", path.display())
            }
            Self::File(GitFileMutation::Revert(path)) => format!("Reverting {}", path.display()),
            Self::File(GitFileMutation::DeleteUntracked(path)) => {
                format!("Deleting {}", path.display())
            }
            Self::Hunk(GitHunkMutation::Stage(_)) => "Staging hunk".to_owned(),
            Self::Hunk(GitHunkMutation::Unstage(_)) => "Unstaging hunk".to_owned(),
            Self::Hunk(GitHunkMutation::RevertWorkingTree(_)) => "Reverting hunk".to_owned(),
            Self::Conflict(GitConflictMutation::Keep { path, side }) => format!(
                "Keeping {} version of {}",
                match side {
                    GitConflictSide::Target => "target",
                    GitConflictSide::Incoming => "incoming",
                },
                path.display()
            ),
            Self::Conflict(GitConflictMutation::MarkResolved { path }) => {
                format!("Marking {} resolved", path.display())
            }
            Self::Index(GitIndexMutation::StageAll) => "Staging all files".to_owned(),
            Self::Index(GitIndexMutation::UnstageAll) => "Unstaging all files".to_owned(),
            Self::Index(GitIndexMutation::DiscardAll) => "Discarding tracked changes".to_owned(),
            Self::Index(GitIndexMutation::DeleteAllUntracked(paths)) => {
                format!("Deleting {} untracked files", paths.len())
            }
            Self::Commit(_) => "Committing changes".to_owned(),
            Self::Repository(GitRepositoryMutation::Branch(mutation)) => match mutation {
                GitBranchMutation::Create { name, .. } => format!("Creating branch {name}"),
                GitBranchMutation::Switch { name } => format!("Switching to {name}"),
                GitBranchMutation::Rename { new_name, .. } => {
                    format!("Renaming branch to {new_name}")
                }
                GitBranchMutation::DeleteMerged { name } => {
                    format!("Deleting merged branch {name}")
                }
                GitBranchMutation::Merge(request) => format!(
                    "Merging {} into {}",
                    request.source.label, request.target.name
                ),
                GitBranchMutation::ContinueMerge => "Continuing merge".to_owned(),
                GitBranchMutation::AbortMerge => "Aborting merge".to_owned(),
            },
            Self::Repository(GitRepositoryMutation::Worktree(mutation)) => match mutation {
                GitWorktreeMutation::Create { path, .. } => {
                    format!("Creating worktree {}", path.display())
                }
                GitWorktreeMutation::RemoveClean { path } => {
                    format!("Removing worktree {}", path.display())
                }
            },
            Self::Repository(GitRepositoryMutation::Remote(mutation)) => match mutation {
                GitRemoteMutation::Fetch(request) => {
                    format!("Fetching {}", request.remote.name)
                }
                GitRemoteMutation::Push(request) => format!(
                    "Pushing {} to {}",
                    request.local.name,
                    request.destination.short_name()
                ),
                GitRemoteMutation::PullFastForwardOnly(request) => {
                    format!("Pulling {}", request.upstream.short_name())
                }
                GitRemoteMutation::CreateTrackingBranch(request) => format!(
                    "Creating {} from {}",
                    request.local_branch,
                    request.remote_branch.short_name()
                ),
            },
        }
    }

    pub(crate) fn success_message(&self) -> String {
        match self {
            Self::File(GitFileMutation::Stage(path)) => format!("Staged {}", path.display()),
            Self::File(GitFileMutation::Unstage(path)) => format!("Unstaged {}", path.display()),
            Self::File(GitFileMutation::Revert(path)) => {
                format!("Reverted all changes in {}", path.display())
            }
            Self::File(GitFileMutation::DeleteUntracked(path)) => {
                format!("Deleted untracked file {}", path.display())
            }
            Self::Hunk(GitHunkMutation::Stage(_)) => "Staged hunk".to_owned(),
            Self::Hunk(GitHunkMutation::Unstage(_)) => "Unstaged hunk".to_owned(),
            Self::Hunk(GitHunkMutation::RevertWorkingTree(_)) => "Reverted hunk".to_owned(),
            Self::Conflict(GitConflictMutation::Keep { path, side }) => format!(
                "Kept {} version of {}",
                match side {
                    GitConflictSide::Target => "target",
                    GitConflictSide::Incoming => "incoming",
                },
                path.display()
            ),
            Self::Conflict(GitConflictMutation::MarkResolved { path }) => {
                format!("Marked {} resolved", path.display())
            }
            Self::Index(GitIndexMutation::StageAll) => "Staged all files".to_owned(),
            Self::Index(GitIndexMutation::UnstageAll) => "Unstaged all files".to_owned(),
            Self::Index(GitIndexMutation::DiscardAll) => "Discarded tracked changes".to_owned(),
            Self::Index(GitIndexMutation::DeleteAllUntracked(paths)) => {
                format!("Deleted {} untracked files", paths.len())
            }
            Self::Commit(_) => "Committed changes".to_owned(),
            Self::Repository(GitRepositoryMutation::Branch(mutation)) => match mutation {
                GitBranchMutation::Create {
                    name,
                    switch_after_creation: true,
                    ..
                } => format!("Created and switched to branch {name}"),
                GitBranchMutation::Create { name, .. } => format!("Created branch {name}"),
                GitBranchMutation::Switch { name } => format!("Switched to {name}"),
                GitBranchMutation::Rename { new_name, .. } => {
                    format!("Renamed branch to {new_name}")
                }
                GitBranchMutation::DeleteMerged { name } => {
                    format!("Deleted merged branch {name}")
                }
                GitBranchMutation::Merge(request) => {
                    let cleanup = match request.cleanup {
                        GitMergeCleanup::KeepSource => "",
                        GitMergeCleanup::DeleteSourceBranch => " and deleted the source branch",
                        GitMergeCleanup::RemoveSourceWorktree => " and removed the source worktree",
                    };
                    format!(
                        "Merged {} into {}{}",
                        request.source.label, request.target.name, cleanup
                    )
                }
                GitBranchMutation::ContinueMerge => "Completed merge".to_owned(),
                GitBranchMutation::AbortMerge => "Aborted merge".to_owned(),
            },
            Self::Repository(GitRepositoryMutation::Worktree(mutation)) => match mutation {
                GitWorktreeMutation::Create { path, .. } => {
                    format!("Created worktree {}", path.display())
                }
                GitWorktreeMutation::RemoveClean { path } => {
                    format!("Removed worktree {}", path.display())
                }
            },
            Self::Repository(GitRepositoryMutation::Remote(mutation)) => match mutation {
                GitRemoteMutation::Fetch(request) => {
                    format!("Fetched {}", request.remote.name)
                }
                GitRemoteMutation::Push(request) => format!(
                    "Pushed {} to {}",
                    request.local.name,
                    request.destination.short_name()
                ),
                GitRemoteMutation::PullFastForwardOnly(request) => {
                    format!("Fast-forwarded from {}", request.upstream.short_name())
                }
                GitRemoteMutation::CreateTrackingBranch(request) => format!(
                    "Created {} tracking {}",
                    request.local_branch,
                    request.remote_branch.short_name()
                ),
            },
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::File(
                GitFileMutation::Stage(path)
                | GitFileMutation::Unstage(path)
                | GitFileMutation::Revert(path)
                | GitFileMutation::DeleteUntracked(path),
            ) => Some(path),
            Self::Hunk(
                GitHunkMutation::Stage(target)
                | GitHunkMutation::Unstage(target)
                | GitHunkMutation::RevertWorkingTree(target),
            ) => Some(&target.path),
            Self::Conflict(
                GitConflictMutation::Keep { path, .. } | GitConflictMutation::MarkResolved { path },
            ) => Some(path),
            Self::Index(_) | Self::Commit(_) | Self::Repository(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitPathPresentation {
    pub path: PathBuf,
    pub review: Option<GitReviewRecord>,
    pub stats: Option<GitReviewStats>,
    pub patches: Vec<GitDiff>,
    pub repository_fingerprint: GitRepositoryFingerprint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitMutationResult {
    pub scope: GitMutationScope,
    pub mutation: GitMutation,
    pub result: Result<GitOperationOutcome, GitBackendError>,
    pub path_presentation: Option<Result<GitPathPresentation, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitAction {
    Push {
        branch: String,
        set_upstream: bool,
    },
    Pull {
        branch: String,
        set_upstream: bool,
    },
    CheckoutBranch {
        name: String,
    },
    CreateBranch {
        name: String,
        switch_after_creation: bool,
    },
}

impl GitAction {
    pub fn description(&self) -> String {
        match self {
            Self::Push { branch, .. } => format!("Pushing {branch}"),
            Self::Pull { branch, .. } => format!("Pulling {branch}"),
            Self::CheckoutBranch { name } => format!("Switching to {name}"),
            Self::CreateBranch { name, .. } => format!("Creating {name}"),
        }
    }

    fn success_message(&self, stdout: &str) -> String {
        let stdout = stdout.trim();
        if !stdout.is_empty() {
            return stdout.to_owned();
        }
        match self {
            Self::Push { branch, .. } => format!("Pushed {branch}"),
            Self::Pull { branch, .. } => format!("Pulled {branch}"),
            Self::CheckoutBranch { name } => format!("Switched to {name}"),
            Self::CreateBranch {
                name,
                switch_after_creation: true,
            } => format!("Created and switched to branch {name}"),
            Self::CreateBranch {
                name,
                switch_after_creation: false,
            } => format!(
                "Created branch {name} without switching; complete the current Git operation before changing branches"
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitConfirmation {
    DiscardFile(PathBuf),
    DeleteUntrackedFile(PathBuf),
    RevertHunk(GitHunkTarget),
    UnstageAll,
    DiscardAll,
    DeleteAllUntracked(Vec<PathBuf>),
    AbortMerge,
    RemoveWorktree(PathBuf),
}

impl GitConfirmation {
    pub fn title(&self) -> &'static str {
        match self {
            Self::DiscardFile(_) => "Revert all file changes?",
            Self::DeleteUntrackedFile(_) => "Delete untracked file?",
            Self::RevertHunk(_) => "Revert this hunk?",
            Self::UnstageAll => "Unstage all changes?",
            Self::DiscardAll => "Discard all tracked changes?",
            Self::DeleteAllUntracked(_) => "Delete all untracked files?",
            Self::AbortMerge => "Abort the current merge?",
            Self::RemoveWorktree(_) => "Remove this clean worktree?",
        }
    }

    pub fn confirm_label(&self) -> &'static str {
        match self {
            Self::DiscardFile(_) => "Revert",
            Self::DeleteUntrackedFile(_) => "Delete file",
            Self::RevertHunk(_) => "Revert hunk",
            Self::UnstageAll => "Unstage all",
            Self::DiscardAll => "Discard all",
            Self::DeleteAllUntracked(_) => "Delete files",
            Self::AbortMerge => "Abort merge",
            Self::RemoveWorktree(_) => "Remove worktree",
        }
    }

    pub fn mutation(&self) -> GitMutation {
        match self {
            Self::DiscardFile(path) => GitMutation::File(GitFileMutation::Revert(path.clone())),
            Self::DeleteUntrackedFile(path) => {
                GitMutation::File(GitFileMutation::DeleteUntracked(path.clone()))
            }
            Self::RevertHunk(target) => {
                GitMutation::Hunk(GitHunkMutation::RevertWorkingTree(target.clone()))
            }
            Self::UnstageAll => GitMutation::Index(GitIndexMutation::UnstageAll),
            Self::DiscardAll => GitMutation::Index(GitIndexMutation::DiscardAll),
            Self::DeleteAllUntracked(paths) => {
                GitMutation::Index(GitIndexMutation::DeleteAllUntracked(paths.clone()))
            }
            Self::AbortMerge => GitMutation::Repository(GitRepositoryMutation::Branch(
                GitBranchMutation::AbortMerge,
            )),
            Self::RemoveWorktree(path) => GitMutation::Repository(GitRepositoryMutation::Worktree(
                GitWorktreeMutation::RemoveClean { path: path.clone() },
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitPendingConfirmation {
    pub scope: GitMutationScope,
    pub confirmation: GitConfirmation,
}

#[derive(Clone, Debug, Default)]
pub struct GitRepositoryService {
    pub snapshot: Option<GitSnapshot>,
    pub merge_state: Option<GitMergeState>,
    pub catalog: GitStatusCatalog,
    pub stats: HashMap<PathBuf, GitStatsState>,
    pub patches: HashMap<GitPatchKey, GitPatchState>,
    pub pending_action: Option<String>,
    pub active_mutation: Option<GitMutationScope>,
    pub error: Option<String>,
    pub initialization_scope: Option<GitRepositoryInitializationScope>,
    pub initialization_error: Option<String>,
    refresh_generation: u64,
    refresh_in_flight: bool,
    refresh_requested_while_in_flight: bool,
    last_repository_fingerprint: Option<GitRepositoryFingerprint>,
    refreshing_after_action: bool,
    presentation_generation: GitPresentationGeneration,
    presentation_transaction: Option<GitPresentationTransaction>,
    presentation_stale: bool,
    presentation_recovery_attempted: bool,
    mutation_anchor: Option<GitPresentationAnchor>,
    catalog_header: Option<GitSnapshot>,
    shadow_catalog: Option<GitStatusCatalog>,
    shadow_header: Option<GitSnapshot>,
    stat_queue: VecDeque<PathBuf>,
    stat_in_flight: HashSet<PathBuf>,
    stat_touch_order: VecDeque<PathBuf>,
    patch_queue: VecDeque<GitPatchJob>,
    patch_in_flight: HashSet<GitPatchJob>,
    superseded_stable_patch_results: HashSet<GitPatchKey>,
    patch_touch_order: VecDeque<GitPatchKey>,
    catalog_cancellation: Option<GitCatalogCancellation>,
    network_cancellation: Option<GitNetworkCancellation>,
    last_successful_fetch: Option<SystemTime>,
    pending_catalog_records: VecDeque<GitReviewRecord>,
    catalog_completion_pending: bool,
    catalog_continuation_pending: bool,
    pub catalog_ingestion_metrics: GitCatalogIngestionMetrics,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GitCatalogIngestionMetrics {
    pub last_records: usize,
    pub max_records: usize,
    pub last_elapsed: Duration,
    pub max_elapsed: Duration,
}

impl GitCatalogIngestionMetrics {
    pub fn last_record_budget_satisfied(self) -> bool {
        self.last_records <= GIT_CATALOG_RECORD_BUDGET
    }
}

impl GitRepositoryService {
    pub fn begin_initialization(
        &mut self,
        scope: GitRepositoryInitializationScope,
    ) -> Result<(), String> {
        if self.initialization_scope.is_some() {
            return Err("Repository initialization is already in progress.".to_owned());
        }
        self.initialization_scope = Some(scope);
        self.initialization_error = None;
        Ok(())
    }

    pub fn finish_initialization(
        &mut self,
        scope: &GitRepositoryInitializationScope,
        error: Option<String>,
    ) -> bool {
        if self.initialization_scope.as_ref() != Some(scope) {
            return false;
        }
        self.initialization_scope = None;
        self.initialization_error = error;
        true
    }

    pub fn mark_merge_path_resolved(&mut self, path: &Path) {
        if let Some(merge_state) = self.merge_state.as_mut() {
            merge_state.conflicts.retain(|conflict| conflict != path);
            merge_state.entries.retain(|entry| entry.path != path);
        }
    }

    pub fn mutation_actions_enabled(&self) -> bool {
        self.active_mutation.is_none()
            && !self.refreshing_after_action
            && !self.refresh_in_flight
            && !self.presentation_stale
    }

    pub const fn mutation_refresh_in_progress(&self) -> bool {
        self.refreshing_after_action
    }

    pub const fn presentation_generation(&self) -> GitPresentationGeneration {
        self.presentation_generation
    }

    pub fn presentation_reconciling(&self) -> bool {
        self.presentation_transaction.is_some()
    }

    pub fn mutation_fingerprint(&self) -> GitSnapshotFingerprint {
        let mut value = self.catalog.fingerprint.0;
        if let Some(snapshot) = &self.snapshot {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            snapshot.branch.hash(&mut hasher);
            snapshot.ahead.hash(&mut hasher);
            snapshot.behind.hash(&mut hasher);
            value ^= hasher.finish();
        }
        GitSnapshotFingerprint(value)
    }

    pub fn begin_mutation(
        &mut self,
        scope: GitMutationScope,
        description: String,
    ) -> Result<(), String> {
        if self.active_mutation.is_some() {
            return Err("Another Git operation is already in progress.".to_owned());
        }
        if self.refreshing_after_action {
            return Err("Git state is refreshing. Try again in a moment.".to_owned());
        }
        if self.refresh_in_flight {
            return Err("Git state is refreshing. Try again in a moment.".to_owned());
        }
        self.active_mutation = Some(scope);
        self.pending_action = Some(description);
        self.error = None;
        Ok(())
    }

    pub fn finish_mutation(&mut self, scope: GitMutationScope) {
        if self.active_mutation == Some(scope) {
            self.active_mutation = None;
            self.pending_action = None;
            self.network_cancellation = None;
        }
    }

    pub fn begin_network_operation(&mut self) -> GitNetworkCancellation {
        let cancellation = GitNetworkCancellation::default();
        self.network_cancellation = Some(cancellation.clone());
        cancellation
    }

    pub fn cancel_network_operation(&mut self) -> bool {
        self.network_cancellation
            .as_ref()
            .is_some_and(|cancellation| {
                cancellation.cancel();
                true
            })
    }

    pub fn network_operation_active(&self) -> bool {
        self.network_cancellation.is_some()
    }

    pub fn begin_refresh(&mut self) -> u64 {
        self.refresh_generation = self.refresh_generation.saturating_add(1);
        self.refresh_in_flight = true;
        self.refresh_generation
    }

    pub fn begin_catalog_refresh(&mut self) -> u64 {
        if let Some(cancellation) = self.catalog_cancellation.take() {
            cancellation.cancel();
        }
        self.presentation_transaction = None;
        self.patch_queue
            .retain(|job| matches!(job.destination, GitPatchDestination::Stable));
        self.patch_in_flight
            .retain(|job| matches!(job.destination, GitPatchDestination::Stable));
        self.catalog_cancellation = Some(GitCatalogCancellation::default());
        self.pending_catalog_records.clear();
        self.catalog_completion_pending = false;
        self.catalog_continuation_pending = false;
        self.refresh_requested_while_in_flight = false;
        let generation = self.begin_refresh();
        if self.snapshot.is_none() {
            self.catalog = GitStatusCatalog::loading(generation);
            self.catalog_header = None;
            self.shadow_catalog = None;
            self.shadow_header = None;
        } else {
            self.shadow_catalog = Some(GitStatusCatalog::loading(generation));
            self.shadow_header = None;
        }
        generation
    }

    pub fn catalog_cancellation(&self) -> GitCatalogCancellation {
        self.catalog_cancellation.clone().unwrap_or_default()
    }

    pub fn begin_catalog_refresh_if_idle(&mut self) -> Option<u64> {
        if self.refresh_in_flight {
            self.refresh_requested_while_in_flight = true;
            return None;
        }
        Some(self.begin_catalog_refresh())
    }

    pub fn accepts_refresh(&self, generation: u64) -> bool {
        self.refresh_generation == generation
    }

    pub fn finish_refresh(&mut self, generation: u64) {
        if self.accepts_refresh(generation) {
            self.refresh_in_flight = false;
        }
    }

    pub fn take_followup_refresh(&mut self) -> bool {
        !self.refresh_in_flight && std::mem::take(&mut self.refresh_requested_while_in_flight)
    }

    pub fn record_repository_fingerprint(&mut self, fingerprint: GitRepositoryFingerprint) {
        self.last_repository_fingerprint = Some(fingerprint);
    }

    pub fn repository_fingerprint_changed(&self, fingerprint: GitRepositoryFingerprint) -> bool {
        self.last_repository_fingerprint
            .is_some_and(|current| current != fingerprint)
    }

    pub fn apply_catalog_event(
        &mut self,
        event: GitCatalogEvent,
        expanded_paths: &HashSet<PathBuf>,
    ) -> Option<GitCatalogApplyResult> {
        let generation = event.generation();
        if !self.accepts_refresh(generation.0) {
            return None;
        }
        let uses_shadow = self
            .shadow_catalog
            .as_ref()
            .is_some_and(|catalog| catalog.generation == generation);
        match event {
            GitCatalogEvent::Header { mut snapshot, .. } => {
                snapshot.tracking.last_successful_fetch = self.last_successful_fetch;
                if uses_shadow {
                    self.shadow_header = Some(snapshot);
                } else {
                    self.catalog_header = Some(snapshot.clone());
                    self.snapshot = Some(snapshot);
                }
                Some(GitCatalogApplyResult {
                    visible_changed: !uses_shadow,
                    ..GitCatalogApplyResult::default()
                })
            }
            GitCatalogEvent::Batch { records, .. } => {
                debug_assert!(records.len() <= GIT_CATALOG_RECORD_BUDGET);
                self.pending_catalog_records.extend(records);
                let (record_count, elapsed) = self.drain_pending_catalog_records(uses_shadow);
                self.record_catalog_ingestion(record_count, elapsed);
                let continue_ingestion = self.schedule_catalog_continuation_if_needed();
                Some(GitCatalogApplyResult {
                    requested_patches: (!uses_shadow && record_count > 0)
                        .then(|| self.reconcile_catalog_patches(expanded_paths))
                        .unwrap_or_default()
                        .into_iter()
                        .map(GitPatchJob::stable)
                        .collect(),
                    visible_changed: !uses_shadow && record_count > 0,
                    completed: false,
                    continue_ingestion,
                    ..GitCatalogApplyResult::default()
                })
            }
            GitCatalogEvent::Continue { .. } => {
                self.catalog_continuation_pending = false;
                let (record_count, elapsed) = self.drain_pending_catalog_records(uses_shadow);
                self.record_catalog_ingestion(record_count, elapsed);
                if self.pending_catalog_records.is_empty() && self.catalog_completion_pending {
                    self.catalog_completion_pending = false;
                    let (requested_patches, visible_changed, completed) =
                        self.complete_catalog(generation, uses_shadow, expanded_paths);
                    return Some(GitCatalogApplyResult {
                        requested_patches,
                        visible_changed,
                        completed,
                        continue_ingestion: false,
                        ..GitCatalogApplyResult::default()
                    });
                }
                let continue_ingestion = self.schedule_catalog_continuation_if_needed();
                Some(GitCatalogApplyResult {
                    requested_patches: (!uses_shadow && record_count > 0)
                        .then(|| self.reconcile_catalog_patches(expanded_paths))
                        .unwrap_or_default()
                        .into_iter()
                        .map(GitPatchJob::stable)
                        .collect(),
                    visible_changed: !uses_shadow && record_count > 0,
                    completed: false,
                    continue_ingestion,
                    ..GitCatalogApplyResult::default()
                })
            }
            GitCatalogEvent::Complete { .. } => {
                if !self.pending_catalog_records.is_empty() {
                    self.catalog_completion_pending = true;
                    let continue_ingestion = self.schedule_catalog_continuation_if_needed();
                    return Some(GitCatalogApplyResult {
                        continue_ingestion,
                        ..GitCatalogApplyResult::default()
                    });
                }
                let (requested_patches, visible_changed, completed) =
                    self.complete_catalog(generation, uses_shadow, expanded_paths);
                Some(GitCatalogApplyResult {
                    requested_patches,
                    visible_changed,
                    completed,
                    continue_ingestion: false,
                    ..GitCatalogApplyResult::default()
                })
            }
            GitCatalogEvent::Failed { error, .. } => {
                if uses_shadow {
                    self.shadow_catalog = None;
                    self.shadow_header = None;
                    self.error = Some(error.clone());
                    if self.refreshing_after_action {
                        self.finish_action_refresh();
                        self.presentation_stale = true;
                    }
                } else {
                    let last_good = self.catalog.records.len();
                    self.catalog.phase = GitCatalogPhase::Failed {
                        last_good,
                        error: error.clone(),
                    };
                    self.error = Some(error.clone());
                }
                self.finish_refresh(generation.0);
                self.catalog_cancellation = None;
                let retry_refresh = uses_shadow
                    && !std::mem::replace(&mut self.presentation_recovery_attempted, true);
                Some(GitCatalogApplyResult {
                    visible_changed: !uses_shadow,
                    completed: true,
                    error: Some(error),
                    retry_refresh,
                    ..GitCatalogApplyResult::default()
                })
            }
        }
    }

    fn record_catalog_ingestion(&mut self, records: usize, elapsed: Duration) {
        self.catalog_ingestion_metrics.last_records = records;
        self.catalog_ingestion_metrics.max_records =
            self.catalog_ingestion_metrics.max_records.max(records);
        self.catalog_ingestion_metrics.last_elapsed = elapsed;
        self.catalog_ingestion_metrics.max_elapsed =
            self.catalog_ingestion_metrics.max_elapsed.max(elapsed);
    }

    fn drain_pending_catalog_records(&mut self, uses_shadow: bool) -> (usize, Duration) {
        let started = Instant::now();
        self.drain_pending_catalog_records_with_clock(uses_shadow, || started.elapsed())
    }

    fn drain_pending_catalog_records_with_clock(
        &mut self,
        uses_shadow: bool,
        mut elapsed: impl FnMut() -> Duration,
    ) -> (usize, Duration) {
        let deadline = Duration::from_millis(GIT_CATALOG_WORK_DEADLINE_MS);
        let mut processed = 0;
        let mut observed_elapsed = elapsed();
        while processed < GIT_CATALOG_RECORD_BUDGET {
            if processed > 0 && observed_elapsed >= deadline {
                break;
            }
            let Some(record) = self.pending_catalog_records.pop_front() else {
                break;
            };
            if uses_shadow {
                if let Some(catalog) = self.shadow_catalog.as_mut() {
                    catalog.push_record(record, &self.stats);
                }
            } else {
                self.catalog.push_record(record, &self.stats);
            }
            processed += 1;
            observed_elapsed = elapsed();
        }
        let catalog = if uses_shadow {
            self.shadow_catalog.as_mut()
        } else {
            Some(&mut self.catalog)
        };
        if let Some(catalog) = catalog {
            catalog.phase = GitCatalogPhase::Indexing {
                discovered: catalog.records.len(),
            };
        }
        (processed, observed_elapsed)
    }

    fn schedule_catalog_continuation_if_needed(&mut self) -> bool {
        if self.pending_catalog_records.is_empty() || self.catalog_continuation_pending {
            return false;
        }
        self.catalog_continuation_pending = true;
        true
    }

    fn complete_catalog(
        &mut self,
        generation: GitCatalogGeneration,
        uses_shadow: bool,
        expanded_paths: &HashSet<PathBuf>,
    ) -> (Vec<GitPatchJob>, bool, bool) {
        let mutation_refresh = self.refreshing_after_action;
        if uses_shadow {
            let mut catalog = self
                .shadow_catalog
                .take()
                .unwrap_or_else(|| GitStatusCatalog::loading(generation.0));
            catalog.apply_cached_stats(&self.stats);
            catalog.phase = GitCatalogPhase::Complete {
                total: catalog.records.len(),
            };
            let header = self.shadow_header.take().unwrap_or_default();
            let catalog_changed = self.catalog.fingerprint != catalog.fingerprint
                || self.catalog.records.len() != catalog.records.len();
            let header_changed = self
                .snapshot
                .as_ref()
                .is_none_or(|current| !current.repository_metadata_eq(&header));
            if !catalog_changed && !header_changed && !mutation_refresh {
                self.finish_refresh(generation.0);
                self.catalog_cancellation = None;
                return (Vec::new(), false, true);
            }

            let mutation_path = mutation_refresh
                .then(|| {
                    self.mutation_anchor
                        .as_ref()
                        .map(|anchor| anchor.path.clone())
                })
                .flatten();
            let required_patches = expanded_paths
                .iter()
                .filter_map(|path| catalog.record(path))
                .filter(|review| {
                    mutation_path
                        .as_ref()
                        .is_none_or(|mutation_path| review.path == *mutation_path)
                })
                .flat_map(|review| {
                    [DiffSource::Staged, DiffSource::Unstaged]
                        .into_iter()
                        .filter_map(move |source| {
                            review
                                .has_source(source)
                                .then(|| GitPatchKey::new(review.path.clone(), source))
                        })
                })
                .collect::<HashSet<_>>();
            let presentation_generation = GitPresentationGeneration(generation.0);
            let superseded_stable = self
                .patch_in_flight
                .iter()
                .filter(|job| matches!(job.destination, GitPatchDestination::Stable))
                .map(|job| job.key.clone())
                .collect::<Vec<_>>();
            self.superseded_stable_patch_results
                .extend(superseded_stable);
            self.patch_queue
                .retain(|job| !matches!(job.destination, GitPatchDestination::Stable));
            let requested_patches = required_patches
                .iter()
                .cloned()
                .map(|key| GitPatchJob::transaction(key, presentation_generation))
                .collect::<Vec<_>>();
            self.presentation_transaction = Some(GitPresentationTransaction {
                generation: presentation_generation,
                catalog,
                header,
                required_patches,
                replacement_patches: HashMap::new(),
                anchor: self.mutation_anchor.clone(),
            });
            if requested_patches.is_empty() {
                let result = self.commit_presentation_transaction();
                return (Vec::new(), result.visible_changed, result.completed);
            }
            return (requested_patches, false, false);
        }

        self.catalog.phase = GitCatalogPhase::Complete {
            total: self.catalog.records.len(),
        };
        let requested = self
            .reconcile_catalog_patches(expanded_paths)
            .into_iter()
            .map(GitPatchJob::stable)
            .collect();
        self.presentation_generation = GitPresentationGeneration(generation.0);
        self.finish_refresh(generation.0);
        self.catalog_cancellation = None;
        (requested, true, true)
    }

    pub fn queue_stats(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            if self.stats.contains_key(&path)
                || self.stat_in_flight.contains(&path)
                || self.stat_queue.contains(&path)
            {
                continue;
            }
            self.stat_queue.push_back(path);
        }
    }

    pub fn take_stat_jobs(&mut self) -> Vec<PathBuf> {
        let available = MAX_GIT_STAT_JOBS.saturating_sub(self.stat_in_flight.len());
        (0..available)
            .filter_map(|_| self.stat_queue.pop_front())
            .inspect(|path| {
                self.stat_in_flight.insert(path.clone());
                self.stats.insert(path.clone(), GitStatsState::Loading);
            })
            .collect()
    }

    pub fn finish_stat_job(&mut self, path: PathBuf, result: Result<GitReviewStats, String>) {
        self.stat_in_flight.remove(&path);
        touch_key(&mut self.stat_touch_order, path.clone());
        match result {
            Ok(stats) => {
                self.stats
                    .insert(path.clone(), GitStatsState::Loaded(stats));
                if let Some(review) = self.catalog.record_mut(&path) {
                    review.staged_stats = stats.staged;
                    review.unstaged_stats = stats.unstaged;
                }
            }
            Err(error) => {
                self.stats.insert(path, GitStatsState::Failed(error));
            }
        }
    }

    pub fn queue_patches(&mut self, keys: impl IntoIterator<Item = GitPatchKey>) {
        self.queue_patch_jobs(keys.into_iter().map(GitPatchJob::stable));
    }

    pub fn queue_patch_jobs(&mut self, jobs: impl IntoIterator<Item = GitPatchJob>) {
        for job in jobs {
            if self.patch_in_flight.contains(&job) || self.patch_queue.contains(&job) {
                continue;
            }
            touch_key(&mut self.patch_touch_order, job.key.clone());
            self.patch_queue.push_back(job);
        }
    }

    pub fn take_patch_jobs(&mut self) -> Vec<GitPatchJob> {
        let available = MAX_GIT_PATCH_JOBS.saturating_sub(self.patch_in_flight.len());
        (0..available)
            .filter_map(|_| self.patch_queue.pop_front())
            .inspect(|job| {
                self.patch_in_flight.insert(job.clone());
            })
            .collect()
    }

    pub fn finish_patch_job(&mut self, job: &GitPatchJob) {
        self.patch_in_flight.remove(job);
        touch_key(&mut self.patch_touch_order, job.key.clone());
    }

    pub fn apply_patch_result(
        &mut self,
        job: GitPatchJob,
        result: Result<GitDiff, String>,
    ) -> GitPresentationApplyResult {
        self.finish_patch_job(&job);
        match job.destination {
            GitPatchDestination::Stable => {
                if self.superseded_stable_patch_results.remove(&job.key)
                    || self.presentation_transaction.is_some()
                {
                    return GitPresentationApplyResult::default();
                }
                let state = match result {
                    Ok(diff) => GitPatchState::Loaded(diff),
                    Err(error) => self
                        .patches
                        .get(&job.key)
                        .and_then(GitPatchState::visible_diff)
                        .cloned()
                        .map_or_else(|| GitPatchState::Failed(error), GitPatchState::Loaded),
                };
                if let GitPatchState::Loaded(diff) = &state
                    && let Some(snapshot) = self.snapshot.as_mut()
                {
                    snapshot.diffs.retain(|existing| {
                        existing.path != diff.path || existing.source != diff.source
                    });
                    snapshot.diffs.push(diff.clone());
                }
                self.patches.insert(job.key, state);
                GitPresentationApplyResult {
                    visible_changed: true,
                    ..GitPresentationApplyResult::default()
                }
            }
            GitPatchDestination::Transaction(generation) => {
                let Some(transaction) = self
                    .presentation_transaction
                    .as_mut()
                    .filter(|transaction| transaction.generation == generation)
                else {
                    return GitPresentationApplyResult::default();
                };
                match result {
                    Ok(diff) => {
                        transaction
                            .replacement_patches
                            .insert(job.key, GitPatchState::Loaded(diff));
                    }
                    Err(error) => {
                        return self.abort_presentation_transaction(error);
                    }
                }
                let ready = transaction.required_patches.iter().all(|key| {
                    matches!(
                        transaction.replacement_patches.get(key),
                        Some(GitPatchState::Loaded(_))
                    )
                });
                if ready {
                    self.commit_presentation_transaction()
                } else {
                    GitPresentationApplyResult::default()
                }
            }
        }
    }

    fn commit_presentation_transaction(&mut self) -> GitPresentationApplyResult {
        let Some(transaction) = self.presentation_transaction.take() else {
            return GitPresentationApplyResult::default();
        };
        let GitPresentationTransaction {
            generation,
            catalog,
            mut header,
            required_patches: _,
            replacement_patches,
            anchor,
        } = transaction;

        header.tracking.last_successful_fetch = self.last_successful_fetch;
        self.patches.retain(|key, _| {
            catalog
                .record(&key.path)
                .is_some_and(|review| review.has_source(key.source))
        });
        self.patches.extend(replacement_patches);
        self.catalog = catalog;
        self.snapshot = Some(header.clone());
        self.catalog_header = Some(header);
        self.presentation_generation = generation;
        self.presentation_stale = false;
        self.presentation_recovery_attempted = false;
        self.finish_refresh(generation.0);
        self.catalog_cancellation = None;
        self.finish_action_refresh();
        self.mutation_anchor = None;

        GitPresentationApplyResult {
            visible_changed: true,
            completed: true,
            anchor,
            ..GitPresentationApplyResult::default()
        }
    }

    pub fn record_successful_fetch(&mut self) {
        self.last_successful_fetch = Some(SystemTime::now());
    }

    fn abort_presentation_transaction(&mut self, error: String) -> GitPresentationApplyResult {
        let generation = self
            .presentation_transaction
            .take()
            .map(|transaction| transaction.generation);
        self.patch_queue.retain(|job| {
            !matches!(
                (job.destination, generation),
                (
                    GitPatchDestination::Transaction(job_generation),
                    Some(transaction_generation)
                ) if job_generation == transaction_generation
            )
        });
        self.patch_in_flight.retain(|job| {
            !matches!(
                (job.destination, generation),
                (
                    GitPatchDestination::Transaction(job_generation),
                    Some(transaction_generation)
                ) if job_generation == transaction_generation
            )
        });
        if let Some(generation) = generation {
            self.finish_refresh(generation.0);
        }
        self.catalog_cancellation = None;
        self.refreshing_after_action = false;
        self.pending_action = None;
        self.presentation_stale = true;
        self.error = Some(error.clone());
        let retry_refresh = !std::mem::replace(&mut self.presentation_recovery_attempted, true);

        GitPresentationApplyResult {
            error: Some(error),
            retry_refresh,
            ..GitPresentationApplyResult::default()
        }
    }

    pub fn trim_enrichment_caches(
        &mut self,
        retained_stats: &HashSet<PathBuf>,
        retained_patches: &HashSet<GitPatchKey>,
    ) {
        trim_cache(
            &mut self.stats,
            &mut self.stat_touch_order,
            retained_stats,
            MAX_GIT_STAT_CACHE_ENTRIES,
        );
        trim_cache(
            &mut self.patches,
            &mut self.patch_touch_order,
            retained_patches,
            MAX_GIT_PATCH_CACHE_ENTRIES,
        );
    }

    pub fn prepare_mutation_refresh(&mut self, mutation: &GitMutation, absolute_scroll_y: f32) {
        self.mutation_anchor = match mutation {
            GitMutation::File(
                GitFileMutation::Stage(path)
                | GitFileMutation::Unstage(path)
                | GitFileMutation::Revert(path)
                | GitFileMutation::DeleteUntracked(path),
            ) => Some(GitPresentationAnchor {
                path: path.clone(),
                absolute_scroll_y,
            }),
            GitMutation::Hunk(
                GitHunkMutation::Stage(target)
                | GitHunkMutation::Unstage(target)
                | GitHunkMutation::RevertWorkingTree(target),
            ) => Some(GitPresentationAnchor {
                path: target.path.clone(),
                absolute_scroll_y,
            }),
            GitMutation::Conflict(
                GitConflictMutation::Keep { path, .. } | GitConflictMutation::MarkResolved { path },
            ) => Some(GitPresentationAnchor {
                path: path.clone(),
                absolute_scroll_y,
            }),
            GitMutation::Index(_) | GitMutation::Commit(_) | GitMutation::Repository(_) => None,
        };
        self.refreshing_after_action = true;
        self.pending_action = Some("Refreshing Git state".to_owned());
    }

    pub fn apply_path_presentation(
        &mut self,
        presentation: GitPathPresentation,
    ) -> GitPresentationApplyResult {
        let GitPathPresentation {
            path,
            mut review,
            stats,
            patches,
            repository_fingerprint,
        } = presentation;
        if let (Some(review), Some(stats)) = (&mut review, stats) {
            review.staged_stats = stats.staged;
            review.unstaged_stats = stats.unstaged;
        }

        let path_jobs = self
            .patch_in_flight
            .iter()
            .filter(|job| job.key.path == path)
            .cloned()
            .collect::<Vec<_>>();
        self.superseded_stable_patch_results.extend(
            path_jobs
                .iter()
                .filter(|job| matches!(job.destination, GitPatchDestination::Stable))
                .map(|job| job.key.clone()),
        );
        self.patch_queue.retain(|job| job.key.path != path);
        self.stat_queue.retain(|candidate| candidate != &path);
        self.stat_in_flight.remove(&path);
        self.stats.remove(&path);
        self.patches.retain(|key, _| key.path != path);
        self.patch_touch_order.retain(|key| key.path != path);

        if let Some(stats) = stats {
            self.stats
                .insert(path.clone(), GitStatsState::Loaded(stats));
            touch_key(&mut self.stat_touch_order, path.clone());
        }
        for diff in patches {
            let key = GitPatchKey::new(path.clone(), diff.source);
            touch_key(&mut self.patch_touch_order, key.clone());
            self.patches.insert(key, GitPatchState::Loaded(diff));
        }
        self.catalog.replace_path_record(&path, review.clone());
        if let Some(snapshot) = self.snapshot.as_mut() {
            snapshot.reviews.retain(|candidate| candidate.path != path);
            snapshot.files.retain(|candidate| candidate.path != path);
            snapshot.diffs.retain(|candidate| candidate.path != path);
            if let Some(review) = review {
                if let Some(kind) = review.staged_kind.clone() {
                    snapshot.files.push(GitFileStatus {
                        path: path.clone(),
                        kind,
                        staged: true,
                    });
                }
                if let Some(kind) = review.unstaged_kind.clone() {
                    snapshot.files.push(GitFileStatus {
                        path: path.clone(),
                        kind,
                        staged: false,
                    });
                }
                snapshot.reviews.push(review);
                snapshot
                    .reviews
                    .sort_by(|left, right| left.path.cmp(&right.path));
                snapshot
                    .files
                    .sort_by(|left, right| left.path.cmp(&right.path));
            }
            snapshot.diffs.extend(
                self.patches
                    .iter()
                    .filter(|(key, _)| key.path == path)
                    .filter_map(|(_, state)| state.visible_diff().cloned()),
            );
        }
        self.last_repository_fingerprint = Some(repository_fingerprint);
        self.presentation_generation =
            GitPresentationGeneration(self.presentation_generation.0.saturating_add(1));
        self.presentation_stale = false;
        self.presentation_recovery_attempted = false;
        self.refreshing_after_action = false;
        self.pending_action = None;
        let anchor = self.mutation_anchor.take();

        GitPresentationApplyResult {
            visible_changed: true,
            completed: true,
            anchor,
            ..GitPresentationApplyResult::default()
        }
    }

    pub fn prepare_action_refresh(&mut self, _action: &GitAction) {
        self.refreshing_after_action = true;
        self.pending_action = Some("Refreshing Git state".to_owned());
    }

    pub fn finish_action_refresh(&mut self) {
        if self.refreshing_after_action {
            self.refreshing_after_action = false;
            self.pending_action = None;
        }
    }

    pub fn finish_action_refresh_if_ready(&mut self) {
        if !self.refreshing_after_action
            || self.presentation_transaction.is_some()
            || self.refresh_in_flight
            || !self.patch_queue.is_empty()
            || !self.patch_in_flight.is_empty()
        {
            return;
        }
        self.finish_action_refresh();
    }

    fn reconcile_catalog_patches(&mut self, expanded_paths: &HashSet<PathBuf>) -> Vec<GitPatchKey> {
        let valid = expanded_paths
            .iter()
            .filter_map(|path| self.catalog.record(path))
            .flat_map(|review| {
                [DiffSource::Staged, DiffSource::Unstaged]
                    .into_iter()
                    .filter_map(move |source| {
                        review
                            .has_source(source)
                            .then(|| GitPatchKey::new(review.path.clone(), source))
                    })
            })
            .collect::<HashSet<_>>();
        self.patches.retain(|key, _| valid.contains(key));
        valid
            .into_iter()
            .filter(|key| {
                self.patches
                    .get(key)
                    .is_none_or(|state| matches!(state, GitPatchState::Refreshing(_)))
            })
            .collect()
    }

    pub fn apply_snapshot(
        &mut self,
        mut snapshot: GitSnapshot,
        expanded_paths: &HashSet<PathBuf>,
    ) -> Vec<GitPatchKey> {
        self.error = None;
        if self
            .snapshot
            .as_ref()
            .is_some_and(|current| current.review_metadata_eq(&snapshot))
        {
            return Vec::new();
        }

        let previous = self.snapshot.as_ref();
        let mut patches = HashMap::new();
        let mut requested = Vec::new();
        for review in &snapshot.reviews {
            if !expanded_paths.contains(&review.path) {
                continue;
            }
            let unchanged = previous.and_then(|current| {
                current
                    .reviews
                    .iter()
                    .find(|candidate| candidate.path == review.path)
            }) == Some(review);
            for source in [DiffSource::Staged, DiffSource::Unstaged] {
                if !review.has_source(source) {
                    continue;
                }
                let key = GitPatchKey::new(review.path.clone(), source);
                if unchanged && let Some(state) = self.patches.get(&key) {
                    patches.insert(key, state.clone());
                    continue;
                }
                let state = self
                    .patches
                    .get(&key)
                    .and_then(GitPatchState::visible_diff)
                    .cloned()
                    .map_or(GitPatchState::Loading, GitPatchState::Refreshing);
                patches.insert(key.clone(), state);
                requested.push(key);
            }
        }
        snapshot.diffs = patches
            .values()
            .filter_map(GitPatchState::visible_diff)
            .cloned()
            .collect();
        self.snapshot = Some(snapshot);
        self.patches = patches;
        requested
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitCommitDraft {
    pub subject: String,
    pub body: String,
}

impl GitCommitDraft {
    pub fn message(&self) -> String {
        let subject = self.subject.trim();
        let body = self.body.trim();
        if body.is_empty() {
            subject.to_owned()
        } else {
            format!("{subject}\n\n{body}")
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct GitWorkspaceState {
    pub selected_path: Option<PathBuf>,
    pub selected_source: Option<DiffSource>,
    pub expanded_paths: HashSet<PathBuf>,
    pub expansion_initialized: bool,
    pub commit_draft: GitCommitDraft,
    pub commit_modal_open: bool,
    pub branch_input: String,
    pub branch_start_point: String,
    pub branch_filter_query: String,
    pub branch_dialog_open: bool,
    pub repository_dialog: Option<GitRepositoryDialogKind>,
    pub repository_primary_input: String,
    pub repository_secondary_input: String,
    pub repository_selected_source: Option<String>,
    pub repository_selected_source_label: Option<String>,
    pub repository_selected_source_worktree: Option<PathBuf>,
    pub repository_selected_target: Option<String>,
    pub repository_merge_cleanup_source: bool,
    pub repository_switch_after_creation: bool,
    pub repository_selector_role: GitBranchSelectorRole,
    pub merge_preview_generation: u64,
    pub merge_preview_pending: bool,
    pub merge_preview: Option<GitMergePreview>,
    pub merge_preview_error: Option<String>,
    pub select_first_conflict_after_refresh: bool,
    pub show_branch_switcher: bool,
    pub show_remote_selector: bool,
    pub remote_selector_purpose: GitRemoteSelectorPurpose,
    pub remote_filter_query: String,
    pub remote_scroll_y: f32,
    pub remote_viewport_height: f32,
    pub branch_filter_generation: u64,
    pub branch_filter_pending: bool,
    pub branch_filter_matches: Vec<GitBranchMatch>,
    pub branch_scroll_y: f32,
    pub branch_viewport_height: f32,
    pub recent_branches: Vec<String>,
    pub local_branches_collapsed: bool,
    pub remote_branches_collapsed: bool,
    pub show_repository_more: bool,
    pub collapsed_catalog_groups: HashSet<GitCatalogGroup>,
    pub expanded_path_groups: HashSet<GitPathGroupKey>,
    pub pending_confirmation: Option<GitPendingConfirmation>,
    pub catalog_filter_query: String,
    pub feed_scroll_y: f32,
    pub feed_viewport_height: f32,
    pub utility_scroll_y: f32,
    pub utility_viewport_height: f32,
    pub diff_viewports: HashMap<GitPatchKey, GitDiffViewport>,
    pub catalog_filter_generation: GitCatalogGeneration,
    pub catalog_filter_record_count: usize,
    pub catalog_filter_indices: Vec<usize>,
    pub catalog_filter_positions: HashMap<usize, usize>,
    pub catalog_filter_staged_indices: Vec<usize>,
    pub catalog_filter_modified_indices: Vec<usize>,
    pub catalog_filter_untracked_indices: Vec<usize>,
}

impl GitWorkspaceState {
    pub fn select_and_expand_conflict(&mut self, path: PathBuf) {
        self.selected_path = Some(path.clone());
        self.selected_source = None;
        self.expanded_paths.insert(path);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GitBranchSelectorRole {
    #[default]
    Source,
    Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitRepositoryDialogKind {
    CreateWorktree,
    RenameCurrentBranch,
    MergeBranch,
    DeleteMergedBranch,
    RemoveWorktree,
    ConfigureUpstream,
    CreateTrackingBranch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GitRemoteSelectorPurpose {
    #[default]
    Fetch,
    ConfigureUpstream,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitMergeKind {
    AlreadyIntegrated,
    FastForward,
    MergeCommit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitMergePreview {
    pub source: String,
    pub target: String,
    pub source_oid: String,
    pub target_oid: String,
    pub current_only: usize,
    pub source_only: usize,
    pub kind: GitMergeKind,
}

pub fn load_merge_preview(
    root: &Path,
    target: &str,
    source: &str,
) -> Result<GitMergePreview, String> {
    validate_revision(target)?;
    validate_revision(source)?;
    let range = format!("{target}...{source}");
    let output = git_shared::run_git_checked(
        root,
        &["rev-list", "--left-right", "--count", range.as_str()],
    )?;
    let mut counts = output.split_whitespace();
    let current_only = counts
        .next()
        .ok_or_else(|| "Git did not report the current-branch distance.".to_owned())?
        .parse::<usize>()
        .map_err(|error| format!("Cannot parse current-branch distance: {error}"))?;
    let source_only = counts
        .next()
        .ok_or_else(|| "Git did not report the source-branch distance.".to_owned())?
        .parse::<usize>()
        .map_err(|error| format!("Cannot parse source-branch distance: {error}"))?;
    let kind = if source_only == 0 {
        GitMergeKind::AlreadyIntegrated
    } else if current_only == 0 {
        GitMergeKind::FastForward
    } else {
        GitMergeKind::MergeCommit
    };
    let source_oid = resolve_revision_oid(root, source)?;
    let target_oid = resolve_revision_oid(root, target)?;
    Ok(GitMergePreview {
        source: source.to_owned(),
        target: target.to_owned(),
        source_oid,
        target_oid,
        current_only,
        source_only,
        kind,
    })
}

impl GitBackend for SystemGitBackend {
    fn repository_state(
        &self,
        request: GitRepositoryStateRequest,
    ) -> Result<GitSnapshot, GitBackendError> {
        load_repository_header(&request.root).map_err(|diagnostic| {
            GitBackendError::command(GitOperationKind::RepositoryState, diagnostic)
        })
    }

    fn branch_catalog(
        &self,
        request: GitBranchCatalogRequest,
    ) -> Result<GitBranchCatalog, GitBackendError> {
        let snapshot = load_repository_header(&request.root).map_err(|diagnostic| {
            GitBackendError::command(GitOperationKind::BranchCatalog, diagnostic)
        })?;
        Ok(GitBranchCatalog {
            local: snapshot.branches,
            remote: snapshot.remote_branches,
            worktrees: snapshot.worktrees,
        })
    }

    fn merge_preview(
        &self,
        request: GitMergePreviewRequest,
    ) -> Result<GitMergePreview, GitBackendError> {
        load_merge_preview(&request.root, &request.target, &request.source).map_err(|diagnostic| {
            GitBackendError::command(GitOperationKind::MergePreview, diagnostic)
        })
    }

    fn conflicts(&self, request: GitConflictRequest) -> Result<GitConflictSet, GitBackendError> {
        load_conflict_set(
            &request.root,
            request.source.clone(),
            request.target.clone(),
        )
        .map_err(|diagnostic| GitBackendError::command(GitOperationKind::ConflictRead, diagnostic))
    }

    fn mutate(
        &self,
        root: &Path,
        request: &GitBackendMutation,
    ) -> Result<GitOperationOutcome, GitBackendError> {
        execute_validated_mutation_with_outcome(root, request)
            .map_err(|diagnostic| GitBackendError::command(GitOperationKind::Mutation, diagnostic))
    }
}

fn redact_git_diagnostic(diagnostic: &str) -> String {
    diagnostic
        .split_whitespace()
        .map(|token| {
            if token.contains("://") && token.contains('@') {
                token.rsplit_once('@').map_or_else(
                    || "<redacted>".to_owned(),
                    |(_, suffix)| format!("<redacted>@{suffix}"),
                )
            } else {
                token.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn redact_remote_url(url: &str) -> String {
    let (base, _) = url.split_once('?').unwrap_or((url, ""));
    if let Some((scheme, remainder)) = base.split_once("://") {
        let host_and_path = remainder
            .rsplit_once('@')
            .map_or(remainder, |(_, value)| value);
        format!("{scheme}://{host_and_path}")
    } else {
        base.to_owned()
    }
}

fn load_conflict_set(
    root: &Path,
    source: String,
    target: String,
) -> Result<GitConflictSet, String> {
    let raw = git_shared::run_git_checked(root, &["diff", "--name-only", "--diff-filter=U", "-z"])?;
    let mut entries = Vec::new();
    for path in raw
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
    {
        validate_repo_relative_path(&path)?;
        let display = path.to_string_lossy();
        let target_bytes =
            git_shared::run_git_bytes(root, &["show", &format!(":2:{display}")]).ok();
        let incoming_bytes =
            git_shared::run_git_bytes(root, &["show", &format!(":3:{display}")]).ok();
        let decode_text_side = |bytes: Option<&[u8]>| {
            bytes
                .filter(|bytes| !bytes.contains(&0))
                .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
        };
        let target_text = decode_text_side(target_bytes.as_deref());
        let incoming_text = decode_text_side(incoming_bytes.as_deref());
        entries.push(GitConflictEntry {
            path,
            binary: target_text.is_none() || incoming_text.is_none(),
            target_text,
            incoming_text,
        });
    }
    Ok(GitConflictSet {
        source,
        target,
        entries,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitBranchCatalogSection {
    Local,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitBranchMatch {
    pub name: String,
    pub remote: bool,
    pub score: i64,
    pub section: Option<GitBranchCatalogSection>,
    pub count: usize,
}

pub fn filter_branch_catalog(
    local: Vec<String>,
    remote: Vec<String>,
    query: String,
    local_collapsed: bool,
    remote_collapsed: bool,
    pinned: HashSet<String>,
    hide_pinned_context: bool,
) -> Vec<GitBranchMatch> {
    let query = query.trim();
    let hide_pinned_context = hide_pinned_context && query.is_empty();
    let local_count = local.len();
    let remote_count = remote.len();
    let mut branches = local
        .into_iter()
        .filter(|_| !local_collapsed || !query.is_empty())
        .map(|name| (name, false))
        .chain(
            remote
                .into_iter()
                .filter(|_| !remote_collapsed || !query.is_empty())
                .map(|name| (name, true)),
        )
        .filter(|(name, remote)| *remote || !hide_pinned_context || !pinned.contains(name))
        .filter_map(|(name, remote)| {
            let score = if query.is_empty() {
                0
            } else if pinned.contains(&name) {
                i64::MAX
            } else {
                crate::agents::fuzzy_subsequence_score(&name, query)?
            };
            Some(GitBranchMatch {
                name,
                remote,
                score,
                section: None,
                count: 0,
            })
        })
        .collect::<Vec<_>>();
    branches.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.remote.cmp(&right.remote))
            .then_with(|| left.name.cmp(&right.name))
    });
    if !query.is_empty() {
        return branches;
    }
    let mut matches = Vec::with_capacity(branches.len().saturating_add(2));
    matches.push(GitBranchMatch {
        name: "Local branches".to_owned(),
        remote: false,
        score: 0,
        section: Some(GitBranchCatalogSection::Local),
        count: local_count,
    });
    matches.extend(branches.iter().filter(|branch| !branch.remote).cloned());
    matches.push(GitBranchMatch {
        name: "Remote branches".to_owned(),
        remote: true,
        score: 0,
        section: Some(GitBranchCatalogSection::Remote),
        count: remote_count,
    });
    matches.extend(branches.into_iter().filter(|branch| branch.remote));
    matches
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GitCatalogGroup {
    Staged,
    Changes,
    Untracked,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct GitPathGroupKey {
    pub category: GitCatalogGroup,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GitCatalogSectionEntry {
    Group { key: GitPathGroupKey, count: usize },
    Record(usize),
}

impl GitWorkspaceState {
    pub fn toggle_catalog_group(&mut self, group: GitCatalogGroup) {
        if !self.collapsed_catalog_groups.insert(group) {
            self.collapsed_catalog_groups.remove(&group);
        }
    }

    pub fn catalog_group_collapsed(&self, group: GitCatalogGroup) -> bool {
        self.collapsed_catalog_groups.contains(&group)
    }

    pub fn toggle_path_group(&mut self, key: GitPathGroupKey) {
        if !self.expanded_path_groups.insert(key.clone()) {
            self.expanded_path_groups.remove(&key);
        }
    }

    pub fn path_group_expanded(&self, key: &GitPathGroupKey) -> bool {
        self.expanded_path_groups.contains(key)
    }

    pub fn section_entries(
        &self,
        category: GitCatalogGroup,
        catalog: &GitStatusCatalog,
        indices: &[usize],
    ) -> Vec<GitCatalogSectionEntry> {
        if !self.catalog_filter_query.trim().is_empty()
            || indices.len() <= GIT_BULK_SECTION_THRESHOLD
        {
            return indices
                .iter()
                .copied()
                .map(GitCatalogSectionEntry::Record)
                .collect();
        }
        flatten_catalog_directory(
            category,
            catalog,
            indices,
            Path::new(""),
            0,
            &self.expanded_path_groups,
        )
    }

    pub fn set_catalog_filter(&mut self, query: String, catalog: &GitStatusCatalog) {
        self.catalog_filter_query = query;
        self.catalog_filter_generation = GitCatalogGeneration::default();
        self.catalog_filter_record_count = 0;
        self.catalog_filter_indices.clear();
        self.catalog_filter_positions.clear();
        self.catalog_filter_staged_indices.clear();
        self.catalog_filter_modified_indices.clear();
        self.catalog_filter_untracked_indices.clear();
        self.sync_catalog_filter(catalog);
    }

    pub fn sync_catalog_filter(&mut self, catalog: &GitStatusCatalog) {
        if self.catalog_filter_query.trim().is_empty() {
            self.catalog_filter_generation = catalog.generation;
            self.catalog_filter_record_count = catalog.records.len();
            self.catalog_filter_indices.clear();
            self.catalog_filter_positions.clear();
            self.catalog_filter_staged_indices.clear();
            self.catalog_filter_modified_indices.clear();
            self.catalog_filter_untracked_indices.clear();
            return;
        }
        if self.catalog_filter_generation != catalog.generation
            || self.catalog_filter_record_count > catalog.records.len()
        {
            self.catalog_filter_generation = catalog.generation;
            self.catalog_filter_record_count = 0;
            self.catalog_filter_indices.clear();
            self.catalog_filter_positions.clear();
            self.catalog_filter_staged_indices.clear();
            self.catalog_filter_modified_indices.clear();
            self.catalog_filter_untracked_indices.clear();
        }
        for index in self.catalog_filter_record_count..catalog.records.len() {
            let record = &catalog.records[index];
            if review_matches_filter(record, &self.catalog_filter_query) {
                let logical_index = self.catalog_filter_indices.len();
                self.catalog_filter_indices.push(index);
                self.catalog_filter_positions.insert(index, logical_index);
                if record.staged_kind.is_some() {
                    self.catalog_filter_staged_indices.push(index);
                }
                if record
                    .unstaged_kind
                    .as_ref()
                    .is_some_and(|kind| kind != &FileChangeKind::Untracked)
                {
                    self.catalog_filter_modified_indices.push(index);
                }
                if record.unstaged_kind.as_ref() == Some(&FileChangeKind::Untracked) {
                    self.catalog_filter_untracked_indices.push(index);
                }
            }
        }
        self.catalog_filter_record_count = catalog.records.len();
    }

    pub fn catalog_row_count(&self, catalog: &GitStatusCatalog) -> usize {
        if self.catalog_filter_query.trim().is_empty() {
            catalog.records.len()
        } else {
            self.catalog_filter_indices.len()
        }
    }

    pub fn catalog_record_index(&self, logical_index: usize) -> Option<usize> {
        if self.catalog_filter_query.trim().is_empty() {
            Some(logical_index)
        } else {
            self.catalog_filter_indices.get(logical_index).copied()
        }
    }

    pub fn catalog_logical_index(&self, catalog: &GitStatusCatalog, path: &Path) -> Option<usize> {
        let catalog_index = catalog.index_of_path(path)?;
        if self.catalog_filter_query.trim().is_empty() {
            Some(catalog_index)
        } else {
            self.catalog_filter_positions.get(&catalog_index).copied()
        }
    }

    pub fn catalog_paths_in_range(
        &self,
        catalog: &GitStatusCatalog,
        start: usize,
        count: usize,
    ) -> Vec<PathBuf> {
        let end = start
            .saturating_add(count)
            .min(self.catalog_row_count(catalog));
        (start..end)
            .filter_map(|logical_index| self.catalog_record_index(logical_index))
            .filter_map(|record_index| catalog.records.get(record_index))
            .map(|review| review.path.clone())
            .collect()
    }
}

fn flatten_catalog_directory(
    category: GitCatalogGroup,
    catalog: &GitStatusCatalog,
    indices: &[usize],
    prefix: &Path,
    depth: usize,
    expanded: &HashSet<GitPathGroupKey>,
) -> Vec<GitCatalogSectionEntry> {
    let mut direct = Vec::new();
    let mut children = BTreeMap::<PathBuf, Vec<usize>>::new();
    for index in indices {
        let Some(record) = catalog.records.get(*index) else {
            continue;
        };
        let mut components = record.path.components();
        for _ in 0..depth {
            let _ = components.next();
        }
        let Some(component) = components.next() else {
            direct.push(*index);
            continue;
        };
        if components.next().is_none() {
            direct.push(*index);
            continue;
        }
        let child_path = prefix.join(component.as_os_str());
        children.entry(child_path).or_default().push(*index);
    }

    let mut entries = direct
        .into_iter()
        .map(GitCatalogSectionEntry::Record)
        .collect::<Vec<_>>();
    for (path, child_indices) in children {
        if child_indices.len() < GIT_COLLAPSED_DIRECTORY_THRESHOLD {
            entries.extend(
                child_indices
                    .into_iter()
                    .map(GitCatalogSectionEntry::Record),
            );
            continue;
        }
        let key = GitPathGroupKey {
            category,
            path: path.clone(),
        };
        let count = child_indices.len();
        entries.push(GitCatalogSectionEntry::Group {
            key: key.clone(),
            count,
        });
        if expanded.contains(&key) {
            entries.extend(flatten_catalog_directory(
                category,
                catalog,
                &child_indices,
                &path,
                depth.saturating_add(1),
                expanded,
            ));
        }
    }
    entries
}

pub fn review_matches_filter(review: &GitReviewRecord, query: &str) -> bool {
    path_matches_filter(&review.path, query)
}

pub fn path_matches_filter(path: &Path, query: &str) -> bool {
    let query = query.trim();
    query.is_empty()
        || query.split_whitespace().all(|term| {
            crate::agents::fuzzy_subsequence_score(&path.to_string_lossy(), term).is_some()
        })
}

fn touch_key<T: Clone + PartialEq>(order: &mut VecDeque<T>, key: T) {
    if let Some(index) = order.iter().position(|candidate| candidate == &key) {
        order.remove(index);
    }
    order.push_back(key);
}

fn trim_cache<K, V>(
    cache: &mut HashMap<K, V>,
    order: &mut VecDeque<K>,
    retained: &HashSet<K>,
    limit: usize,
) where
    K: Clone + Eq + std::hash::Hash,
{
    while cache.len() > limit {
        let Some(candidate) = order.pop_front() else {
            break;
        };
        if retained.contains(&candidate) {
            order.push_back(candidate);
            if order.iter().all(|key| retained.contains(key)) {
                break;
            }
            continue;
        }
        cache.remove(&candidate);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitActionResult {
    pub action: GitAction,
    pub result: Result<String, String>,
}

fn fingerprint_record(record: &GitReviewRecord) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    record.path.hash(&mut hasher);
    record
        .staged_kind
        .as_ref()
        .map(FileChangeKind::label)
        .hash(&mut hasher);
    record
        .unstaged_kind
        .as_ref()
        .map(FileChangeKind::label)
        .hash(&mut hasher);
    record.conflicted.hash(&mut hasher);
    hasher.finish()
}

fn git_metadata_roots(worktree_root: &Path) -> Result<Vec<PathBuf>, String> {
    let git_dir = git_shared::run_git_checked(worktree_root, &["rev-parse", "--absolute-git-dir"])?;
    let common_dir =
        git_shared::run_git_checked(worktree_root, &["rev-parse", "--git-common-dir"])?;
    let mut roots = Vec::with_capacity(2);
    for raw in [git_dir.trim(), common_dir.trim()] {
        let path = PathBuf::from(raw);
        let path = if path.is_absolute() {
            path
        } else {
            worktree_root.join(path)
        };
        let path = path.canonicalize().unwrap_or(path);
        if path.is_dir() && !roots.contains(&path) {
            roots.push(path);
        }
    }
    if roots.is_empty() {
        return Err("Cannot resolve Git metadata directory".to_owned());
    }
    Ok(roots)
}

fn git_metadata_path_is_relevant(root: &Path, path: &Path) -> bool {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let first = relative
        .components()
        .next()
        .and_then(|component| match component {
            Component::Normal(value) => value.to_str(),
            _ => None,
        });
    matches!(
        first,
        Some(
            "HEAD"
                | "index"
                | "index.lock"
                | "packed-refs"
                | "FETCH_HEAD"
                | "ORIG_HEAD"
                | "MERGE_HEAD"
                | "CHERRY_PICK_HEAD"
                | "REVERT_HEAD"
                | "refs"
                | "worktrees"
                | "rebase-apply"
                | "rebase-merge"
        )
    )
}

fn hash_git_metadata_path(
    path: &Path,
    relative: &Path,
    hasher: &mut impl Hasher,
) -> Result<(), String> {
    relative.hash(hasher);
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("Cannot inspect Git metadata: {error}"))?;
    metadata.len().hash(hasher);
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .hash(hasher);
    if metadata.is_dir() {
        let mut entries = fs::read_dir(path)
            .map_err(|error| format!("Cannot read Git metadata: {error}"))?
            .filter_map(Result::ok)
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let child = entry.path();
            let child_relative = relative.join(entry.file_name());
            hash_git_metadata_path(&child, &child_relative, hasher)?;
        }
    } else if metadata.len() <= 64 * 1024 {
        fs::read(path)
            .map_err(|error| format!("Cannot read Git metadata: {error}"))?
            .hash(hasher);
    }
    Ok(())
}

pub fn load_git_repository_fingerprint(
    worktree_root: &Path,
) -> Result<GitRepositoryFingerprint, String> {
    let roots = git_metadata_roots(worktree_root)?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (root_index, root) in roots.iter().enumerate() {
        root_index.hash(&mut hasher);
        for name in [
            "HEAD",
            "index",
            "packed-refs",
            "FETCH_HEAD",
            "ORIG_HEAD",
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "refs",
            "worktrees",
            "rebase-apply",
            "rebase-merge",
        ] {
            let path = root.join(name);
            if path.exists() {
                hash_git_metadata_path(&path, Path::new(name), &mut hasher)?;
            } else {
                name.hash(&mut hasher);
            }
        }
    }
    Ok(GitRepositoryFingerprint(hasher.finish()))
}

pub fn load_snapshot(root: &Path) -> Result<GitSnapshot, String> {
    git_shared::run_git_checked(root, &["rev-parse", "--is-inside-work-tree"])?;
    let mut snapshot = load_repository_header(root)?;
    let status = load_bounded_status(root, usize::MAX)?;
    let files = parse_git_status(&status.raw);
    let tracked_paths = files
        .iter()
        .filter(|file| file.kind != FileChangeKind::Untracked)
        .map(|file| file.path.clone())
        .collect::<BTreeSet<_>>();
    let unstaged_stats = load_numstat(root, false, &tracked_paths)?;
    let staged_stats = load_numstat(root, true, &tracked_paths)?;
    let reviews = build_file_reviews(
        root,
        &files,
        &parse_numstat(&staged_stats),
        &parse_numstat(&unstaged_stats),
    );

    snapshot.files = files;
    snapshot.reviews = reviews;
    snapshot.diffs.clear();
    snapshot.status_truncated = status.truncated;
    Ok(snapshot)
}

pub fn progressive_catalog_stream(
    root: PathBuf,
    generation: u64,
    cancellation: GitCatalogCancellation,
) -> mpsc::Receiver<GitCatalogEvent> {
    // Capacity one is the pending-wake contract. The producer cannot enqueue
    // another catalog event until Iced has consumed the previous event.
    let (sender, receiver) = mpsc::channel(1);
    thread::spawn(move || {
        let generation = GitCatalogGeneration(generation);
        let mut sender = sender;
        let mut send = |event| {
            executor::block_on(sender.send(event))
                .map_err(|error| format!("Git catalog receiver closed: {error}"))
        };
        let result = (|| -> Result<(), String> {
            ensure_catalog_active(&cancellation)?;
            git_shared::run_git_checked(&root, &["rev-parse", "--is-inside-work-tree"])?;
            ensure_catalog_active(&cancellation)?;
            let header = GitBackend::repository_state(
                &SystemGitBackend,
                GitRepositoryStateRequest { root: root.clone() },
            )
            .map_err(|error| {
                error
                    .diagnostic
                    .clone()
                    .unwrap_or_else(|| error.user_message())
            })?;
            send(GitCatalogEvent::Header {
                generation,
                snapshot: header,
            })?;

            let mut batch = Vec::with_capacity(GIT_STATUS_BATCH_SIZE);
            let mut first_batch_published = false;
            stream_tracked_reviews(&root, &cancellation, |record| {
                batch.push(record);
                let target = if first_batch_published {
                    GIT_STATUS_STREAM_CHUNK_SIZE
                } else {
                    GIT_STATUS_BATCH_SIZE
                };
                if batch.len() == target {
                    let records = std::mem::take(&mut batch);
                    send(GitCatalogEvent::Batch {
                        generation,
                        records,
                    })?;
                    first_batch_published = true;
                }
                Ok(())
            })?;
            stream_untracked_reviews(&root, &cancellation, |record| {
                batch.push(record);
                let target = if first_batch_published {
                    GIT_STATUS_STREAM_CHUNK_SIZE
                } else {
                    GIT_STATUS_BATCH_SIZE
                };
                if batch.len() == target {
                    let records = std::mem::take(&mut batch);
                    send(GitCatalogEvent::Batch {
                        generation,
                        records,
                    })?;
                    first_batch_published = true;
                }
                Ok(())
            })?;
            if !batch.is_empty() {
                ensure_catalog_active(&cancellation)?;
                send(GitCatalogEvent::Batch {
                    generation,
                    records: batch,
                })?;
            }
            send(GitCatalogEvent::Complete { generation })?;
            Ok(())
        })();

        if let Err(error) = result
            && !cancellation.is_cancelled()
        {
            let _ = send(GitCatalogEvent::Failed { generation, error });
        }
    });
    receiver
}

fn load_repository_header(root: &Path) -> Result<GitSnapshot, String> {
    let branch = git_shared::run_git_checked(root, &["branch", "--show-current"])?
        .trim()
        .to_owned();
    let ahead_behind = git_shared::parse_ahead_behind(root);
    let branches = git_shared::run_git_checked(root, &["branch", "--format=%(refname:short)"])?
        .lines()
        .map(str::trim)
        .filter(|branch| !branch.is_empty())
        .map(str::to_owned)
        .collect();
    let remotes = git_shared::run_git_checked(root, &["remote"])?
        .lines()
        .map(str::trim)
        .filter(|remote| !remote.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let remote_branch_catalog = load_remote_branch_catalog(root, &remotes)?;
    let remote_branches = remote_branch_catalog
        .iter()
        .map(GitRemoteBranchRef::short_name)
        .collect();
    let local_tracking_branches = load_local_tracking_branches(root)?;
    let remote_catalog = remotes
        .iter()
        .map(|remote| load_remote_descriptor(root, remote))
        .collect::<Result<Vec<_>, _>>()?;
    let tracking =
        load_tracking_projection(root, &branch, ahead_behind.ahead, ahead_behind.behind)?;
    let worktrees = load_worktrees(root)?;
    let merge_in_progress =
        git_shared::run_git_checked(root, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_ok();
    Ok(GitSnapshot {
        branch,
        ahead: ahead_behind.ahead,
        behind: ahead_behind.behind,
        has_upstream: ahead_behind.has_upstream,
        branches,
        remote_branches,
        remote_branch_catalog,
        local_tracking_branches,
        worktrees,
        remotes,
        remote_catalog,
        tracking,
        merge_in_progress,
        ..GitSnapshot::default()
    })
}

fn load_remote_descriptor(root: &Path, name: &str) -> Result<GitRemoteDescriptor, String> {
    validate_remote_name(name)?;
    let fetch_url = git_shared::run_git(root, &["remote", "get-url", name]);
    let push_url = git_shared::run_git(root, &["remote", "get-url", "--push", name]);
    let fetch_url = fetch_url.trim();
    let push_url = push_url.trim();
    Ok(GitRemoteDescriptor {
        name: name.to_owned(),
        fetch_url_display: redact_remote_url(fetch_url),
        push_url_display: redact_remote_url(push_url),
        fetch_available: !fetch_url.is_empty(),
        push_available: !push_url.is_empty(),
    })
}

fn load_remote_branch_catalog(
    root: &Path,
    configured_remotes: &[String],
) -> Result<Vec<GitRemoteBranchRef>, String> {
    let raw = git_shared::run_git_checked(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(objectname)",
            "refs/remotes",
        ],
    )?;
    parse_remote_branch_catalog(&raw, configured_remotes)
}

fn parse_remote_branch_catalog(
    raw: &str,
    configured_remotes: &[String],
) -> Result<Vec<GitRemoteBranchRef>, String> {
    let mut remotes = configured_remotes
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    remotes.sort_unstable_by_key(|remote| std::cmp::Reverse(remote.len()));
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let (refname, oid) = match line.trim().split_once('\t') {
                Some(fields) => fields,
                None => return Some(Err(format!("Malformed remote-tracking ref: {line}"))),
            };
            let Some(name) = refname.strip_prefix("refs/remotes/") else {
                return Some(Err(format!("Malformed remote-tracking ref: {line}")));
            };
            if name.is_empty() || oid.is_empty() {
                return Some(Err(format!("Malformed remote-tracking ref: {line}")));
            }
            if name.ends_with("/HEAD") {
                return None;
            }
            let Some((remote, branch)) = remotes.iter().find_map(|remote| {
                name.strip_prefix(*remote)
                    .and_then(|suffix| suffix.strip_prefix('/'))
                    .filter(|branch| !branch.is_empty())
                    .map(|branch| (*remote, branch))
            }) else {
                // Removed remotes can leave refs/remotes/<name> entries behind. They are
                // not actionable and must not invalidate the configured-remote catalog.
                return None;
            };
            Some(Ok(GitRemoteBranchRef {
                remote: remote.to_owned(),
                branch: branch.to_owned(),
                oid: GitObjectId(oid.to_owned()),
            }))
        })
        .collect()
}

fn load_local_tracking_branches(root: &Path) -> Result<Vec<GitLocalTrackingBranch>, String> {
    let raw = git_shared::run_git_checked(
        root,
        &[
            "for-each-ref",
            "--format=%(refname:short)%09%(objectname)%09%(upstream:remotename)%09%(upstream:remoteref)",
            "refs/heads",
        ],
    )?;
    Ok(raw
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let local_name = fields.next()?.trim();
            let local_oid = fields.next()?.trim();
            let remote = fields.next()?.trim();
            let remote_ref = fields.next()?.trim();
            if local_name.is_empty()
                || local_oid.is_empty()
                || remote.is_empty()
                || remote_ref.is_empty()
            {
                return None;
            }
            let branch = remote_ref.strip_prefix("refs/heads/")?.to_owned();
            Some(GitLocalTrackingBranch {
                local: GitLocalBranchRef {
                    name: local_name.to_owned(),
                    oid: GitObjectId(local_oid.to_owned()),
                },
                upstream: GitRemoteBranchRef {
                    remote: remote.to_owned(),
                    branch,
                    oid: GitObjectId::default(),
                },
            })
        })
        .collect())
}

fn load_tracking_projection(
    root: &Path,
    branch: &str,
    ahead: usize,
    behind: usize,
) -> Result<GitTrackingProjection, String> {
    if branch.is_empty() {
        return Ok(GitTrackingProjection {
            relationship: GitTrackingRelationship::NoBranch,
            ..GitTrackingProjection::default()
        });
    }
    let local_oid = match resolve_revision_oid(root, branch) {
        Ok(oid) => oid,
        Err(_) if !has_head(root) => String::new(),
        Err(error) => return Err(error),
    };
    let local = GitLocalBranchRef {
        name: branch.to_owned(),
        oid: GitObjectId(local_oid),
    };
    let upstream_metadata = git_shared::run_git_checked(
        root,
        &[
            "for-each-ref",
            "--format=%(upstream:short)%09%(upstream:remotename)%09%(upstream:remoteref)",
            format!("refs/heads/{branch}").as_str(),
        ],
    )?;
    let mut upstream_fields = upstream_metadata.trim().split('\t');
    let upstream_short = upstream_fields.next().unwrap_or_default().to_owned();
    let remote = upstream_fields.next().unwrap_or_default().to_owned();
    let remote_ref = upstream_fields.next().unwrap_or_default().to_owned();
    if upstream_short.is_empty() && remote.is_empty() && remote_ref.is_empty() {
        return Ok(GitTrackingProjection {
            local: Some(local),
            relationship: GitTrackingRelationship::NoUpstream,
            ..GitTrackingProjection::default()
        });
    }
    let upstream_branch = remote_ref
        .strip_prefix("refs/heads/")
        .map(str::to_owned)
        .or_else(|| {
            upstream_short
                .split_once('/')
                .map(|(_, name)| name.to_owned())
        })
        .ok_or_else(|| "Git reported an upstream without a remote branch name.".to_owned())?;
    let upstream_oid = resolve_revision_oid(root, &upstream_short).ok();
    if upstream_oid.is_none() {
        return Ok(GitTrackingProjection {
            local: Some(local),
            upstream: Some(GitRemoteBranchRef {
                remote,
                branch: upstream_branch,
                oid: GitObjectId::default(),
            }),
            ahead,
            behind,
            relationship: GitTrackingRelationship::UpstreamMissing,
            last_successful_fetch: None,
        });
    }
    let relationship = match (ahead, behind) {
        (0, 0) => GitTrackingRelationship::InSync,
        (ahead, 0) => GitTrackingRelationship::Ahead { commits: ahead },
        (0, behind) => GitTrackingRelationship::Behind { commits: behind },
        (ahead, behind) => GitTrackingRelationship::Diverged { ahead, behind },
    };
    Ok(GitTrackingProjection {
        local: Some(local),
        upstream: Some(GitRemoteBranchRef {
            remote,
            branch: upstream_branch,
            oid: GitObjectId(upstream_oid.expect("upstream OID checked above")),
        }),
        ahead,
        behind,
        relationship,
        last_successful_fetch: None,
    })
}

fn load_worktrees(root: &Path) -> Result<Vec<GitWorktreeRecord>, String> {
    let raw = git_shared::run_git_checked(root, &["worktree", "list", "--porcelain"])?;
    let current_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut records = Vec::new();
    let mut record = GitWorktreeRecord::default();
    let mut has_record = false;
    for line in raw.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if has_record {
                record.current = record
                    .path
                    .canonicalize()
                    .unwrap_or_else(|_| record.path.clone())
                    == current_root;
                records.push(std::mem::take(&mut record));
                has_record = false;
            }
            continue;
        }
        if let Some(path) = line.strip_prefix("worktree ") {
            record.path = PathBuf::from(path);
            has_record = true;
        } else if let Some(head) = line.strip_prefix("HEAD ") {
            record.head = head.to_owned();
        } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
            record.branch = Some(branch.to_owned());
        } else if line == "locked" || line.starts_with("locked ") {
            record.locked = true;
        } else if line == "prunable" || line.starts_with("prunable ") {
            record.prunable = true;
        }
    }
    Ok(records)
}

fn stream_tracked_reviews(
    root: &Path,
    cancellation: &GitCatalogCancellation,
    mut emit: impl FnMut(GitReviewRecord) -> Result<(), String>,
) -> Result<(), String> {
    let (mut child, _owner) = ultra_terminal_core::shutdown::Owner::spawn(
        Command::new("git")
            .args(["status", "--porcelain=v2", "-z", "--untracked-files=no"])
            .current_dir(root)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|error| format!("failed to run git status: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "git status stdout was unavailable".to_owned())?;
    let mut reader = BufReader::new(stdout);
    loop {
        if cancellation.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        let mut raw = Vec::new();
        if reader
            .read_until(0, &mut raw)
            .map_err(|error| format!("failed to read git status: {error}"))?
            == 0
        {
            break;
        }
        let is_rename = raw.starts_with(b"2 ");
        if is_rename {
            reader
                .read_until(0, &mut raw)
                .map_err(|error| format!("failed to read git rename status: {error}"))?;
        }
        let statuses = parse_git_status(&String::from_utf8_lossy(&raw));
        if let Some(review) = review_from_statuses(&statuses) {
            emit(review)?;
        }
    }
    finish_git_child(child, "git status")
}

fn stream_untracked_reviews(
    root: &Path,
    cancellation: &GitCatalogCancellation,
    mut emit: impl FnMut(GitReviewRecord) -> Result<(), String>,
) -> Result<(), String> {
    let (mut child, _owner) = ultra_terminal_core::shutdown::Owner::spawn(
        Command::new("git")
            .args(["ls-files", "--others", "--exclude-standard", "-z"])
            .current_dir(root)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|error| format!("failed to list untracked files: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "git untracked stdout was unavailable".to_owned())?;
    let mut reader = BufReader::new(stdout);
    loop {
        if cancellation.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        let mut raw = Vec::new();
        if reader
            .read_until(0, &mut raw)
            .map_err(|error| format!("failed to read untracked files: {error}"))?
            == 0
        {
            break;
        }
        if raw.last() == Some(&0) {
            raw.pop();
        }
        if raw.is_empty() {
            continue;
        }
        emit(GitFileReview {
            path: PathBuf::from(String::from_utf8_lossy(&raw).into_owned()),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Untracked),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        })?;
    }
    finish_git_child(child, "git ls-files")
}

fn ensure_catalog_active(cancellation: &GitCatalogCancellation) -> Result<(), String> {
    if cancellation.is_cancelled() {
        Err("Git catalog refresh cancelled".to_owned())
    } else {
        Ok(())
    }
}

fn finish_git_child(mut child: std::process::Child, label: &str) -> Result<(), String> {
    let mut stderr = Vec::new();
    if let Some(mut pipe) = child.stderr.take() {
        pipe.read_to_end(&mut stderr)
            .map_err(|error| format!("failed to read {label} stderr: {error}"))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("failed to wait for {label}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        let message = String::from_utf8_lossy(&stderr).trim().to_owned();
        Err(if message.is_empty() {
            format!("{label} exited with {status}")
        } else {
            message
        })
    }
}

fn review_from_statuses(statuses: &[GitFileStatus]) -> Option<GitReviewRecord> {
    let path = statuses.first()?.path.clone();
    let mut review = GitFileReview {
        path,
        staged_kind: None,
        unstaged_kind: None,
        staged_stats: GitLineStats::default(),
        unstaged_stats: GitLineStats::default(),
        conflicted: false,
    };
    for status in statuses {
        review.conflicted |= status.kind == FileChangeKind::Conflicted;
        if status.staged {
            review.staged_kind = Some(status.kind.clone());
        } else {
            review.unstaged_kind = Some(status.kind.clone());
        }
    }
    Some(review)
}

#[derive(Debug)]
struct BoundedGitStatus {
    raw: String,
    truncated: bool,
}

#[derive(Debug)]
struct BoundedNulOutput {
    raw: Vec<u8>,
    records: usize,
    truncated: bool,
}

fn load_bounded_status(root: &Path, limit: usize) -> Result<BoundedGitStatus, String> {
    let tracked = run_git_nul_bounded(
        root,
        &["status", "--porcelain=v2", "-z", "--untracked-files=no"],
        limit,
        true,
    )?;
    let mut raw = tracked.raw;
    let mut truncated = tracked.truncated;
    let remaining = limit.saturating_sub(tracked.records);

    if !truncated && remaining > 0 {
        let untracked = run_git_nul_bounded(
            root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            remaining,
            false,
        )?;
        for path in untracked.raw.split(|byte| *byte == 0) {
            if path.is_empty() {
                continue;
            }
            raw.extend_from_slice(b"? ");
            raw.extend_from_slice(path);
            raw.push(0);
        }
        truncated = untracked.truncated;
    }

    Ok(BoundedGitStatus {
        raw: String::from_utf8_lossy(&raw).into_owned(),
        truncated,
    })
}

fn run_git_nul_bounded(
    root: &Path,
    args: &[&str],
    limit: usize,
    rename_records_have_second_field: bool,
) -> Result<BoundedNulOutput, String> {
    if limit == 0 {
        return Ok(BoundedNulOutput {
            raw: Vec::new(),
            records: 0,
            truncated: true,
        });
    }

    let (mut child, _owner) = ultra_terminal_core::shutdown::Owner::spawn(
        Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|error| format!("failed to run git: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "git stdout was unavailable".to_owned())?;
    let mut reader = BufReader::new(stdout);
    let mut raw = Vec::new();
    let mut records = 0usize;
    let mut truncated = false;

    while records < limit {
        let start = raw.len();
        if reader
            .read_until(0, &mut raw)
            .map_err(|error| format!("failed to read git output: {error}"))?
            == 0
        {
            break;
        }
        let end = raw.len().saturating_sub(1);
        let is_rename = rename_records_have_second_field
            && raw
                .get(start..end)
                .is_some_and(|record| record.starts_with(b"2 "));
        if is_rename
            && reader
                .read_until(0, &mut raw)
                .map_err(|error| format!("failed to read git rename output: {error}"))?
                == 0
        {
            break;
        }
        records = records.saturating_add(1);
    }

    if records == limit {
        let mut probe = Vec::new();
        if reader
            .read_until(0, &mut probe)
            .map_err(|error| format!("failed to probe git output: {error}"))?
            > 0
        {
            truncated = true;
            let _ = child.kill();
        }
    }
    drop(reader);

    let mut stderr = Vec::new();
    if let Some(mut pipe) = child.stderr.take() {
        pipe.read_to_end(&mut stderr)
            .map_err(|error| format!("failed to read git error output: {error}"))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("failed to wait for git: {error}"))?;
    if !truncated && !status.success() {
        let message = String::from_utf8_lossy(&stderr).trim().to_owned();
        return Err(if message.is_empty() {
            format!("git exited with {status}")
        } else {
            message
        });
    }

    Ok(BoundedNulOutput {
        raw,
        records,
        truncated,
    })
}

fn load_numstat(root: &Path, staged: bool, paths: &BTreeSet<PathBuf>) -> Result<String, String> {
    if paths.is_empty() {
        return Ok(String::new());
    }
    let mut arguments = vec!["diff".to_owned()];
    if staged {
        arguments.push("--cached".to_owned());
    }
    arguments.extend([
        "--numstat".to_owned(),
        "--no-ext-diff".to_owned(),
        "--".to_owned(),
    ]);
    arguments.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    git_shared::run_git_checked(root, &arguments)
}

pub fn load_file_diff(root: &Path, path: &Path, source: DiffSource) -> Result<GitDiff, String> {
    validate_repo_relative_path(path)?;
    let path_string = path.display().to_string();
    let raw = match source {
        DiffSource::Staged => git_shared::run_git_checked(
            root,
            &[
                "diff",
                "--cached",
                "--no-ext-diff",
                "--",
                path_string.as_str(),
            ],
        )?,
        DiffSource::Unstaged => {
            let raw = git_shared::run_git_checked(
                root,
                &["diff", "--no-ext-diff", "--", path_string.as_str()],
            )?;
            if raw.is_empty()
                && let Some(diff) = untracked_diff(root, path)
            {
                return Ok(diff);
            }
            raw
        }
    };
    Ok(parse_diffs(&raw, source)
        .into_iter()
        .find(|diff| diff.path == path)
        .unwrap_or_else(|| GitDiff {
            path: path.to_path_buf(),
            source,
            file_header: Vec::new(),
            hunks: Vec::new(),
        }))
}

pub fn load_review_stats(root: &Path, review: &GitReviewRecord) -> Result<GitReviewStats, String> {
    validate_repo_relative_path(&review.path)?;
    let paths = BTreeSet::from([review.path.clone()]);
    let staged = if review.staged_kind.is_some() {
        parse_numstat(&load_numstat(root, true, &paths)?)
            .remove(&review.path)
            .unwrap_or_default()
    } else {
        GitLineStats::default()
    };
    let unstaged = if review.unstaged_kind.is_some() {
        if matches!(review.unstaged_kind, Some(FileChangeKind::Untracked)) {
            untracked_stats(root, &review.path)
        } else {
            parse_numstat(&load_numstat(root, false, &paths)?)
                .remove(&review.path)
                .unwrap_or_default()
        }
    } else {
        GitLineStats::default()
    };
    Ok(GitReviewStats { staged, unstaged })
}

pub fn execute_mutation(
    root: &Path,
    scope: GitMutationScope,
    mutation: GitMutation,
) -> GitMutationResult {
    let operation = validate_mutation_fingerprint(root, scope.repository_fingerprint)
        .map_err(|diagnostic| GitBackendError {
            kind: GitBackendErrorKind::Stale,
            operation: GitOperationKind::Mutation,
            summary: "The repository changed before this operation could run.".to_owned(),
            remediation: Some("Refresh and try the operation again.".to_owned()),
            diagnostic: Some(diagnostic),
        })
        .and_then(|()| {
            if let GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Merge(
                request,
            ))) = &mutation
                && request.repository_fingerprint != scope.repository_fingerprint
            {
                return Err(GitBackendError {
                    kind: GitBackendErrorKind::Stale,
                    operation: GitOperationKind::Mutation,
                    summary: "The merge preview no longer matches the repository.".to_owned(),
                    remediation: Some(
                        "Refresh the branch relationship and select the branches again.".to_owned(),
                    ),
                    diagnostic: None,
                });
            }
            Ok(())
        })
        .and_then(|()| SystemGitBackend.mutate(root, &mutation));
    let path_presentation = operation.as_ref().ok().and_then(|outcome| {
        (!matches!(outcome, GitOperationOutcome::MergeConflicted(_)))
            .then_some(())
            .and_then(|()| {
                mutation
                    .path()
                    .map(|path| load_path_presentation(root, path))
            })
    });
    GitMutationResult {
        scope,
        mutation,
        result: operation,
        path_presentation,
    }
}

pub fn execute_mutation_cancellable(
    root: &Path,
    scope: GitMutationScope,
    mutation: GitMutation,
    cancellation: GitNetworkCancellation,
) -> GitMutationResult {
    let operation = validate_mutation_fingerprint(root, scope.repository_fingerprint)
        .map_err(|diagnostic| GitBackendError {
            kind: GitBackendErrorKind::Stale,
            operation: GitOperationKind::Mutation,
            summary: "The repository changed before this operation could run.".to_owned(),
            remediation: Some("Refresh and try the operation again.".to_owned()),
            diagnostic: Some(diagnostic),
        })
        .and_then(|()| match &mutation {
            GitMutation::Repository(GitRepositoryMutation::Remote(remote)) => {
                execute_remote_mutation_cancellable(root, remote, &cancellation)
            }
            _ => SystemGitBackend.mutate(root, &mutation),
        });
    GitMutationResult {
        scope,
        mutation,
        result: operation,
        path_presentation: None,
    }
}

fn execute_remote_mutation_cancellable(
    root: &Path,
    mutation: &GitRemoteMutation,
    cancellation: &GitNetworkCancellation,
) -> Result<GitOperationOutcome, GitBackendError> {
    let (operation, arguments) = match mutation {
        GitRemoteMutation::Fetch(request) => {
            validate_remote_descriptor(root, &request.remote)
                .map_err(|error| GitBackendError::command(GitOperationKind::Fetch, error))?;
            if !request.remote.fetch_available {
                return Err(GitBackendError {
                    kind: GitBackendErrorKind::UnavailableRemote,
                    operation: GitOperationKind::Fetch,
                    summary: "The selected remote has no usable fetch URL.".to_owned(),
                    remediation: Some(
                        "Configure a fetch URL for this remote, then try again.".to_owned(),
                    ),
                    diagnostic: None,
                });
            }
            (
                GitOperationKind::Fetch,
                vec![
                    "fetch".to_owned(),
                    "--no-prune".to_owned(),
                    request.remote.name.clone(),
                ],
            )
        }
        GitRemoteMutation::Push(request) => {
            validate_local_branch_ref(root, &request.local)
                .map_err(|error| GitBackendError::command(GitOperationKind::Push, error))?;
            validate_remote_name(&request.destination.remote)
                .map_err(|error| GitBackendError::command(GitOperationKind::Push, error))?;
            let remote = load_remote_descriptor(root, &request.destination.remote)
                .map_err(|error| GitBackendError::command(GitOperationKind::Push, error))?;
            if !remote.push_available {
                return Err(GitBackendError {
                    kind: GitBackendErrorKind::UnavailableRemote,
                    operation: GitOperationKind::Push,
                    summary: "The selected remote has no usable push URL.".to_owned(),
                    remediation: Some(
                        "Configure a push URL for this remote, then try again.".to_owned(),
                    ),
                    diagnostic: None,
                });
            }
            validate_branch_name(&request.destination.branch)
                .map_err(|error| GitBackendError::command(GitOperationKind::Push, error))?;
            if !request.destination.oid.0.is_empty() {
                validate_optional_remote_branch_oid(root, &request.destination)
                    .map_err(|error| GitBackendError::command(GitOperationKind::Push, error))?;
            }
            let mut arguments = vec!["push".to_owned()];
            if request.set_upstream {
                arguments.push("--set-upstream".to_owned());
            }
            arguments.push(request.destination.remote.clone());
            arguments.push(format!(
                "{}:refs/heads/{}",
                request.local.name, request.destination.branch
            ));
            (GitOperationKind::Push, arguments)
        }
        GitRemoteMutation::PullFastForwardOnly(request) => {
            validate_local_branch_ref(root, &request.local)
                .map_err(|error| GitBackendError::command(GitOperationKind::Pull, error))?;
            validate_remote_branch_ref(root, &request.upstream)
                .map_err(|error| GitBackendError::command(GitOperationKind::Pull, error))?;
            if matches!(
                request.relationship,
                GitTrackingRelationship::Diverged { .. }
            ) {
                return Err(GitBackendError {
                    kind: GitBackendErrorKind::Diverged,
                    operation: GitOperationKind::Pull,
                    summary: "The local branch and its upstream have diverged.".to_owned(),
                    remediation: Some(
                        concat!(
                            "Merge or rebase explicitly before pulling. ",
                            env!("ULTRA_PRODUCT_NAME"),
                            " will not choose for you."
                        )
                        .to_owned(),
                    ),
                    diagnostic: None,
                });
            }
            let current = git_shared::run_git_checked(root, &["branch", "--show-current"])
                .map_err(|error| GitBackendError::command(GitOperationKind::Pull, error))?
                .trim()
                .to_owned();
            if current != request.local.name {
                return Err(GitBackendError::command(
                    GitOperationKind::Pull,
                    "The selected local branch is no longer checked out.".to_owned(),
                ));
            }
            (
                GitOperationKind::Pull,
                vec![
                    "pull".to_owned(),
                    "--ff-only".to_owned(),
                    "--no-rebase".to_owned(),
                    request.upstream.remote.clone(),
                    request.upstream.branch.clone(),
                ],
            )
        }
        GitRemoteMutation::CreateTrackingBranch(request) => {
            validate_remote_branch_ref(root, &request.remote_branch).map_err(|error| {
                GitBackendError::command(GitOperationKind::CreateTrackingBranch, error)
            })?;
            validate_branch_name(&request.local_branch).map_err(|error| {
                GitBackendError::command(GitOperationKind::CreateTrackingBranch, error)
            })?;
            if local_branch_exists(root, &request.local_branch) {
                validate_existing_tracking_branch(root, request).map_err(|error| {
                    GitBackendError::command(GitOperationKind::CreateTrackingBranch, error)
                })?;
                if !request.switch_after_creation {
                    return Ok(GitOperationOutcome::NoChange);
                }
                return run_git_cancellable(
                    root,
                    &["switch".to_owned(), request.local_branch.clone()],
                    cancellation,
                )
                .map(|_| GitOperationOutcome::Changed)
                .map_err(|error| {
                    GitBackendError::command(GitOperationKind::CreateTrackingBranch, error)
                });
            }
            return create_tracking_branch_cancellable(root, request, cancellation)
                .map(|_| GitOperationOutcome::Changed)
                .map_err(|error| {
                    GitBackendError::command(GitOperationKind::CreateTrackingBranch, error)
                });
        }
    };
    run_git_cancellable(root, &arguments, cancellation)
        .map(|_| GitOperationOutcome::Changed)
        .map_err(|error| GitBackendError::command(operation, error))
}

fn create_tracking_branch_cancellable(
    root: &Path,
    request: &GitTrackingBranchRequest,
    cancellation: &GitNetworkCancellation,
) -> Result<(), String> {
    let exact_remote_ref = format!(
        "refs/remotes/{}/{}",
        request.remote_branch.remote, request.remote_branch.branch
    );
    run_git_cancellable(
        root,
        &[
            "branch".to_owned(),
            "--no-track".to_owned(),
            request.local_branch.clone(),
            exact_remote_ref,
        ],
        cancellation,
    )?;
    let remote_key = format!("branch.{}.remote", request.local_branch);
    let merge_key = format!("branch.{}.merge", request.local_branch);
    if let Err(error) = run_git_cancellable(
        root,
        &[
            "config".to_owned(),
            "--local".to_owned(),
            remote_key.clone(),
            request.remote_branch.remote.clone(),
        ],
        cancellation,
    ) {
        cleanup_incomplete_tracking_branch(root, &request.local_branch, &remote_key, &merge_key);
        return Err(error);
    }
    if let Err(error) = run_git_cancellable(
        root,
        &[
            "config".to_owned(),
            "--local".to_owned(),
            merge_key.clone(),
            format!("refs/heads/{}", request.remote_branch.branch),
        ],
        cancellation,
    ) {
        cleanup_incomplete_tracking_branch(root, &request.local_branch, &remote_key, &merge_key);
        return Err(error);
    }
    if request.switch_after_creation
        && let Err(error) = run_git_cancellable(
            root,
            &["switch".to_owned(), request.local_branch.clone()],
            cancellation,
        )
    {
        cleanup_incomplete_tracking_branch(root, &request.local_branch, &remote_key, &merge_key);
        return Err(error);
    }
    Ok(())
}

fn cleanup_incomplete_tracking_branch(
    root: &Path,
    local_branch: &str,
    remote_key: &str,
    merge_key: &str,
) {
    let _ = git_shared::run_git_checked(root, &["config", "--local", "--unset", remote_key]);
    let _ = git_shared::run_git_checked(root, &["config", "--local", "--unset", merge_key]);
    let local_ref = format!("refs/heads/{local_branch}");
    let _ = git_shared::run_git_checked(root, &["update-ref", "-d", &local_ref]);
}

fn local_branch_exists(root: &Path, name: &str) -> bool {
    git_shared::run_git_checked(
        root,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{name}"),
        ],
    )
    .is_ok()
}

fn validate_existing_tracking_branch(
    root: &Path,
    request: &GitTrackingBranchRequest,
) -> Result<(), String> {
    let upstream = git_shared::run_git_checked(
        root,
        &[
            "for-each-ref",
            "--format=%(upstream:short)",
            &format!("refs/heads/{}", request.local_branch),
        ],
    )?
    .trim()
    .to_owned();
    if upstream == request.remote_branch.short_name() {
        Ok(())
    } else {
        Err(format!(
            "Local branch '{}' already exists and does not track '{}'.",
            request.local_branch,
            request.remote_branch.short_name()
        ))
    }
}

fn run_git_cancellable(
    root: &Path,
    arguments: &[String],
    cancellation: &GitNetworkCancellation,
) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .args(arguments)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0");
    run_command_cancellable(command, cancellation, GIT_NETWORK_OPERATION_TIMEOUT)
}

fn run_command_cancellable(
    mut command: Command,
    cancellation: &GitNetworkCancellation,
    timeout: Duration,
) -> Result<String, String> {
    if cancellation.is_cancelled() {
        return Err("Git operation cancelled.".to_owned());
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, owner) = ultra_terminal_core::shutdown::Owner::spawn(&mut command)
        .map_err(|error| format!("Failed to launch Git: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture Git stdout.".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "Failed to capture Git stderr.".to_owned())?;
    let stdout_reader = spawn_bounded_pipe_reader(stdout);
    let stderr_reader = spawn_bounded_pipe_reader(stderr);
    let started = Instant::now();
    let status = loop {
        if cancellation.is_cancelled() {
            terminate_git_process_tree(&mut child);
            let _ = join_pipe_reader(stdout_reader, "stdout");
            let _ = join_pipe_reader(stderr_reader, "stderr");
            return Err("Git operation cancelled.".to_owned());
        }
        if started.elapsed() >= timeout {
            terminate_git_process_tree(&mut child);
            let _ = join_pipe_reader(stdout_reader, "stdout");
            let _ = join_pipe_reader(stderr_reader, "stderr");
            return Err("Git network operation timed out.".to_owned());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                terminate_git_process_tree(&mut child);
                let _ = join_pipe_reader(stdout_reader, "stdout");
                let _ = join_pipe_reader(stderr_reader, "stderr");
                return Err(format!("Failed while waiting for Git: {error}"));
            }
        }
    };
    drop(owner);
    let stdout = join_pipe_reader(stdout_reader, "stdout")?;
    let stderr = join_pipe_reader(stderr_reader, "stderr")?;
    if status.success() {
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&stdout).trim().to_owned();
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

fn spawn_bounded_pipe_reader(
    mut pipe: impl Read + Send + 'static,
) -> thread::JoinHandle<Result<Vec<u8>, String>> {
    thread::spawn(move || {
        let mut tail = VecDeque::with_capacity(GIT_DIAGNOSTIC_TAIL_BYTES);
        let mut chunk = [0_u8; 16 * 1024];
        loop {
            let read = pipe
                .read(&mut chunk)
                .map_err(|error| format!("Failed to drain Git output: {error}"))?;
            if read == 0 {
                break;
            }
            tail.extend(&chunk[..read]);
            let excess = tail.len().saturating_sub(GIT_DIAGNOSTIC_TAIL_BYTES);
            if excess > 0 {
                tail.drain(..excess);
            }
        }
        Ok(tail.into_iter().collect())
    })
}

fn join_pipe_reader(
    reader: thread::JoinHandle<Result<Vec<u8>, String>>,
    stream: &str,
) -> Result<Vec<u8>, String> {
    reader
        .join()
        .map_err(|_| format!("Git {stream} reader panicked."))?
}

fn terminate_git_process_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        let process_group = -(child.id() as i32);
        // Git transports and hooks may outlive the Git parent while retaining its
        // output pipes. Terminate the owned process group so cancellation never
        // waits for a credential helper, hook, or transport child to finish.
        unsafe {
            libc::kill(process_group, libc::SIGTERM);
        }
        thread::sleep(Duration::from_millis(20));
        unsafe {
            libc::kill(process_group, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn load_path_presentation(root: &Path, path: &Path) -> Result<GitPathPresentation, String> {
    validate_repo_relative_path(path)?;
    let path_string = path.to_string_lossy();
    let raw = git_shared::run_git_checked(
        root,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--",
            path_string.as_ref(),
        ],
    )?;
    let statuses = parse_git_status(&raw)
        .into_iter()
        .filter(|status| status.path == path)
        .collect::<Vec<_>>();
    let review = review_from_statuses(&statuses);
    let stats = review
        .as_ref()
        .map(|review| load_review_stats(root, review))
        .transpose()?;
    let mut patches = Vec::with_capacity(2);
    if let Some(review) = &review {
        for source in [DiffSource::Staged, DiffSource::Unstaged] {
            if review.has_source(source) {
                patches.push(load_file_diff(root, path, source)?);
            }
        }
    }
    Ok(GitPathPresentation {
        path: path.to_path_buf(),
        review,
        stats,
        patches,
        repository_fingerprint: load_git_repository_fingerprint(root)?,
    })
}

fn execute_validated_mutation_with_outcome(
    root: &Path,
    mutation: &GitMutation,
) -> Result<GitOperationOutcome, String> {
    if let GitMutation::Repository(mutation) = mutation {
        return execute_repository_mutation(root, mutation);
    }
    execute_validated_mutation(root, mutation)?;
    Ok(GitOperationOutcome::Changed)
}

fn execute_validated_mutation(root: &Path, mutation: &GitMutation) -> Result<(), String> {
    match mutation {
        GitMutation::File(GitFileMutation::Stage(path)) => {
            run_git_path(root, &["add", "--"], path)?;
        }
        GitMutation::File(GitFileMutation::Unstage(path)) => {
            unstage_paths(root, std::slice::from_ref(path))?;
        }
        GitMutation::File(GitFileMutation::Revert(path)) => {
            require_head(
                root,
                "Cannot revert tracked changes without a HEAD baseline.",
            )?;
            run_git_path(
                root,
                &["restore", "--source=HEAD", "--staged", "--worktree", "--"],
                path,
            )?;
        }
        GitMutation::File(GitFileMutation::DeleteUntracked(path)) => {
            remove_untracked(root, path)?;
        }
        GitMutation::Hunk(mutation) => execute_hunk_mutation(root, mutation)?,
        GitMutation::Conflict(mutation) => execute_conflict_mutation(root, mutation)?,
        GitMutation::Index(GitIndexMutation::StageAll) => {
            git_shared::run_git_checked(root, &["add", "-A", "--", "."])?;
        }
        GitMutation::Index(GitIndexMutation::UnstageAll) => {
            unstage_paths(root, &[])?;
        }
        GitMutation::Index(GitIndexMutation::DiscardAll) => {
            require_head(root, "Cannot discard changes without a HEAD baseline.")?;
            git_shared::run_git_checked(
                root,
                &[
                    "restore",
                    "--source=HEAD",
                    "--staged",
                    "--worktree",
                    "--",
                    ".",
                ],
            )?;
        }
        GitMutation::Index(GitIndexMutation::DeleteAllUntracked(paths)) => {
            delete_untracked_paths(root, paths)?;
        }
        GitMutation::Commit(request) => execute_commit(root, request)?,
        GitMutation::Repository(_) => {
            return Err("Repository mutations must use SystemGitBackend.".to_owned());
        }
    }
    Ok(())
}

fn execute_conflict_mutation(root: &Path, mutation: &GitConflictMutation) -> Result<(), String> {
    let path = match mutation {
        GitConflictMutation::Keep { path, .. } | GitConflictMutation::MarkResolved { path } => path,
    };
    validate_repo_relative_path(path)?;
    let path_string = path.to_string_lossy();
    match mutation {
        GitConflictMutation::Keep { side, .. } => {
            let side = match side {
                GitConflictSide::Target => "--ours",
                GitConflictSide::Incoming => "--theirs",
            };
            git_shared::run_git_checked(root, &["checkout", side, "--", path_string.as_ref()])?;
            git_shared::run_git_checked(root, &["add", "--", path_string.as_ref()])?;
        }
        GitConflictMutation::MarkResolved { .. } => {
            git_shared::run_git_checked(root, &["add", "--", path_string.as_ref()])?;
        }
    }
    let unresolved =
        git_shared::run_git_checked(root, &["ls-files", "-u", "--", path_string.as_ref()])?;
    if !unresolved.is_empty() {
        return Err(format!(
            "{} still has unresolved index entries.",
            path.display()
        ));
    }
    Ok(())
}

fn execute_repository_mutation(
    root: &Path,
    mutation: &GitRepositoryMutation,
) -> Result<GitOperationOutcome, String> {
    match mutation {
        GitRepositoryMutation::Branch(GitBranchMutation::Create {
            name,
            start_point,
            switch_after_creation,
        }) => {
            validate_branch_name(name)?;
            if let Some(start_point) = start_point {
                validate_revision(start_point)?;
            }
            let mut arguments = if *switch_after_creation {
                vec!["switch".to_owned(), "-c".to_owned(), name.clone()]
            } else {
                vec!["branch".to_owned(), name.clone()]
            };
            if let Some(start_point) = start_point {
                arguments.push(start_point.clone());
            }
            run_git_owned(root, arguments)?;
        }
        GitRepositoryMutation::Branch(GitBranchMutation::Switch { name }) => {
            validate_branch_name(name)?;
            git_shared::run_git_checked(root, &["switch", name])?;
        }
        GitRepositoryMutation::Branch(GitBranchMutation::Rename {
            current_name,
            new_name,
        }) => {
            validate_branch_name(current_name)?;
            validate_branch_name(new_name)?;
            git_shared::run_git_checked(root, &["branch", "-m", current_name, new_name])?;
        }
        GitRepositoryMutation::Branch(GitBranchMutation::DeleteMerged { name }) => {
            validate_branch_name(name)?;
            git_shared::run_git_checked(root, &["branch", "-d", name])?;
        }
        GitRepositoryMutation::Branch(GitBranchMutation::Merge(request)) => {
            validate_revision(&request.source.revision)?;
            validate_branch_name(&request.target.name)?;
            if !request.root.as_os_str().is_empty() {
                let requested_root = request
                    .root
                    .canonicalize()
                    .unwrap_or_else(|_| request.root.clone());
                let actual_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
                if requested_root != actual_root {
                    return Err("The merge target belongs to a different repository.".to_owned());
                }
            }
            let source_oid = resolve_revision_oid(root, &request.source.revision)?;
            let target_oid = resolve_revision_oid(root, &request.target.name)?;
            if source_oid != request.source.oid || target_oid != request.target.oid {
                return Err(
                    "The selected source or target branch changed before the merge could run."
                        .to_owned(),
                );
            }
            validate_merge_cleanup(root, request)?;
            let preview = load_merge_preview(root, &request.target.name, &request.source.revision)?;
            let current = git_shared::run_git_checked(root, &["branch", "--show-current"])?
                .trim()
                .to_owned();
            if current != request.target.name {
                git_shared::run_git_checked(root, &["switch", &request.target.name])?;
            }
            if matches!(preview.kind, GitMergeKind::AlreadyIntegrated) {
                return if execute_merge_cleanup(root, request).map_err(|error| {
                    format!("The source is already integrated, but cleanup failed. {error}")
                })? {
                    Ok(GitOperationOutcome::Changed)
                } else {
                    Ok(GitOperationOutcome::NoChange)
                };
            }
            if let Err(error) = git_shared::run_git_checked(
                root,
                &["merge", "--no-edit", "--", &request.source.revision],
            ) {
                let merge_paused = git_shared::run_git_checked(
                    root,
                    &["rev-parse", "-q", "--verify", "MERGE_HEAD"],
                )
                .is_ok();
                if merge_paused {
                    let conflict_set = GitBackend::conflicts(
                        &SystemGitBackend,
                        GitConflictRequest {
                            root: root.to_path_buf(),
                            source: request.source.label.clone(),
                            target: request.target.name.clone(),
                        },
                    )
                    .map_err(|error| {
                        error
                            .diagnostic
                            .clone()
                            .unwrap_or_else(|| error.user_message())
                    })?;
                    return Ok(GitOperationOutcome::MergeConflicted(GitMergeState {
                        source: request.source.label.clone(),
                        target: request.target.name.clone(),
                        conflicts: conflict_set
                            .entries
                            .iter()
                            .map(|entry| entry.path.clone())
                            .collect(),
                        entries: conflict_set.entries,
                    }));
                }
                return Err(error);
            }
            execute_merge_cleanup(root, request).map_err(|error| {
                format!("The merge completed, but source cleanup failed. {error}")
            })?;
            return Ok(GitOperationOutcome::Changed);
        }
        GitRepositoryMutation::Branch(GitBranchMutation::ContinueMerge) => {
            git_shared::run_git_checked(root, &["rev-parse", "-q", "--verify", "MERGE_HEAD"])
                .map_err(|_| "There is no merge waiting to be completed.".to_owned())?;
            let unresolved = git_shared::run_git_checked(root, &["ls-files", "-u"])?;
            if !unresolved.is_empty() {
                return Err("Resolve every conflicted file before continuing the merge.".to_owned());
            }
            git_shared::run_git_checked(root, &["commit", "--no-edit"])?;
        }
        GitRepositoryMutation::Branch(GitBranchMutation::AbortMerge) => {
            git_shared::run_git_checked(root, &["merge", "--abort"])?;
        }
        GitRepositoryMutation::Worktree(GitWorktreeMutation::Create { path, branch }) => {
            let path = resolve_worktree_destination(root, path)?;
            let path = path.to_string_lossy().into_owned();
            match branch {
                GitWorktreeBranch::Existing(branch) => {
                    validate_branch_name(branch)?;
                    git_shared::run_git_checked(
                        root,
                        &["worktree", "add", "--", path.as_str(), branch],
                    )?;
                }
                GitWorktreeBranch::New { name, start_point } => {
                    validate_branch_name(name)?;
                    if let Some(start_point) = start_point {
                        validate_revision(start_point)?;
                    }
                    let mut arguments = vec![
                        "worktree".to_owned(),
                        "add".to_owned(),
                        "-b".to_owned(),
                        name.clone(),
                        "--".to_owned(),
                        path,
                    ];
                    if let Some(start_point) = start_point {
                        arguments.push(start_point.clone());
                    }
                    run_git_owned(root, arguments)?;
                }
            }
        }
        GitRepositoryMutation::Worktree(GitWorktreeMutation::RemoveClean { path }) => {
            validate_removable_worktree(root, path)?;
            let path = path.to_string_lossy();
            git_shared::run_git_checked(root, &["worktree", "remove", "--", path.as_ref()])?;
        }
        GitRepositoryMutation::Remote(GitRemoteMutation::Fetch(request)) => {
            validate_remote_descriptor(root, &request.remote)?;
            git_shared::run_git_checked(root, &["fetch", "--no-prune", &request.remote.name])?;
        }
        GitRepositoryMutation::Remote(GitRemoteMutation::Push(request)) => {
            validate_local_branch_ref(root, &request.local)?;
            validate_remote_name(&request.destination.remote)?;
            validate_branch_name(&request.destination.branch)?;
            if !request.destination.oid.0.is_empty() {
                validate_optional_remote_branch_oid(root, &request.destination)?;
            }
            let refspec = format!(
                "{}:refs/heads/{}",
                request.local.name, request.destination.branch
            );
            let mut arguments = vec!["push".to_owned()];
            if request.set_upstream {
                arguments.push("--set-upstream".to_owned());
            }
            arguments.push(request.destination.remote.clone());
            arguments.push(refspec);
            run_git_owned(root, arguments)?;
        }
        GitRepositoryMutation::Remote(GitRemoteMutation::PullFastForwardOnly(request)) => {
            validate_local_branch_ref(root, &request.local)?;
            validate_remote_branch_ref(root, &request.upstream)?;
            if matches!(
                request.relationship,
                GitTrackingRelationship::Diverged { .. }
            ) {
                return Err(
                    "The local branch and its upstream have diverged. Merge or rebase explicitly before pulling."
                        .to_owned(),
                );
            }
            let current = git_shared::run_git_checked(root, &["branch", "--show-current"])?
                .trim()
                .to_owned();
            if current != request.local.name {
                return Err("The selected local branch is no longer checked out.".to_owned());
            }
            git_shared::run_git_checked(
                root,
                &[
                    "pull",
                    "--ff-only",
                    "--no-rebase",
                    &request.upstream.remote,
                    &request.upstream.branch,
                ],
            )?;
        }
        GitRepositoryMutation::Remote(GitRemoteMutation::CreateTrackingBranch(request)) => {
            validate_remote_branch_ref(root, &request.remote_branch)?;
            validate_branch_name(&request.local_branch)?;
            let upstream = request.remote_branch.short_name();
            let arguments = if request.switch_after_creation {
                vec![
                    "switch".to_owned(),
                    "-c".to_owned(),
                    request.local_branch.clone(),
                    "--track".to_owned(),
                    upstream,
                ]
            } else {
                vec![
                    "branch".to_owned(),
                    "--track".to_owned(),
                    request.local_branch.clone(),
                    upstream,
                ]
            };
            run_git_owned(root, arguments)?;
        }
    }
    Ok(GitOperationOutcome::Changed)
}

fn validate_remote_descriptor(root: &Path, expected: &GitRemoteDescriptor) -> Result<(), String> {
    let current = load_remote_descriptor(root, &expected.name)?;
    if current != *expected {
        return Err("The selected remote changed before the operation could run.".to_owned());
    }
    Ok(())
}

fn validate_local_branch_ref(root: &Path, expected: &GitLocalBranchRef) -> Result<(), String> {
    validate_branch_name(&expected.name)?;
    let current = resolve_revision_oid(root, &expected.name)?;
    if current != expected.oid.0 {
        return Err("The local branch changed before the operation could run.".to_owned());
    }
    Ok(())
}

fn validate_optional_remote_branch_oid(
    root: &Path,
    expected: &GitRemoteBranchRef,
) -> Result<(), String> {
    let revision = expected.short_name();
    match resolve_revision_oid(root, &revision) {
        Ok(current) if current == expected.oid.0 => Ok(()),
        Ok(_) => Err("The remote branch changed before the operation could run.".to_owned()),
        Err(_) if expected.oid.0.is_empty() => Ok(()),
        Err(error) => Err(error),
    }
}

fn validate_remote_branch_ref(root: &Path, expected: &GitRemoteBranchRef) -> Result<(), String> {
    validate_remote_name(&expected.remote)?;
    validate_branch_name(&expected.branch)?;
    validate_optional_remote_branch_oid(root, expected)
}

fn validate_merge_cleanup(root: &Path, request: &GitMergeRequest) -> Result<(), String> {
    match request.cleanup {
        GitMergeCleanup::KeepSource => Ok(()),
        GitMergeCleanup::DeleteSourceBranch => {
            if request.source.worktree.is_some() {
                return Err(
                    "A detached worktree source must be removed as a worktree, not deleted as a branch."
                        .to_owned(),
                );
            }
            validate_branch_name(&request.source.revision)?;
            if request.source.revision == request.target.name {
                return Err("The merge source and target must be different branches.".to_owned());
            }
            let _ = resolve_revision_oid(root, &request.source.revision)?;
            Ok(())
        }
        GitMergeCleanup::RemoveSourceWorktree => {
            let path = request.source.worktree.as_ref().ok_or_else(|| {
                "Only a detached worktree source can use worktree cleanup.".to_owned()
            })?;
            validate_removable_worktree(root, path)
        }
    }
}

fn execute_merge_cleanup(root: &Path, request: &GitMergeRequest) -> Result<bool, String> {
    match request.cleanup {
        GitMergeCleanup::KeepSource => Ok(false),
        GitMergeCleanup::DeleteSourceBranch => {
            git_shared::run_git_checked(root, &["branch", "-d", &request.source.revision])?;
            Ok(true)
        }
        GitMergeCleanup::RemoveSourceWorktree => {
            let path = request.source.worktree.as_ref().ok_or_else(|| {
                "The detached source worktree is no longer available for cleanup.".to_owned()
            })?;
            validate_removable_worktree(root, path)?;
            let path = path.to_string_lossy();
            git_shared::run_git_checked(root, &["worktree", "remove", "--", path.as_ref()])?;
            Ok(true)
        }
    }
}

fn resolve_revision_oid(root: &Path, revision: &str) -> Result<String, String> {
    validate_revision(revision)?;
    git_shared::run_git_checked(root, &["rev-parse", "--verify", revision])
        .map(|oid| oid.trim().to_owned())
}

fn load_conflicted_paths(root: &Path) -> Result<Vec<PathBuf>, String> {
    git_shared::run_git_checked(root, &["diff", "--name-only", "--diff-filter=U", "-z"]).map(
        |raw| {
            raw.split('\0')
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .collect()
        },
    )
}

fn run_git_owned(root: &Path, arguments: Vec<String>) -> Result<String, String> {
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    git_shared::run_git_checked(root, &arguments)
}

fn execute_hunk_mutation(root: &Path, mutation: &GitHunkMutation) -> Result<(), String> {
    let target = match mutation {
        GitHunkMutation::Stage(target)
        | GitHunkMutation::Unstage(target)
        | GitHunkMutation::RevertWorkingTree(target) => target,
    };
    match mutation {
        GitHunkMutation::Stage(_) | GitHunkMutation::RevertWorkingTree(_)
            if target.source != DiffSource::Unstaged =>
        {
            return Err("This hunk no longer belongs to the working tree.".to_owned());
        }
        GitHunkMutation::Unstage(_) if target.source != DiffSource::Staged => {
            return Err("This hunk is no longer staged.".to_owned());
        }
        _ => {}
    }
    let current = load_file_diff(root, &target.path, target.source)?;
    let envelope = GitPatchEnvelope::from(&current);
    let patch = envelope.patch_for(target.fingerprint).ok_or_else(|| {
        "This hunk changed before the operation could run. Refresh and try again.".to_owned()
    })?;
    let arguments: &[&str] = match mutation {
        GitHunkMutation::Stage(_) => &["apply", "--cached", "--check", "--recount", "-"],
        GitHunkMutation::Unstage(_) => &[
            "apply",
            "--cached",
            "--reverse",
            "--check",
            "--recount",
            "-",
        ],
        GitHunkMutation::RevertWorkingTree(_) => {
            &["apply", "--reverse", "--check", "--recount", "-"]
        }
    };
    git_shared::run_git_checked_with_stdin(root, arguments, &patch)?;
    let arguments: &[&str] = match mutation {
        GitHunkMutation::Stage(_) => &["apply", "--cached", "--recount", "-"],
        GitHunkMutation::Unstage(_) => &["apply", "--cached", "--reverse", "--recount", "-"],
        GitHunkMutation::RevertWorkingTree(_) => &["apply", "--reverse", "--recount", "-"],
    };
    git_shared::run_git_checked_with_stdin(root, arguments, &patch)?;
    Ok(())
}

fn execute_commit(root: &Path, request: &GitCommitRequest) -> Result<(), String> {
    let subject = request.subject.trim();
    if subject.is_empty() {
        return Err("Commit subject is required.".to_owned());
    }
    validate_mutation_fingerprint(root, request.staged_fingerprint)?;
    let snapshot = load_snapshot(root)?;
    if snapshot.has_conflicts() {
        return Err("Resolve conflicts before committing.".to_owned());
    }
    if !snapshot
        .reviews
        .iter()
        .any(|review| review.staged_kind.is_some())
    {
        return Err("Stage at least one change before committing.".to_owned());
    }
    let mut message = subject.to_owned();
    if !request.body.is_empty() {
        message.push_str("\n\n");
        message.push_str(&request.body);
    }
    if !message.ends_with('\n') {
        message.push('\n');
    }
    git_shared::run_git_checked_with_stdin(
        root,
        &["commit", "--file=-", "--cleanup=verbatim"],
        message.as_bytes(),
    )?;
    Ok(())
}

fn run_git_path(root: &Path, arguments: &[&str], path: &Path) -> Result<String, String> {
    validate_repo_relative_path(path)?;
    let path = path.to_string_lossy();
    let mut args = arguments.to_vec();
    args.push(path.as_ref());
    git_shared::run_git_checked(root, &args)
}

fn has_head(root: &Path) -> bool {
    git_shared::run_git_checked(root, &["rev-parse", "--verify", "HEAD"]).is_ok()
}

fn require_head(root: &Path, error: &str) -> Result<(), String> {
    has_head(root).then_some(()).ok_or_else(|| error.to_owned())
}

fn unstage_paths(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    if has_head(root) {
        if paths.is_empty() {
            git_shared::run_git_checked(root, &["restore", "--staged", "--", "."])?;
        } else {
            for path in paths {
                run_git_path(root, &["restore", "--staged", "--"], path)?;
            }
        }
    } else if paths.is_empty() {
        git_shared::run_git_checked(
            root,
            &["rm", "-r", "--cached", "--ignore-unmatch", "--", "."],
        )?;
    } else {
        for path in paths {
            run_git_path(root, &["rm", "--cached", "--ignore-unmatch", "--"], path)?;
        }
    }
    Ok(())
}

fn delete_untracked_paths(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let mut failures = Vec::new();
    for path in paths {
        if let Err(error) = remove_untracked(root, path) {
            failures.push(format!("{}: {error}", path.display()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Some untracked files could not be deleted:\n{}",
            failures.join("\n")
        ))
    }
}

fn snapshot_fingerprint(snapshot: &GitSnapshot) -> GitSnapshotFingerprint {
    let mut value = 0_u64;
    for review in &snapshot.reviews {
        value ^= fingerprint_record(review);
    }
    let mut metadata = std::collections::hash_map::DefaultHasher::new();
    snapshot.branch.hash(&mut metadata);
    snapshot.ahead.hash(&mut metadata);
    snapshot.behind.hash(&mut metadata);
    GitSnapshotFingerprint(value ^ metadata.finish())
}

fn validate_mutation_fingerprint(
    root: &Path,
    expected: GitSnapshotFingerprint,
) -> Result<(), String> {
    let current = load_mutation_fingerprint(root)?;
    if current == expected {
        Ok(())
    } else {
        Err("The repository changed before the operation could run. Refresh and try again.".into())
    }
}

fn load_mutation_fingerprint(root: &Path) -> Result<GitSnapshotFingerprint, String> {
    let status = load_bounded_status(root, usize::MAX)?;
    let files = parse_git_status(&status.raw);
    let mut reviews = BTreeMap::<PathBuf, Vec<GitFileStatus>>::new();
    for file in files {
        reviews.entry(file.path.clone()).or_default().push(file);
    }
    let mut value = reviews
        .into_values()
        .filter_map(|statuses| review_from_statuses(&statuses))
        .fold(0_u64, |fingerprint, review| {
            fingerprint ^ fingerprint_record(&review)
        });
    let branch = git_shared::run_git_checked(root, &["branch", "--show-current"])?
        .trim()
        .to_owned();
    let ahead_behind = git_shared::parse_ahead_behind(root);
    let mut metadata = std::collections::hash_map::DefaultHasher::new();
    branch.hash(&mut metadata);
    ahead_behind.ahead.hash(&mut metadata);
    ahead_behind.behind.hash(&mut metadata);
    value ^= metadata.finish();
    Ok(GitSnapshotFingerprint(value))
}

pub fn execute_action(root: &Path, action: GitAction) -> GitActionResult {
    let result = action_command(&action).and_then(|command| match command {
        ActionCommand::Git(arguments) => {
            let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
            let output = git_shared::run_git_checked(root, &arguments);
            if output.is_ok()
                && let GitAction::Pull {
                    branch,
                    set_upstream: true,
                } = &action
            {
                let upstream = format!("origin/{branch}");
                let _ = git_shared::run_git_checked(
                    root,
                    &["branch", "--set-upstream-to", upstream.as_str()],
                );
            }
            output
        }
    });
    let result = result.map(|output| action.success_message(&output));
    GitActionResult { action, result }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ActionCommand {
    Git(Vec<String>),
}

fn action_command(action: &GitAction) -> Result<ActionCommand, String> {
    match action {
        GitAction::Push {
            branch,
            set_upstream,
        } => {
            if *set_upstream {
                validate_branch_name(branch)?;
                Ok(ActionCommand::Git(vec![
                    "push".into(),
                    "-u".into(),
                    "origin".into(),
                    branch.clone(),
                ]))
            } else {
                Ok(ActionCommand::Git(vec!["push".into()]))
            }
        }
        GitAction::Pull {
            branch,
            set_upstream,
        } => {
            if *set_upstream {
                validate_branch_name(branch)?;
                Ok(ActionCommand::Git(vec![
                    "pull".into(),
                    "origin".into(),
                    branch.clone(),
                ]))
            } else {
                Ok(ActionCommand::Git(vec!["pull".into()]))
            }
        }
        GitAction::CheckoutBranch { name } => {
            validate_branch_name(name)?;
            Ok(ActionCommand::Git(vec!["switch".into(), name.clone()]))
        }
        GitAction::CreateBranch {
            name,
            switch_after_creation,
        } => {
            validate_branch_name(name)?;
            if *switch_after_creation {
                Ok(ActionCommand::Git(vec![
                    "switch".into(),
                    "-c".into(),
                    name.clone(),
                ]))
            } else {
                Ok(ActionCommand::Git(vec!["branch".into(), name.clone()]))
            }
        }
    }
}

fn validate_repo_relative_path(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("File path is required.".to_owned());
    }
    if path.is_absolute() {
        return Err(format!(
            "Absolute paths are not allowed: {}",
            path.display()
        ));
    }
    for component in path.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(format!("Path escapes the Git root: {}", path.display())),
        }
    }
    Ok(())
}

fn validate_branch_name(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Branch name is required.".to_owned());
    }
    if name.starts_with('-') || name.contains('\0') || name.contains('\n') || name.contains('\r') {
        return Err("Branch name contains invalid characters.".to_owned());
    }
    Ok(())
}

fn validate_revision(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("A branch or revision is required.".to_owned());
    }
    if value.starts_with('-')
        || value.contains('\0')
        || value.contains('\n')
        || value.contains('\r')
    {
        return Err("The branch or revision contains invalid characters.".to_owned());
    }
    Ok(())
}

fn validate_remote_name(name: &str) -> Result<(), String> {
    validate_revision(name).map_err(|_| "Remote name contains invalid characters.".to_owned())
}

fn validate_worktree_path(root: &Path, path: &Path) -> Result<(), String> {
    resolve_worktree_destination(root, path).map(|_| ())
}

fn resolve_worktree_destination(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("Worktree path is required.".to_owned());
    }
    let root = root
        .canonicalize()
        .map_err(|error| format!("Cannot resolve Git root: {error}"))?;
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.parent().unwrap_or(&root).join(path)
    };
    if path == root {
        return Err("The new worktree must use a different folder.".to_owned());
    }
    if path.exists()
        && path
            .read_dir()
            .is_ok_and(|mut entries| entries.next().is_some())
    {
        return Err("The worktree folder must be empty or not exist.".to_owned());
    }
    Ok(path)
}

fn validate_removable_worktree(root: &Path, path: &Path) -> Result<(), String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("Cannot resolve current worktree: {error}"))?;
    let path = path
        .canonicalize()
        .map_err(|error| format!("Cannot resolve worktree: {error}"))?;
    if path == root {
        return Err("The active worktree cannot remove itself.".to_owned());
    }
    let status = git_shared::run_git_checked(&path, &["status", "--porcelain=v2"])?;
    if !status.is_empty() {
        return Err("Only a clean worktree can be removed.".to_owned());
    }
    Ok(())
}

fn remove_untracked(root: &Path, relative: &Path) -> Result<String, String> {
    validate_repo_relative_path(relative)?;
    let root = root
        .canonicalize()
        .map_err(|error| format!("Cannot resolve Git root: {error}"))?;
    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let canonical_parent = root
        .join(parent)
        .canonicalize()
        .map_err(|error| format!("Cannot resolve {}: {error}", parent.display()))?;
    if !canonical_parent.starts_with(&root) {
        return Err(format!(
            "Refusing to delete path outside the Git root: {}",
            relative.display()
        ));
    }
    let file_name = relative
        .file_name()
        .ok_or_else(|| format!("Invalid untracked path: {}", relative.display()))?;
    let target = canonical_parent.join(file_name);
    let metadata = fs::symlink_metadata(&target)
        .map_err(|error| format!("Cannot inspect {}: {error}", relative.display()))?;
    if !metadata.file_type().is_file() && !metadata.file_type().is_symlink() {
        return Err(format!(
            "Refusing to delete non-file path: {}",
            relative.display()
        ));
    }
    fs::remove_file(&target)
        .map_err(|error| format!("Failed to delete {}: {error}", relative.display()))?;
    Ok(String::new())
}

fn parse_git_status(raw: &str) -> Vec<GitFileStatus> {
    let mut results = Vec::new();
    let mut records = raw.split_terminator('\0');
    while let Some(record) = records.next() {
        if record.starts_with("1 ") {
            let parts = record.splitn(9, ' ').collect::<Vec<_>>();
            if parts.len() != 9 {
                continue;
            }
            let xy = parts[1].as_bytes();
            let path = PathBuf::from(parts[8]);
            let submodule = parts[2] != "N...";
            let staged = xy.first().copied().unwrap_or(b'.');
            let unstaged = xy.get(1).copied().unwrap_or(b'.');
            if staged != b'.' {
                results.push(GitFileStatus {
                    path: path.clone(),
                    kind: if submodule {
                        FileChangeKind::Submodule
                    } else {
                        change_kind(staged)
                    },
                    staged: true,
                });
            }
            if unstaged != b'.' {
                results.push(GitFileStatus {
                    path,
                    kind: if submodule {
                        FileChangeKind::Submodule
                    } else {
                        change_kind(unstaged)
                    },
                    staged: false,
                });
            }
        } else if record.starts_with("2 ") {
            let parts = record.splitn(10, ' ').collect::<Vec<_>>();
            // In `-z` mode a rename or copy's original path is a separate
            // NUL-terminated field immediately after the destination record.
            // Consume it even if the destination record is malformed so it
            // can never be mistaken for another status record.
            let _original_path = records.next();
            if parts.len() != 10 {
                continue;
            }
            let xy = parts[1].as_bytes();
            let path = PathBuf::from(parts[9]);
            let submodule = parts[2] != "N...";
            let staged = xy.first().copied().unwrap_or(b'.');
            let unstaged = xy.get(1).copied().unwrap_or(b'.');
            if staged != b'.' {
                results.push(GitFileStatus {
                    path: path.clone(),
                    kind: if submodule {
                        FileChangeKind::Submodule
                    } else {
                        change_kind(staged)
                    },
                    staged: true,
                });
            }
            if unstaged != b'.' {
                results.push(GitFileStatus {
                    path,
                    kind: if submodule {
                        FileChangeKind::Submodule
                    } else {
                        change_kind(unstaged)
                    },
                    staged: false,
                });
            }
        } else if record.starts_with("u ") {
            let parts = record.splitn(11, ' ').collect::<Vec<_>>();
            if parts.len() == 11 {
                results.push(GitFileStatus {
                    path: PathBuf::from(parts[10]),
                    kind: FileChangeKind::Conflicted,
                    staged: false,
                });
            }
        } else if let Some(path) = record.strip_prefix("? ")
            && !path.ends_with('/')
        {
            // `--untracked-files=all` normally guarantees leaf entries. Keep
            // this guard so a collapsed directory summary from older or
            // synthetic porcelain data can never become a file review.
            results.push(GitFileStatus {
                path: PathBuf::from(path),
                kind: FileChangeKind::Untracked,
                staged: false,
            });
        }
    }
    results
}

fn parse_numstat(raw: &str) -> HashMap<PathBuf, GitLineStats> {
    raw.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let added = parts.next()?;
            let removed = parts.next()?;
            let path = PathBuf::from(parts.next()?);
            let binary = added == "-" || removed == "-";
            Some((
                path,
                GitLineStats {
                    added: added.parse().unwrap_or_default(),
                    removed: removed.parse().unwrap_or_default(),
                    binary,
                },
            ))
        })
        .collect()
}

fn build_file_reviews(
    root: &Path,
    files: &[GitFileStatus],
    staged_stats: &HashMap<PathBuf, GitLineStats>,
    unstaged_stats: &HashMap<PathBuf, GitLineStats>,
) -> Vec<GitFileReview> {
    let mut reviews = BTreeMap::<PathBuf, GitFileReview>::new();
    for file in files {
        let review = reviews
            .entry(file.path.clone())
            .or_insert_with(|| GitFileReview {
                path: file.path.clone(),
                staged_kind: None,
                unstaged_kind: None,
                staged_stats: GitLineStats::default(),
                unstaged_stats: GitLineStats::default(),
                conflicted: false,
            });
        review.conflicted |= file.kind == FileChangeKind::Conflicted;
        if file.staged {
            review.staged_kind = Some(file.kind.clone());
            review.staged_stats = staged_stats.get(&file.path).copied().unwrap_or_default();
        } else {
            review.unstaged_kind = Some(file.kind.clone());
            review.unstaged_stats = unstaged_stats.get(&file.path).copied().unwrap_or_else(|| {
                if file.kind == FileChangeKind::Untracked {
                    untracked_stats(root, &file.path)
                } else {
                    GitLineStats::default()
                }
            });
        }
    }
    reviews.into_values().collect()
}

fn untracked_stats(root: &Path, path: &Path) -> GitLineStats {
    let absolute = root.join(path);
    let Ok(metadata) = absolute.metadata() else {
        return GitLineStats::default();
    };
    if !metadata.is_file() {
        return GitLineStats::default();
    }
    if metadata.len() > MAX_UNTRACKED_STATS_BYTES {
        return GitLineStats {
            added: 0,
            removed: 0,
            binary: true,
        };
    }
    let Ok(bytes) = fs::read(absolute) else {
        return GitLineStats::default();
    };
    match String::from_utf8(bytes) {
        Ok(content) => GitLineStats {
            added: content.lines().count(),
            removed: 0,
            binary: false,
        },
        Err(_) => GitLineStats {
            added: 0,
            removed: 0,
            binary: true,
        },
    }
}

fn untracked_diff(root: &Path, path: &Path) -> Option<GitDiff> {
    const MAX_PREVIEW_BYTES: u64 = 1024 * 1024;

    validate_repo_relative_path(path).ok()?;
    let absolute = root.join(path);
    let metadata = absolute.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_PREVIEW_BYTES {
        return None;
    }
    let content = fs::read_to_string(absolute).ok()?;
    let count = content.lines().count() as u32;
    let lines = content
        .lines()
        .enumerate()
        .map(|(index, line)| DiffLine {
            old_line: None,
            new_line: Some(index as u32 + 1),
            kind: DiffLineKind::Added,
            text: line.to_owned(),
        })
        .collect();
    Some(GitDiff {
        path: path.to_path_buf(),
        source: DiffSource::Unstaged,
        file_header: Vec::new(),
        hunks: vec![DiffHunk {
            old_range: LineRange { start: 0, count: 0 },
            new_range: LineRange { start: 1, count },
            lines,
            raw: Vec::new(),
            fingerprint: GitHunkFingerprint([0; 32]),
        }],
    })
}

fn change_kind(status: u8) -> FileChangeKind {
    match status {
        b'A' => FileChangeKind::Added,
        b'D' => FileChangeKind::Deleted,
        b'R' => FileChangeKind::Renamed,
        b'C' => FileChangeKind::Copied,
        b'U' => FileChangeKind::Conflicted,
        _ => FileChangeKind::Modified,
    }
}

fn parse_diffs(raw: &str, source: DiffSource) -> Vec<GitDiff> {
    split_diff_by_file(raw)
        .into_iter()
        .map(|(path, diff)| parse_diff_envelope(path, source, diff.as_bytes()))
        .collect()
}

pub(crate) fn parse_diff_envelope(path: PathBuf, source: DiffSource, raw: &[u8]) -> GitDiff {
    let hunk_offset = raw
        .windows(3)
        .position(|window| window == b"@@ ")
        .unwrap_or(raw.len());
    let file_header = raw[..hunk_offset].to_vec();
    let hunks = parse_diff_hunks(&path, source, &file_header, &raw[hunk_offset..]);
    GitDiff {
        path,
        source,
        file_header,
        hunks,
    }
}

fn split_diff_by_file(raw: &str) -> Vec<(PathBuf, String)> {
    let mut result = Vec::new();
    let mut current_path = None;
    let mut current_diff = String::new();
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(path) = current_path.take() {
                result.push((path, std::mem::take(&mut current_diff)));
            }
            if let Some((_, path)) = rest.split_once(" b/") {
                current_path = Some(PathBuf::from(path));
            }
        }
        if current_path.is_some() {
            current_diff.push_str(line);
            current_diff.push('\n');
        }
    }
    if let Some(path) = current_path {
        result.push((path, current_diff));
    }
    result
}

fn parse_diff_hunks(
    path: &Path,
    source: DiffSource,
    file_header: &[u8],
    raw: &[u8],
) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut current: Option<(LineRange, LineRange, Vec<DiffLine>, Vec<u8>)> = None;
    let mut old_line = 0;
    let mut new_line = 0;

    for raw_line in raw.split_inclusive(|byte| *byte == b'\n') {
        let line = String::from_utf8_lossy(raw_line);
        let line = line.trim_end_matches('\n').trim_end_matches('\r');
        if line.starts_with("@@") {
            if let Some((old_range, new_range, lines, raw)) = current.take() {
                hunks.push(finalize_hunk(
                    path,
                    source,
                    file_header,
                    old_range,
                    new_range,
                    lines,
                    raw,
                ));
            }
            let Some((old_range, new_range)) = parse_hunk_header(&line) else {
                continue;
            };
            old_line = old_range.start;
            new_line = new_range.start;
            current = Some((old_range, new_range, Vec::new(), raw_line.to_vec()));
            continue;
        }
        let Some((_, _, lines, hunk_raw)) = current.as_mut() else {
            continue;
        };
        hunk_raw.extend_from_slice(raw_line);
        if line == r"\ No newline at end of file" {
            continue;
        }
        let (kind, old_number, new_number, text) = if let Some(text) = line.strip_prefix('+') {
            let number = new_line;
            new_line = new_line.saturating_add(1);
            (DiffLineKind::Added, None, Some(number), text)
        } else if let Some(text) = line.strip_prefix('-') {
            let number = old_line;
            old_line = old_line.saturating_add(1);
            (DiffLineKind::Removed, Some(number), None, text)
        } else {
            let text = line.strip_prefix(' ').unwrap_or(line);
            let old_number = old_line;
            let new_number = new_line;
            old_line = old_line.saturating_add(1);
            new_line = new_line.saturating_add(1);
            (
                DiffLineKind::Context,
                Some(old_number),
                Some(new_number),
                text,
            )
        };
        lines.push(DiffLine {
            old_line: old_number,
            new_line: new_number,
            kind,
            text: text.to_owned(),
        });
    }
    if let Some((old_range, new_range, lines, raw)) = current {
        hunks.push(finalize_hunk(
            path,
            source,
            file_header,
            old_range,
            new_range,
            lines,
            raw,
        ));
    }
    hunks
}

fn finalize_hunk(
    path: &Path,
    source: DiffSource,
    file_header: &[u8],
    old_range: LineRange,
    new_range: LineRange,
    lines: Vec<DiffLine>,
    raw: Vec<u8>,
) -> DiffHunk {
    let mut hasher = Sha256::new();
    hasher.update(match source {
        DiffSource::Staged => b"staged".as_slice(),
        DiffSource::Unstaged => b"unstaged".as_slice(),
    });
    hasher.update(path.as_os_str().as_encoded_bytes());
    hasher.update(file_header);
    hasher.update(&raw);
    DiffHunk {
        old_range,
        new_range,
        lines,
        raw,
        fingerprint: GitHunkFingerprint(hasher.finalize().into()),
    }
}

fn parse_hunk_header(header: &str) -> Option<(LineRange, LineRange)> {
    let ranges = header
        .strip_prefix("@@ ")?
        .split_once(" @@")?
        .0
        .split_whitespace()
        .collect::<Vec<_>>();
    if ranges.len() < 2 {
        return None;
    }
    Some((
        parse_line_range(ranges[0].strip_prefix('-')?)?,
        parse_line_range(ranges[1].strip_prefix('+')?)?,
    ))
}

fn parse_line_range(range: &str) -> Option<LineRange> {
    let (start, count) = range
        .split_once(',')
        .map_or((range, "1"), |(start, count)| (start, count));
    Some(LineRange {
        start: start.parse().ok()?,
        count: count.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    fn run_test_git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {:?} failed in {}: {}",
            args,
            root.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn repository_discovery_distinguishes_absence_from_failure() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            discover_git_repository(root.path()),
            GitRepositoryDiscovery::NotRepository
        );

        fs::create_dir(root.path().join(".git")).unwrap();
        assert!(matches!(
            discover_git_repository(root.path()),
            GitRepositoryDiscovery::Unavailable { .. }
        ));
    }

    #[test]
    fn initialization_creates_a_repository_at_the_exact_canonical_folder() {
        let root = tempfile::tempdir().unwrap();
        let outcome = initialize_git_repository(root.path()).unwrap();
        assert!(matches!(
            outcome,
            GitRepositoryInitializationOutcome::Initialized { .. }
        ));
        assert_eq!(outcome.root(), root.path().canonicalize().unwrap());
        assert!(root.path().join(".git").is_dir());
        assert_eq!(
            discover_git_repository(root.path()),
            GitRepositoryDiscovery::Found {
                root: root.path().canonicalize().unwrap()
            }
        );
    }

    #[test]
    fn initialization_adopts_a_parent_repository_without_nesting() {
        let root = tempfile::tempdir().unwrap();
        let child = root.path().join("nested/project");
        fs::create_dir_all(&child).unwrap();
        run_test_git(root.path(), &["init", "--quiet"]);

        let outcome = initialize_git_repository(&child).unwrap();
        assert_eq!(
            outcome,
            GitRepositoryInitializationOutcome::Existing {
                root: root.path().canonicalize().unwrap()
            }
        );
        assert!(!child.join(".git").exists());
    }

    #[test]
    fn discovery_handles_linked_worktrees_and_directory_symlinks() {
        use std::os::unix::fs::symlink;

        let parent = tempfile::tempdir().unwrap();
        let worktree = tempfile::tempdir().unwrap();
        let linked = parent.path().join("linked-worktree");
        run_test_git(parent.path(), &["init", "--quiet"]);
        run_test_git(
            parent.path(),
            &["config", "user.email", "fixture@example.com"],
        );
        run_test_git(parent.path(), &["config", "user.name", "Fixture"]);
        fs::write(parent.path().join("README.md"), "baseline\n").unwrap();
        run_test_git(parent.path(), &["add", "README.md"]);
        run_test_git(parent.path(), &["commit", "--quiet", "-m", "baseline"]);
        run_test_git(
            parent.path(),
            &[
                "worktree",
                "add",
                "--quiet",
                worktree.path().to_str().unwrap(),
                "-b",
                "fixture-worktree",
            ],
        );
        symlink(worktree.path(), &linked).unwrap();

        let expected = worktree.path().canonicalize().unwrap();
        assert_eq!(
            discover_git_repository(worktree.path()),
            GitRepositoryDiscovery::Found {
                root: expected.clone()
            }
        );
        assert_eq!(
            discover_git_repository(&linked),
            GitRepositoryDiscovery::Found { root: expected }
        );
        assert!(worktree.path().join(".git").is_file());
    }

    #[test]
    fn initialization_respects_the_native_default_branch_configuration() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("gitconfig");
        let repository = root.path().join("repository");
        fs::create_dir(&repository).unwrap();
        fs::write(&config, "[init]\n\tdefaultBranch = native-default\n").unwrap();
        let environment = vec![
            (
                OsString::from("GIT_CONFIG_GLOBAL"),
                config.as_os_str().to_os_string(),
            ),
            (OsString::from("GIT_CONFIG_NOSYSTEM"), OsString::from("1")),
        ];

        initialize_git_repository_with_environment(&repository, &environment).unwrap();
        let output = Command::new("git")
            .args(["symbolic-ref", "--short", "HEAD"])
            .current_dir(&repository)
            .envs(environment)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "native-default"
        );
    }

    #[test]
    fn unavailable_git_never_falls_back_to_initialization() {
        let root = tempfile::tempdir().unwrap();
        let empty_path = tempfile::tempdir().unwrap();
        let environment = vec![(
            OsString::from("PATH"),
            empty_path.path().as_os_str().to_os_string(),
        )];

        assert!(matches!(
            discover_git_repository_with_environment(root.path(), &environment),
            GitRepositoryDiscovery::Unavailable { .. }
        ));
        assert!(initialize_git_repository_with_environment(root.path(), &environment).is_err());
        assert!(!root.path().join(".git").exists());
    }

    #[test]
    fn repository_service_suppresses_duplicate_initialization_and_keeps_inline_errors() {
        let root = tempfile::tempdir().unwrap();
        let scope = GitRepositoryInitializationScope {
            project_id: 4,
            inspector: InspectorWorkspaceScope {
                project_id: 4,
                pane_id: crate::workspace::WorkspacePaneId(2),
                instance_id: crate::workspace::InspectorInstanceId(1),
            },
            context_generation: RootGeneration(7),
            inspected_path: root.path().to_path_buf(),
        };
        let mut service = GitRepositoryService::default();

        assert!(service.begin_initialization(scope.clone()).is_ok());
        assert!(service.begin_initialization(scope.clone()).is_err());
        assert!(service.finish_initialization(&scope, Some("failed".to_owned())));
        assert_eq!(service.initialization_error.as_deref(), Some("failed"));
        assert!(service.initialization_scope.is_none());
    }

    #[test]
    fn commit_draft_builds_subject_and_optional_body() {
        let subject_only = GitCommitDraft {
            subject: "  Keep the utility responsive  ".to_owned(),
            body: "   ".to_owned(),
        };
        assert_eq!(subject_only.message(), "Keep the utility responsive");

        let complete = GitCommitDraft {
            subject: "  Keep the utility responsive  ".to_owned(),
            body: "  Preserve the full catalog while controls stay sticky.  ".to_owned(),
        };
        assert_eq!(
            complete.message(),
            "Keep the utility responsive\n\nPreserve the full catalog while controls stay sticky."
        );
    }

    #[test]
    fn catalog_groups_toggle_independently() {
        let mut state = GitWorkspaceState::default();

        state.toggle_catalog_group(GitCatalogGroup::Changes);
        assert!(state.catalog_group_collapsed(GitCatalogGroup::Changes));
        assert!(!state.catalog_group_collapsed(GitCatalogGroup::Staged));

        state.toggle_catalog_group(GitCatalogGroup::Changes);
        assert!(!state.catalog_group_collapsed(GitCatalogGroup::Changes));
    }

    #[test]
    fn large_catalog_sections_collapse_stable_directory_groups_without_hiding_records() {
        let review = |path: String| GitFileReview {
            path: PathBuf::from(path),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut catalog = GitStatusCatalog::loading(1);
        catalog.push_batch(
            (0..140)
                .map(|index| {
                    review(format!(
                        "generated/group-{}/file-{index:03}.txt",
                        index / 35
                    ))
                })
                .collect(),
            &HashMap::new(),
        );
        let mut state = GitWorkspaceState::default();
        let collapsed = state.section_entries(
            GitCatalogGroup::Changes,
            &catalog,
            catalog.modified_indices(),
        );
        assert_eq!(
            collapsed
                .iter()
                .filter(|entry| matches!(entry, GitCatalogSectionEntry::Group { .. }))
                .count(),
            1
        );
        assert_eq!(
            collapsed
                .iter()
                .map(|entry| match entry {
                    GitCatalogSectionEntry::Group { count, .. } => *count,
                    GitCatalogSectionEntry::Record(_) => 1,
                })
                .sum::<usize>(),
            140
        );

        let first_key = collapsed
            .iter()
            .find_map(|entry| match entry {
                GitCatalogSectionEntry::Group { key, .. } => Some(key.clone()),
                GitCatalogSectionEntry::Record(_) => None,
            })
            .unwrap();
        state.toggle_path_group(first_key.clone());
        let expanded = state.section_entries(
            GitCatalogGroup::Changes,
            &catalog,
            catalog.modified_indices(),
        );
        assert!(state.path_group_expanded(&first_key));
        assert!(expanded.len() > collapsed.len());

        state.set_catalog_filter("file-139".to_owned(), &catalog);
        let searched = state.section_entries(
            GitCatalogGroup::Changes,
            &catalog,
            state.catalog_filter_modified_indices.as_slice(),
        );
        assert_eq!(searched.len(), 1);
        assert!(matches!(searched[0], GitCatalogSectionEntry::Record(_)));
    }

    #[test]
    fn catalog_ingestion_stays_bounded_through_fifty_thousand_records() {
        for total in [1_usize, 100, 101, 5_000, 20_000, 50_000] {
            let mut service = GitRepositoryService::default();
            let generation = GitCatalogGeneration(service.begin_catalog_refresh());
            service
                .apply_catalog_event(
                    GitCatalogEvent::Header {
                        generation,
                        snapshot: GitSnapshot::default(),
                    },
                    &HashSet::new(),
                )
                .unwrap();

            for start in (0..total).step_by(GIT_STATUS_STREAM_CHUNK_SIZE) {
                let end = start
                    .saturating_add(GIT_STATUS_STREAM_CHUNK_SIZE)
                    .min(total);
                let records = (start..end)
                    .map(|index| GitFileReview {
                        path: PathBuf::from(format!(
                            "generated/{:04}/leaf-{index:05}.txt",
                            index / 100
                        )),
                        staged_kind: None,
                        unstaged_kind: Some(FileChangeKind::Untracked),
                        staged_stats: GitLineStats::default(),
                        unstaged_stats: GitLineStats::default(),
                        conflicted: false,
                    })
                    .collect();
                let mut result = service
                    .apply_catalog_event(
                        GitCatalogEvent::Batch {
                            generation,
                            records,
                        },
                        &HashSet::new(),
                    )
                    .unwrap();
                // Under load the wall-clock budget can yield before the record
                // limit. Drive the same continuation the workbench schedules.
                while result.continue_ingestion {
                    let pending = service.pending_catalog_records.len();
                    result = service
                        .apply_catalog_event(GitCatalogEvent::Continue { generation }, &HashSet::new())
                        .unwrap();
                    assert!(service.pending_catalog_records.len() < pending);
                }
                assert!(
                    service
                        .catalog_ingestion_metrics
                        .last_record_budget_satisfied(),
                    "{total}-record catalog exceeded the deterministic per-update record budget: {:?}",
                    service.catalog_ingestion_metrics
                );
            }
            service
                .apply_catalog_event(GitCatalogEvent::Complete { generation }, &HashSet::new())
                .unwrap();

            assert_eq!(service.catalog.records.len(), total);
            assert_eq!(service.catalog.index_by_path.len(), total);
            assert_eq!(
                service.catalog.index_of_path(Path::new(&format!(
                    "generated/{:04}/leaf-{:05}.txt",
                    (total - 1) / 100,
                    total - 1
                ))),
                Some(total - 1)
            );
            assert!(service.snapshot.as_ref().unwrap().reviews.is_empty());
            assert!(service.snapshot.as_ref().unwrap().files.is_empty());
            assert!(
                service.catalog_ingestion_metrics.max_records <= GIT_CATALOG_RECORD_BUDGET,
                "catalog ingestion exceeded the per-update record budget: {:?}",
                service.catalog_ingestion_metrics
            );
        }
    }

    #[test]
    fn catalog_ingestion_uses_injected_work_budget_and_schedules_continuation() {
        let mut service = GitRepositoryService::default();
        service
            .pending_catalog_records
            .extend((0..10).map(|index| GitFileReview {
                path: PathBuf::from(format!("deterministic-{index}.txt")),
                staged_kind: None,
                unstaged_kind: Some(FileChangeKind::Untracked),
                staged_stats: GitLineStats::default(),
                unstaged_stats: GitLineStats::default(),
                conflicted: false,
            }));
        let mut tick = 0_u64;
        let (processed, elapsed) = service.drain_pending_catalog_records_with_clock(false, || {
            let current = Duration::from_millis(tick);
            tick = tick.saturating_add(1);
            current
        });
        assert_eq!(processed, GIT_CATALOG_WORK_DEADLINE_MS as usize);
        assert_eq!(elapsed, Duration::from_millis(GIT_CATALOG_WORK_DEADLINE_MS));
        assert_eq!(service.pending_catalog_records.len(), 7);
        assert!(service.schedule_catalog_continuation_if_needed());
        assert!(!service.schedule_catalog_continuation_if_needed());
    }

    #[test]
    fn semantic_stats_distinguish_pending_non_text_and_unavailable_states() {
        let review = GitFileReview {
            path: PathBuf::from("asset.bin"),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        assert_eq!(
            review.combined_stats_state(None),
            GitLineStatsState::Pending
        );
        assert_eq!(
            review.combined_stats_state(Some(&GitStatsState::Loaded(GitReviewStats {
                staged: GitLineStats::default(),
                unstaged: GitLineStats {
                    binary: true,
                    ..GitLineStats::default()
                },
            }))),
            GitLineStatsState::Binary
        );
        assert_eq!(
            review.combined_stats_state(Some(&GitStatsState::Loaded(GitReviewStats::default()))),
            GitLineStatsState::MetadataOnly
        );
        assert_eq!(
            review.combined_stats_state(Some(&GitStatsState::Failed("no stats".to_owned()))),
            GitLineStatsState::Unavailable
        );
    }

    fn initialize_repository() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        git_shared::run_git_checked(root.path(), &["init", "-q"]).unwrap();
        git_shared::run_git_checked(root.path(), &["config", "user.email", "test@example.com"])
            .unwrap();
        git_shared::run_git_checked(root.path(), &["config", "user.name", "Test User"]).unwrap();
        fs::write(root.path().join("tracked.txt"), "baseline\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "tracked.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Initial"]).unwrap();
        root
    }

    fn test_mutation_scope(root: &Path) -> GitMutationScope {
        let inspector = InspectorWorkspaceScope {
            project_id: 1,
            pane_id: crate::workspace::WorkspacePaneId(2),
            instance_id: crate::workspace::InspectorInstanceId(3),
        };
        GitMutationScope {
            project_id: inspector.project_id,
            inspector,
            repository_generation: RootGeneration(1),
            repository_fingerprint: snapshot_fingerprint(&load_snapshot(root).unwrap()),
        }
    }

    fn execute_test_mutation(root: &Path, mutation: GitMutation) {
        let result = execute_mutation(root, test_mutation_scope(root), mutation);
        result.result.unwrap();
    }

    fn initialize_bare_remote() -> tempfile::TempDir {
        let remote = tempfile::tempdir().unwrap();
        git_shared::run_git_checked(remote.path(), &["init", "--bare", "-q"]).unwrap();
        remote
    }

    fn add_remote(root: &Path, name: &str, remote: &Path) {
        git_shared::run_git_checked(
            root,
            &["remote", "add", name, remote.to_string_lossy().as_ref()],
        )
        .unwrap();
    }

    fn add_remote_via_config(root: &Path, name: &str, remote: &Path) {
        git_shared::run_git_checked(
            root,
            &[
                "config",
                &format!("remote.{name}.url"),
                remote.to_string_lossy().as_ref(),
            ],
        )
        .unwrap();
        git_shared::run_git_checked(
            root,
            &[
                "config",
                &format!("remote.{name}.fetch"),
                &format!("+refs/heads/*:refs/remotes/{name}/*"),
            ],
        )
        .unwrap();
    }

    #[test]
    fn remote_catalog_matches_the_longest_configured_prefix_and_skips_orphans() {
        let configured = vec!["team".to_owned(), "team/origin".to_owned()];
        let catalog = parse_remote_branch_catalog(
            "refs/remotes/team/feature/topic\tabc123\nrefs/remotes/team/origin/release/gate-c\tdef456\n",
            &configured,
        )
        .unwrap();
        assert_eq!(catalog[0].remote, "team");
        assert_eq!(catalog[0].branch, "feature/topic");
        assert_eq!(catalog[1].remote, "team/origin");
        assert_eq!(catalog[1].branch, "release/gate-c");
        let catalog = parse_remote_branch_catalog(
            "refs/remotes/unknown/main\tabc123\nrefs/remotes/team/kept\tdef456\n",
            &configured,
        )
        .unwrap();
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].remote, "team");
        assert_eq!(catalog[0].branch, "kept");
    }

    #[test]
    fn slash_containing_remote_identity_survives_fetch_pull_push_and_tracking_creation() {
        let root = initialize_repository();
        let team = initialize_bare_remote();
        let team_origin = initialize_bare_remote();
        add_remote(root.path(), "team", team.path());
        // Git 2.54+ refuses `git remote add` for a name nested under an
        // existing remote, but older configurations still hold such pairs.
        add_remote_via_config(root.path(), "team/origin", team_origin.path());
        let local = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        git_shared::run_git_checked(
            root.path(),
            &["push", "-q", "team", &format!("{local}:feature/topic")],
        )
        .unwrap();
        git_shared::run_git_checked(
            root.path(),
            &[
                "push",
                "-q",
                "team/origin",
                &format!("{local}:release/gate-c"),
            ],
        )
        .unwrap();
        git_shared::run_git_checked(root.path(), &["fetch", "-q", "--all"]).unwrap();

        let header = load_repository_header(root.path()).unwrap();
        let remote_branch = header
            .remote_branch_catalog
            .iter()
            .find(|reference| {
                reference.remote == "team/origin" && reference.branch == "release/gate-c"
            })
            .unwrap()
            .clone();
        let request = GitTrackingBranchRequest {
            remote_branch,
            local_branch: "review/gate-c".to_owned(),
            switch_after_creation: false,
        };
        let result = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(
                GitRemoteMutation::CreateTrackingBranch(request),
            )),
            GitNetworkCancellation::default(),
        );
        assert_eq!(result.result.unwrap(), GitOperationOutcome::Changed);
        assert_eq!(
            git_shared::run_git_checked(root.path(), &["config", "branch.review/gate-c.remote"])
                .unwrap()
                .trim(),
            "team/origin"
        );
        assert_eq!(
            git_shared::run_git_checked(root.path(), &["config", "branch.review/gate-c.merge"])
                .unwrap()
                .trim(),
            "refs/heads/release/gate-c"
        );

        git_shared::run_git_checked(root.path(), &["switch", "-q", "review/gate-c"]).unwrap();
        fs::write(root.path().join("slash-push.txt"), "exact remote push\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "slash-push.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Slash push"]).unwrap();
        let ahead = load_repository_header(root.path()).unwrap().tracking;
        assert_eq!(ahead.upstream.as_ref().unwrap().remote, "team/origin");
        let push = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(GitRemoteMutation::Push(
                GitPushRequest {
                    local: ahead.local.unwrap(),
                    destination: ahead.upstream.unwrap(),
                    set_upstream: false,
                },
            ))),
            GitNetworkCancellation::default(),
        );
        assert_eq!(push.result.unwrap(), GitOperationOutcome::Changed);
        assert_eq!(
            resolve_revision_oid(root.path(), "review/gate-c").unwrap(),
            resolve_revision_oid(team_origin.path(), "refs/heads/release/gate-c").unwrap()
        );

        let peer_parent = tempfile::tempdir().unwrap();
        let peer = peer_parent.path().join("peer");
        git_shared::run_git_checked(
            peer_parent.path(),
            &[
                "clone",
                "-q",
                "--branch",
                "release/gate-c",
                team_origin.path().to_string_lossy().as_ref(),
                "peer",
            ],
        )
        .unwrap();
        git_shared::run_git_checked(&peer, &["config", "user.email", "peer@example.com"]).unwrap();
        git_shared::run_git_checked(&peer, &["config", "user.name", "Peer"]).unwrap();
        fs::write(peer.join("slash-pull.txt"), "exact remote pull\n").unwrap();
        git_shared::run_git_checked(&peer, &["add", "slash-pull.txt"]).unwrap();
        git_shared::run_git_checked(&peer, &["commit", "-q", "-m", "Slash pull"]).unwrap();
        git_shared::run_git_checked(&peer, &["push", "-q"]).unwrap();

        let header = load_repository_header(root.path()).unwrap();
        let exact_remote = header.remote("team/origin").unwrap().clone();
        let fetch = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(GitRemoteMutation::Fetch(
                GitFetchRequest {
                    remote: exact_remote,
                },
            ))),
            GitNetworkCancellation::default(),
        );
        assert_eq!(fetch.result.unwrap(), GitOperationOutcome::Changed);
        let behind = load_repository_header(root.path()).unwrap().tracking;
        assert_eq!(behind.upstream.as_ref().unwrap().remote, "team/origin");
        assert_eq!(
            behind.relationship,
            GitTrackingRelationship::Behind { commits: 1 }
        );
        let pull = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(
                GitRemoteMutation::PullFastForwardOnly(GitPullRequest {
                    local: behind.local.unwrap(),
                    upstream: behind.upstream.unwrap(),
                    relationship: behind.relationship,
                }),
            )),
            GitNetworkCancellation::default(),
        );
        assert_eq!(pull.result.unwrap(), GitOperationOutcome::Changed);
        assert_eq!(
            fs::read_to_string(root.path().join("slash-pull.txt")).unwrap(),
            "exact remote pull\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn cancellable_command_drains_large_stdout_and_stderr_without_deadlock() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "i=0; while [ $i -lt 20000 ]; do printf 'stdout-%05d-xxxxxxxx\\n' $i; printf 'stderr-%05d-yyyyyyyy\\n' $i >&2; i=$((i+1)); done; printf 'FINAL-STDOUT\\n'; printf 'FINAL-DIAGNOSTIC\\n' >&2",
        ]);
        let output = run_command_cancellable(
            command,
            &GitNetworkCancellation::default(),
            Duration::from_secs(10),
        )
        .unwrap();
        assert!(output.contains("FINAL-STDOUT"));

        let mut failure = Command::new("/bin/sh");
        failure.args([
            "-c",
            "i=0; while [ $i -lt 20000 ]; do printf 'stdout-%05d-xxxxxxxx\\n' $i; printf 'stderr-%05d-yyyyyyyy\\n' $i >&2; i=$((i+1)); done; printf 'FINAL-DIAGNOSTIC\\n' >&2; exit 7",
        ]);
        let error = run_command_cancellable(
            failure,
            &GitNetworkCancellation::default(),
            Duration::from_secs(10),
        )
        .unwrap_err();
        assert!(error.contains("FINAL-DIAGNOSTIC"));
        assert!(error.len() <= GIT_DIAGNOSTIC_TAIL_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn cancellable_command_reaps_pipe_writers_on_cancel_and_timeout() {
        let cancellation = GitNetworkCancellation::default();
        let signal = cancellation.clone();
        let cancel = thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            signal.cancel();
        });
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "while :; do printf 'stdout-output\\n'; printf 'stderr-output\\n' >&2; done",
        ]);
        let started = Instant::now();
        let error =
            run_command_cancellable(command, &cancellation, Duration::from_secs(5)).unwrap_err();
        cancel.join().unwrap();
        assert!(error.contains("cancelled"));
        assert!(started.elapsed() < Duration::from_secs(2));

        let mut timeout = Command::new("/bin/sh");
        timeout.args([
            "-c",
            "while :; do printf 'stdout-output\\n'; printf 'stderr-output\\n' >&2; done",
        ]);
        let started = Instant::now();
        let error = run_command_cancellable(
            timeout,
            &GitNetworkCancellation::default(),
            Duration::from_millis(80),
        )
        .unwrap_err();
        assert!(error.contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn tracking_projection_preserves_exact_remote_and_differently_named_branch() {
        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "upstream", remote.path());
        let local = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        git_shared::run_git_checked(
            root.path(),
            &[
                "push",
                "-q",
                "--set-upstream",
                "upstream",
                &format!("{local}:trunk"),
            ],
        )
        .unwrap();

        let snapshot = load_repository_header(root.path()).unwrap();
        assert_eq!(snapshot.tracking.local.as_ref().unwrap().name, local);
        let upstream = snapshot.tracking.upstream.as_ref().unwrap();
        assert_eq!(upstream.remote, "upstream");
        assert_eq!(upstream.branch, "trunk");
        assert_eq!(
            snapshot.tracking.relationship,
            GitTrackingRelationship::InSync
        );
    }

    #[test]
    fn tracking_projection_distinguishes_detached_missing_and_untracked_states() {
        let root = initialize_repository();
        let branch = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        let no_upstream = load_repository_header(root.path()).unwrap();
        assert_eq!(
            no_upstream.tracking.relationship,
            GitTrackingRelationship::NoUpstream
        );

        let remote = initialize_bare_remote();
        add_remote(root.path(), "upstream", remote.path());
        git_shared::run_git_checked(
            root.path(),
            &["config", &format!("branch.{branch}.remote"), "upstream"],
        )
        .unwrap();
        git_shared::run_git_checked(
            root.path(),
            &[
                "config",
                &format!("branch.{branch}.merge"),
                "refs/heads/missing",
            ],
        )
        .unwrap();
        let missing = load_repository_header(root.path()).unwrap();
        assert_eq!(
            missing.tracking.relationship,
            GitTrackingRelationship::UpstreamMissing
        );

        git_shared::run_git_checked(root.path(), &["checkout", "--detach", "-q"]).unwrap();
        let detached = load_repository_header(root.path()).unwrap();
        assert_eq!(
            detached.tracking.relationship,
            GitTrackingRelationship::NoBranch
        );
    }

    #[test]
    fn tracking_actions_are_enabled_only_when_they_can_change_repository_state() {
        let local = GitLocalBranchRef {
            name: "main".to_owned(),
            oid: GitObjectId("local".to_owned()),
        };
        let upstream = GitRemoteBranchRef {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
            oid: GitObjectId("remote".to_owned()),
        };
        let projection = |relationship| GitTrackingProjection {
            local: Some(local.clone()),
            upstream: Some(upstream.clone()),
            relationship,
            ..GitTrackingProjection::default()
        };

        assert!(projection(GitTrackingRelationship::Behind { commits: 1 }).pull_enabled());
        assert!(projection(GitTrackingRelationship::Ahead { commits: 1 }).push_enabled());

        let in_sync = projection(GitTrackingRelationship::InSync);
        assert!(!in_sync.pull_enabled());
        assert!(!in_sync.push_enabled());

        let missing = projection(GitTrackingRelationship::UpstreamMissing);
        assert!(!missing.pull_enabled());
        assert!(!missing.push_enabled());

        let diverged = projection(GitTrackingRelationship::Diverged {
            ahead: 1,
            behind: 1,
        });
        assert!(!diverged.pull_enabled());
        assert!(!diverged.push_enabled());
    }

    #[test]
    fn remote_display_urls_redact_credentials_and_query_values() {
        assert_eq!(
            redact_remote_url("https://user:secret@example.com/team/repo.git?token=secret"),
            "https://example.com/team/repo.git"
        );
        assert_eq!(
            redact_remote_url("ssh://git@example.com/team/repo.git"),
            "ssh://example.com/team/repo.git"
        );
    }

    #[test]
    fn remote_catalog_keeps_multiple_remotes_and_selected_fetch_exact() {
        let root = initialize_repository();
        let upstream = initialize_bare_remote();
        let mirror = initialize_bare_remote();
        add_remote(root.path(), "upstream", upstream.path());
        add_remote(root.path(), "mirror", mirror.path());
        let branch = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        git_shared::run_git_checked(root.path(), &["push", "-q", "mirror", &branch]).unwrap();

        let snapshot = load_repository_header(root.path()).unwrap();
        assert_eq!(
            snapshot
                .remote_catalog
                .iter()
                .map(|remote| remote.name.as_str())
                .collect::<Vec<_>>(),
            vec!["mirror", "upstream"]
        );
        let selected = snapshot.remote("mirror").unwrap().clone();
        let result = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(GitRemoteMutation::Fetch(
                GitFetchRequest { remote: selected },
            ))),
            GitNetworkCancellation::default(),
        );
        assert_eq!(result.result.unwrap(), GitOperationOutcome::Changed);
        assert!(
            resolve_revision_oid(root.path(), &format!("refs/remotes/mirror/{branch}")).is_ok()
        );
        assert!(
            resolve_revision_oid(root.path(), &format!("refs/remotes/upstream/{branch}")).is_err()
        );
    }

    #[test]
    fn push_setup_creates_exact_upstream_without_assuming_origin() {
        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "review", remote.path());
        let snapshot = load_repository_header(root.path()).unwrap();
        let local = snapshot.tracking.local.clone().unwrap();
        let result = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(GitRemoteMutation::Push(
                GitPushRequest {
                    local,
                    destination: GitRemoteBranchRef {
                        remote: "review".to_owned(),
                        branch: "release/candidate".to_owned(),
                        oid: GitObjectId::default(),
                    },
                    set_upstream: true,
                },
            ))),
            GitNetworkCancellation::default(),
        );
        assert_eq!(result.result.unwrap(), GitOperationOutcome::Changed);
        let refreshed = load_repository_header(root.path()).unwrap();
        let upstream = refreshed.tracking.upstream.unwrap();
        assert_eq!(upstream.remote, "review");
        assert_eq!(upstream.branch, "release/candidate");
    }

    #[test]
    fn remote_only_branch_creates_an_exact_local_tracking_branch() {
        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "team", remote.path());
        let branch = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        git_shared::run_git_checked(
            root.path(),
            &[
                "push",
                "-q",
                "team",
                &format!("{branch}:review/remote-only"),
            ],
        )
        .unwrap();
        git_shared::run_git_checked(root.path(), &["fetch", "-q", "team"]).unwrap();
        let snapshot = load_repository_header(root.path()).unwrap();
        let remote_branch = snapshot
            .remote_branch("team/review/remote-only")
            .unwrap()
            .clone();
        let result = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(
                GitRemoteMutation::CreateTrackingBranch(GitTrackingBranchRequest {
                    remote_branch,
                    local_branch: "review/local-copy".to_owned(),
                    switch_after_creation: true,
                }),
            )),
            GitNetworkCancellation::default(),
        );
        assert_eq!(result.result.unwrap(), GitOperationOutcome::Changed);
        let refreshed = load_repository_header(root.path()).unwrap();
        assert_eq!(refreshed.branch, "review/local-copy");
        assert_eq!(
            refreshed.tracking.upstream.unwrap().short_name(),
            "team/review/remote-only"
        );
    }

    #[test]
    fn existing_tracking_branch_is_reused_and_identifies_its_owning_worktree() {
        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "team", remote.path());
        let current = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        git_shared::run_git_checked(
            root.path(),
            &["push", "-q", "team", &format!("{current}:review/existing")],
        )
        .unwrap();
        git_shared::run_git_checked(root.path(), &["fetch", "-q", "team"]).unwrap();
        git_shared::run_git_checked(
            root.path(),
            &[
                "branch",
                "--track",
                "review/existing",
                "team/review/existing",
            ],
        )
        .unwrap();
        let worktree_parent = tempfile::tempdir().unwrap();
        let worktree = worktree_parent.path().join("existing-worktree");
        git_shared::run_git_checked(
            root.path(),
            &[
                "worktree",
                "add",
                "-q",
                worktree.to_string_lossy().as_ref(),
                "review/existing",
            ],
        )
        .unwrap();

        let snapshot = load_repository_header(root.path()).unwrap();
        let remote_branch = snapshot.remote_branch("team/review/existing").unwrap();
        let tracking = snapshot.local_tracking_branch_for(remote_branch).unwrap();
        assert_eq!(tracking.local.name, "review/existing");
        assert_eq!(tracking.upstream.short_name(), "team/review/existing");
        let owner = snapshot.worktree_for_branch(&tracking.local.name).unwrap();
        assert_eq!(
            owner.path.canonicalize().unwrap(),
            worktree.canonicalize().unwrap()
        );
        assert!(!owner.current);

        let result = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(
                GitRemoteMutation::CreateTrackingBranch(GitTrackingBranchRequest {
                    remote_branch: remote_branch.clone(),
                    local_branch: tracking.local.name.clone(),
                    switch_after_creation: false,
                }),
            )),
            GitNetworkCancellation::default(),
        );
        assert_eq!(result.result.unwrap(), GitOperationOutcome::NoChange);
        assert_eq!(load_repository_header(root.path()).unwrap().branch, current);
    }

    #[test]
    fn fast_forward_pull_succeeds_and_diverged_pull_is_rejected() {
        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "upstream", remote.path());
        let branch = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        git_shared::run_git_checked(
            root.path(),
            &["push", "-q", "--set-upstream", "upstream", &branch],
        )
        .unwrap();
        let peer_parent = tempfile::tempdir().unwrap();
        let peer = peer_parent.path().join("peer");
        git_shared::run_git_checked(
            peer_parent.path(),
            &[
                "clone",
                "-q",
                remote.path().to_string_lossy().as_ref(),
                "peer",
            ],
        )
        .unwrap();
        git_shared::run_git_checked(&peer, &["config", "user.email", "peer@example.com"]).unwrap();
        git_shared::run_git_checked(&peer, &["config", "user.name", "Peer"]).unwrap();
        fs::write(peer.join("remote.txt"), "remote change\n").unwrap();
        git_shared::run_git_checked(&peer, &["add", "remote.txt"]).unwrap();
        git_shared::run_git_checked(&peer, &["commit", "-q", "-m", "Remote change"]).unwrap();
        git_shared::run_git_checked(&peer, &["push", "-q"]).unwrap();
        git_shared::run_git_checked(root.path(), &["fetch", "-q", "upstream"]).unwrap();

        let behind = load_repository_header(root.path()).unwrap().tracking;
        assert_eq!(
            behind.relationship,
            GitTrackingRelationship::Behind { commits: 1 }
        );
        let pull = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(
                GitRemoteMutation::PullFastForwardOnly(GitPullRequest {
                    local: behind.local.unwrap(),
                    upstream: behind.upstream.unwrap(),
                    relationship: behind.relationship,
                }),
            )),
            GitNetworkCancellation::default(),
        );
        assert_eq!(pull.result.unwrap(), GitOperationOutcome::Changed);
        assert_eq!(
            fs::read_to_string(root.path().join("remote.txt")).unwrap(),
            "remote change\n"
        );

        fs::write(root.path().join("local.txt"), "local change\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "local.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Local change"]).unwrap();
        fs::write(peer.join("remote-2.txt"), "another remote change\n").unwrap();
        git_shared::run_git_checked(&peer, &["add", "remote-2.txt"]).unwrap();
        git_shared::run_git_checked(&peer, &["commit", "-q", "-m", "Remote change 2"]).unwrap();
        git_shared::run_git_checked(&peer, &["push", "-q"]).unwrap();
        git_shared::run_git_checked(root.path(), &["fetch", "-q", "upstream"]).unwrap();
        let diverged = load_repository_header(root.path()).unwrap().tracking;
        assert_eq!(
            diverged.relationship,
            GitTrackingRelationship::Diverged {
                ahead: 1,
                behind: 1,
            }
        );
        let rejected = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(
                GitRemoteMutation::PullFastForwardOnly(GitPullRequest {
                    local: diverged.local.unwrap(),
                    upstream: diverged.upstream.unwrap(),
                    relationship: diverged.relationship,
                }),
            )),
            GitNetworkCancellation::default(),
        );
        assert_eq!(
            rejected.result.unwrap_err().kind,
            GitBackendErrorKind::Diverged
        );
    }

    #[test]
    fn cancelled_remote_operation_and_authentication_failures_are_semantic() {
        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "upstream", remote.path());
        let selected = load_repository_header(root.path())
            .unwrap()
            .remote("upstream")
            .unwrap()
            .clone();
        let cancellation = GitNetworkCancellation::default();
        cancellation.cancel();
        let cancelled = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(GitRemoteMutation::Fetch(
                GitFetchRequest { remote: selected },
            ))),
            cancellation,
        );
        assert_eq!(
            cancelled.result.unwrap_err().kind,
            GitBackendErrorKind::Cancelled
        );

        let authentication = GitBackendError::command(
            GitOperationKind::Fetch,
            "fatal: Authentication failed for selected remote".to_owned(),
        );
        assert_eq!(authentication.kind, GitBackendErrorKind::Authentication);
        assert!(authentication.user_message().contains("credential helper"));
    }

    #[test]
    fn unavailable_remote_is_semantic_and_preserves_the_repository_projection() {
        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "unavailable", remote.path());
        let before = load_repository_header(root.path()).unwrap();
        let selected = before.remote("unavailable").unwrap().clone();
        drop(remote);

        let unavailable = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(GitRemoteMutation::Fetch(
                GitFetchRequest { remote: selected },
            ))),
            GitNetworkCancellation::default(),
        );
        let error = unavailable.result.unwrap_err();
        assert_eq!(error.kind, GitBackendErrorKind::UnavailableRemote);
        assert!(error.user_message().contains("remote is unavailable"));

        let after = load_repository_header(root.path()).unwrap();
        assert_eq!(after.branch, before.branch);
        assert_eq!(after.tracking, before.tracking);
        assert_eq!(after.remote_catalog, before.remote_catalog);
    }

    #[test]
    fn running_push_can_be_cancelled_without_publishing_the_ref() {
        use std::os::unix::fs::PermissionsExt;

        let root = initialize_repository();
        let remote = initialize_bare_remote();
        add_remote(root.path(), "slow", remote.path());
        let hook = remote.path().join("hooks/pre-receive");
        fs::write(&hook, "#!/bin/sh\nsleep 5\nexit 0\n").unwrap();
        let mut permissions = fs::metadata(&hook).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&hook, permissions).unwrap();
        let snapshot = load_repository_header(root.path()).unwrap();
        let local = snapshot.tracking.local.unwrap();
        let cancellation = GitNetworkCancellation::default();
        let cancellation_signal = cancellation.clone();
        let cancel_thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            cancellation_signal.cancel();
        });
        let started = Instant::now();
        let result = execute_mutation_cancellable(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Remote(GitRemoteMutation::Push(
                GitPushRequest {
                    local,
                    destination: GitRemoteBranchRef {
                        remote: "slow".to_owned(),
                        branch: "cancelled".to_owned(),
                        oid: GitObjectId::default(),
                    },
                    set_upstream: false,
                },
            ))),
            cancellation,
        );
        cancel_thread.join().unwrap();
        assert_eq!(
            result.result.unwrap_err().kind,
            GitBackendErrorKind::Cancelled
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(
            resolve_revision_oid(remote.path(), "refs/heads/cancelled").is_err(),
            "a cancelled push must not publish the destination ref"
        );
    }

    #[test]
    fn branch_catalog_filters_all_matches_and_keeps_selected_context_visible() {
        let local = (0..20_000)
            .map(|index| format!("review/branch-{index:05}"))
            .collect::<Vec<_>>();
        let remote = (0..20_000)
            .map(|index| format!("origin/archive-{index:05}"))
            .collect::<Vec<_>>();
        let pinned = HashSet::from([
            "review/branch-00000".to_owned(),
            "review/branch-00001".to_owned(),
        ]);

        let collapsed = filter_branch_catalog(
            local.clone(),
            remote.clone(),
            String::new(),
            false,
            true,
            pinned.clone(),
            true,
        );
        assert_eq!(collapsed.len(), local.len() - pinned.len() + 2);
        assert_eq!(
            collapsed
                .iter()
                .filter(|branch| branch.section.is_some())
                .count(),
            2
        );
        assert!(
            collapsed
                .iter()
                .filter(|branch| branch.section.is_none())
                .all(|branch| !pinned.contains(&branch.name))
        );

        let searched = filter_branch_catalog(
            local.clone(),
            remote.clone(),
            "branch-00000".to_owned(),
            false,
            true,
            pinned.clone(),
            true,
        );
        assert_eq!(searched.len(), 2);
        assert!(
            searched
                .iter()
                .any(|branch| { branch.name == "review/branch-00000" && !branch.remote })
        );
        assert!(
            searched
                .iter()
                .any(|branch| { branch.name == "review/branch-00001" && !branch.remote })
        );

        let searched_remote = filter_branch_catalog(
            local,
            remote,
            "archive-19999".to_owned(),
            false,
            true,
            pinned.clone(),
            true,
        );
        assert_eq!(searched_remote.len(), 3);
        assert!(
            searched_remote
                .iter()
                .any(|branch| { branch.name == "origin/archive-19999" && branch.remote })
        );
        assert_eq!(
            searched_remote
                .iter()
                .filter(|branch| pinned.contains(&branch.name))
                .count(),
            2
        );
    }

    #[test]
    fn local_branch_mutations_preserve_safe_git_semantics() {
        let root = initialize_repository();
        let baseline_branch =
            git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
                .unwrap()
                .trim()
                .to_owned();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Create {
                name: "review/local".to_owned(),
                start_point: Some("HEAD".to_owned()),
                switch_after_creation: true,
            })),
        );
        assert_eq!(
            git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
                .unwrap()
                .trim(),
            "review/local"
        );

        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Rename {
                current_name: "review/local".to_owned(),
                new_name: "review/renamed".to_owned(),
            })),
        );
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Switch {
                name: baseline_branch,
            })),
        );
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(
                GitBranchMutation::DeleteMerged {
                    name: "review/renamed".to_owned(),
                },
            )),
        );
        assert!(
            !git_shared::run_git_checked(root.path(), &["branch", "--list", "review/renamed"])
                .unwrap()
                .contains("review/renamed")
        );
    }

    #[test]
    fn merge_preview_and_conflict_lifecycle_follow_repository_state() {
        let root = initialize_repository();
        let main_branch = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Create {
                name: "review/conflict".to_owned(),
                start_point: Some("HEAD".to_owned()),
                switch_after_creation: true,
            })),
        );
        fs::write(root.path().join("tracked.txt"), "branch version\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "tracked.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Branch version"])
            .unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Switch {
                name: main_branch.clone(),
            })),
        );

        let fast_forward =
            load_merge_preview(root.path(), &main_branch, "review/conflict").unwrap();
        assert_eq!(fast_forward.kind, GitMergeKind::FastForward);
        assert_eq!(fast_forward.current_only, 0);
        assert_eq!(fast_forward.source_only, 1);

        fs::write(root.path().join("tracked.txt"), "main version\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "tracked.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Main version"]).unwrap();
        let merge_commit =
            load_merge_preview(root.path(), &main_branch, "review/conflict").unwrap();
        assert_eq!(merge_commit.kind, GitMergeKind::MergeCommit);

        let fingerprint = snapshot_fingerprint(&load_snapshot(root.path()).unwrap());
        let conflicted = execute_mutation(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Merge(
                GitMergeRequest {
                    root: root.path().to_path_buf(),
                    source: GitRevisionRef {
                        revision: "review/conflict".to_owned(),
                        label: "review/conflict".to_owned(),
                        oid: merge_commit.source_oid.clone(),
                        worktree: None,
                    },
                    target: GitBranchRef {
                        name: main_branch.clone(),
                        oid: merge_commit.target_oid.clone(),
                    },
                    repository_fingerprint: fingerprint,
                    cleanup: GitMergeCleanup::KeepSource,
                },
            ))),
        );
        let GitOperationOutcome::MergeConflicted(state) = conflicted.result.unwrap() else {
            panic!("the conflicting merge must return a typed conflict outcome");
        };
        assert_eq!(state.source, "review/conflict");
        assert_eq!(state.target, main_branch);
        assert_eq!(state.conflicts, vec![PathBuf::from("tracked.txt")]);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(
            state.entries[0].target_text.as_deref(),
            Some("main version\n")
        );
        assert_eq!(
            state.entries[0].incoming_text.as_deref(),
            Some("branch version\n")
        );
        let snapshot = load_snapshot(root.path()).unwrap();
        assert!(snapshot.merge_in_progress);
        assert!(snapshot.has_conflicts());

        let premature_continue = execute_mutation(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Branch(
                GitBranchMutation::ContinueMerge,
            )),
        );
        assert!(
            premature_continue
                .result
                .unwrap_err()
                .user_message()
                .contains("Every conflicted file must be resolved")
        );

        execute_test_mutation(
            root.path(),
            GitMutation::Conflict(GitConflictMutation::Keep {
                path: PathBuf::from("tracked.txt"),
                side: GitConflictSide::Target,
            }),
        );
        assert!(
            git_shared::run_git_checked(root.path(), &["ls-files", "-u", "--", "tracked.txt"])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            fs::read_to_string(root.path().join("tracked.txt")).unwrap(),
            "main version\n"
        );

        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(
                GitBranchMutation::ContinueMerge,
            )),
        );
        let snapshot = load_snapshot(root.path()).unwrap();
        assert!(!snapshot.merge_in_progress);
        assert!(!snapshot.has_conflicts());
        assert_eq!(
            fs::read_to_string(root.path().join("tracked.txt")).unwrap(),
            "main version\n"
        );
    }

    #[test]
    fn binary_merge_conflicts_are_reported_without_text_sides() {
        let root = initialize_repository();
        let main_branch = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        fs::write(root.path().join("binary.bin"), [0, 1, 2, 3]).unwrap();
        git_shared::run_git_checked(root.path(), &["add", "binary.bin"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Binary baseline"])
            .unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Create {
                name: "review/binary-conflict".to_owned(),
                start_point: Some("HEAD".to_owned()),
                switch_after_creation: true,
            })),
        );
        fs::write(root.path().join("binary.bin"), [0, 4, 5, 6]).unwrap();
        git_shared::run_git_checked(root.path(), &["add", "binary.bin"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Binary incoming"])
            .unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Switch {
                name: main_branch.clone(),
            })),
        );
        fs::write(root.path().join("binary.bin"), [0, 7, 8, 9]).unwrap();
        git_shared::run_git_checked(root.path(), &["add", "binary.bin"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Binary target"]).unwrap();

        let preview =
            load_merge_preview(root.path(), &main_branch, "review/binary-conflict").unwrap();
        let conflicted = execute_mutation(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Merge(
                GitMergeRequest {
                    root: root.path().to_path_buf(),
                    source: GitRevisionRef {
                        revision: "review/binary-conflict".to_owned(),
                        label: "review/binary-conflict".to_owned(),
                        oid: preview.source_oid,
                        worktree: None,
                    },
                    target: GitBranchRef {
                        name: main_branch,
                        oid: preview.target_oid,
                    },
                    repository_fingerprint: snapshot_fingerprint(
                        &load_snapshot(root.path()).unwrap(),
                    ),
                    cleanup: GitMergeCleanup::KeepSource,
                },
            ))),
        );
        let GitOperationOutcome::MergeConflicted(state) = conflicted.result.unwrap() else {
            panic!("the binary merge must return a typed conflict outcome");
        };
        assert_eq!(state.entries.len(), 1);
        assert!(state.entries[0].binary);
        assert!(state.entries[0].target_text.is_none());
        assert!(state.entries[0].incoming_text.is_none());
    }

    #[test]
    fn linked_worktree_removal_rejects_dirty_and_active_worktrees() {
        let root = initialize_repository();
        let linked_parent = tempfile::tempdir().unwrap();
        let linked = linked_parent.path().join("linked");
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Worktree(
                GitWorktreeMutation::Create {
                    path: linked.clone(),
                    branch: GitWorktreeBranch::New {
                        name: "review/worktree".to_owned(),
                        start_point: Some("HEAD".to_owned()),
                    },
                },
            )),
        );
        fs::write(linked.join("dirty.txt"), "untracked\n").unwrap();
        let dirty = execute_mutation(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Worktree(
                GitWorktreeMutation::RemoveClean {
                    path: linked.clone(),
                },
            )),
        );
        assert!(
            dirty
                .result
                .unwrap_err()
                .user_message()
                .contains("not clean")
        );
        fs::remove_file(linked.join("dirty.txt")).unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Worktree(
                GitWorktreeMutation::RemoveClean {
                    path: linked.clone(),
                },
            )),
        );
        assert!(!linked.exists());

        let active = execute_mutation(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Worktree(
                GitWorktreeMutation::RemoveClean {
                    path: root.path().to_path_buf(),
                },
            )),
        );
        assert!(
            active
                .result
                .unwrap_err()
                .diagnostic
                .unwrap_or_default()
                .contains("cannot remove itself")
        );
    }

    #[test]
    fn detached_worktree_head_merges_as_an_exact_revision_source() {
        let root = initialize_repository();
        let linked_parent = tempfile::tempdir().unwrap();
        let linked = linked_parent.path().join("detached");
        git_shared::run_git_checked(
            root.path(),
            &[
                "worktree",
                "add",
                "--detach",
                linked.to_string_lossy().as_ref(),
                "HEAD",
            ],
        )
        .unwrap();
        fs::write(linked.join("detached.txt"), "detached review\n").unwrap();
        git_shared::run_git_checked(&linked, &["add", "detached.txt"]).unwrap();
        git_shared::run_git_checked(&linked, &["commit", "-q", "-m", "Detached review"]).unwrap();
        let source_oid = resolve_revision_oid(&linked, "HEAD").unwrap();
        let target = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        let preview = load_merge_preview(root.path(), &target, &source_oid).unwrap();
        let outcome = execute_mutation(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Merge(
                GitMergeRequest {
                    root: root.path().to_path_buf(),
                    source: GitRevisionRef {
                        revision: source_oid.clone(),
                        label: format!("Detached {}", &source_oid[..8]),
                        oid: preview.source_oid,
                        worktree: Some(linked.clone()),
                    },
                    target: GitBranchRef {
                        name: target,
                        oid: preview.target_oid,
                    },
                    repository_fingerprint: snapshot_fingerprint(
                        &load_snapshot(root.path()).unwrap(),
                    ),
                    cleanup: GitMergeCleanup::RemoveSourceWorktree,
                },
            ))),
        );
        assert_eq!(outcome.result.unwrap(), GitOperationOutcome::Changed);
        assert_eq!(
            fs::read_to_string(root.path().join("detached.txt")).unwrap(),
            "detached review\n"
        );
        assert!(!linked.exists());
    }

    #[test]
    fn successful_merge_can_safely_delete_its_named_source_branch() {
        let root = initialize_repository();
        let target = git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
            .unwrap()
            .trim()
            .to_owned();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Create {
                name: "review/cleanup".to_owned(),
                start_point: Some("HEAD".to_owned()),
                switch_after_creation: true,
            })),
        );
        fs::write(root.path().join("cleanup.txt"), "merged and cleaned up\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "cleanup.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Cleanup source"])
            .unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Switch {
                name: target.clone(),
            })),
        );
        let preview = load_merge_preview(root.path(), &target, "review/cleanup").unwrap();
        let outcome = execute_mutation(
            root.path(),
            test_mutation_scope(root.path()),
            GitMutation::Repository(GitRepositoryMutation::Branch(GitBranchMutation::Merge(
                GitMergeRequest {
                    root: root.path().to_path_buf(),
                    source: GitRevisionRef {
                        revision: "review/cleanup".to_owned(),
                        label: "review/cleanup".to_owned(),
                        oid: preview.source_oid,
                        worktree: None,
                    },
                    target: GitBranchRef {
                        name: target,
                        oid: preview.target_oid,
                    },
                    repository_fingerprint: snapshot_fingerprint(
                        &load_snapshot(root.path()).unwrap(),
                    ),
                    cleanup: GitMergeCleanup::DeleteSourceBranch,
                },
            ))),
        );
        assert_eq!(outcome.result.unwrap(), GitOperationOutcome::Changed);
        assert!(
            git_shared::run_git_checked(root.path(), &["branch", "--list", "review/cleanup"])
                .unwrap()
                .trim()
                .is_empty()
        );
    }

    #[test]
    fn resolved_conflict_is_removed_from_live_merge_recovery_state_immediately() {
        let path = PathBuf::from("conflict.txt");
        let mut service = GitRepositoryService {
            merge_state: Some(GitMergeState {
                source: "review/conflict".to_owned(),
                target: "main".to_owned(),
                conflicts: vec![path.clone()],
                entries: vec![GitConflictEntry {
                    path: path.clone(),
                    target_text: Some("target\n".to_owned()),
                    incoming_text: Some("incoming\n".to_owned()),
                    binary: false,
                }],
            }),
            ..GitRepositoryService::default()
        };

        service.mark_merge_path_resolved(&path);

        let merge_state = service.merge_state.as_ref().unwrap();
        assert!(merge_state.conflicts.is_empty());
        assert!(merge_state.entries.is_empty());
    }

    #[test]
    fn parses_staged_unstaged_and_untracked_statuses() {
        let raw = concat!(
            "1 M. N... 100644 100644 100644 abc def src/main.rs\0",
            "1 .D N... 100644 100644 000000 abc def old.rs\0",
            "2 R. N... 100644 100644 100644 abc def R100 src/new.rs\0",
            "src/old.rs\0",
            "? scratch.txt\0",
        );
        let statuses = parse_git_status(raw);
        assert_eq!(statuses.len(), 4);
        assert!(statuses[0].staged);
        assert_eq!(statuses[1].kind, FileChangeKind::Deleted);
        assert_eq!(statuses[2].path, PathBuf::from("src/new.rs"));
        assert_eq!(statuses[3].kind, FileChangeKind::Untracked);
    }

    #[test]
    fn porcelain_submodule_records_receive_semantic_submodule_state() {
        let statuses =
            parse_git_status("1 .M S.M. 160000 160000 160000 abc def vendor/dependency\0");
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].kind, FileChangeKind::Submodule);
    }

    #[test]
    fn nul_status_paths_preserve_spaces_unicode_and_newlines() {
        let raw = concat!(
            "? notes/space name.md\0",
            "? notes/日本語.md\0",
            "? notes/line\nbreak.md\0",
            "2 R. N... 100644 100644 100644 abc def R100 src/new name.rs\0",
            "src/old name.rs\0",
        );

        let statuses = parse_git_status(raw);

        assert_eq!(
            statuses
                .iter()
                .map(|status| status.path.clone())
                .collect::<Vec<_>>(),
            vec![
                PathBuf::from("notes/space name.md"),
                PathBuf::from("notes/日本語.md"),
                PathBuf::from("notes/line\nbreak.md"),
                PathBuf::from("src/new name.rs"),
            ],
        );
    }

    #[test]
    fn collapsed_untracked_directory_summaries_are_not_file_statuses() {
        let raw = concat!(
            "? .agents/\0",
            "? .agents/hooks/on-save.sh\0",
            "? .claude/\0",
            "? .claude/settings.json\0",
        );

        let statuses = parse_git_status(raw);

        assert_eq!(
            statuses
                .iter()
                .map(|status| status.path.clone())
                .collect::<Vec<_>>(),
            vec![
                PathBuf::from(".agents/hooks/on-save.sh"),
                PathBuf::from(".claude/settings.json"),
            ],
        );
    }

    #[test]
    fn snapshot_expands_nested_untracked_directories_to_leaf_entries() {
        let root = tempfile::tempdir().unwrap();
        git_shared::run_git_checked(root.path(), &["init", "-q"]).unwrap();
        git_shared::run_git_checked(root.path(), &["config", "user.email", "test@example.com"])
            .unwrap();
        git_shared::run_git_checked(root.path(), &["config", "user.name", "Test User"]).unwrap();
        fs::write(root.path().join(".gitignore"), "ignored/\n").unwrap();
        fs::write(root.path().join("tracked.txt"), "baseline\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "-A"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Initial"]).unwrap();

        fs::create_dir_all(root.path().join(".agents/hooks")).unwrap();
        fs::create_dir_all(root.path().join(".claude")).unwrap();
        fs::create_dir_all(root.path().join("space dir")).unwrap();
        fs::create_dir_all(root.path().join("ignored/nested")).unwrap();
        fs::write(root.path().join(".agents/hooks/on-save.sh"), "exit 0\n").unwrap();
        fs::write(root.path().join(".claude/settings.json"), "{}\n").unwrap();
        fs::write(root.path().join("space dir/日本語.md"), "# leaf\n").unwrap();
        fs::write(root.path().join("ignored/nested/hidden.txt"), "ignored\n").unwrap();

        let snapshot = load_snapshot(root.path()).unwrap();
        let paths = snapshot
            .files
            .iter()
            .map(|status| status.path.clone())
            .collect::<Vec<_>>();

        assert_eq!(
            paths,
            vec![
                PathBuf::from(".agents/hooks/on-save.sh"),
                PathBuf::from(".claude/settings.json"),
                PathBuf::from("space dir/日本語.md"),
            ],
        );
        assert!(
            snapshot
                .reviews
                .iter()
                .all(|review| root.path().join(&review.path).is_file())
        );
        assert!(!paths.iter().any(|path| path.starts_with("ignored")));
    }

    #[test]
    fn compatibility_snapshot_keeps_every_large_untracked_leaf() {
        let root = initialize_repository();

        for index in 0..125 {
            let directory = root.path().join(format!("generated/{:03}", index / 25));
            fs::create_dir_all(&directory).unwrap();
            fs::write(
                directory.join(format!("leaf-{index:04}.txt")),
                format!("leaf {index}\n"),
            )
            .unwrap();
        }

        let snapshot = load_snapshot(root.path()).unwrap();
        assert_eq!(snapshot.files.len(), 125);
        assert_eq!(snapshot.reviews.len(), 125);
        assert!(!snapshot.status_truncated);
        assert!(snapshot.files.iter().all(|file| {
            !file.path.to_string_lossy().ends_with('/') && root.path().join(&file.path).is_file()
        }));
    }

    #[test]
    #[ignore = "explicit large-repository performance probe"]
    fn snapshot_large_repository_performance_probe() {
        let root = initialize_repository();

        for index in 0..20_000 {
            let directory = root.path().join(format!("generated/{:04}", index / 100));
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join(format!("leaf-{index:05}.txt")), b"leaf\n").unwrap();
        }

        let started = std::time::Instant::now();
        let snapshot = load_snapshot(root.path()).unwrap();
        eprintln!("large Git snapshot loaded in {:?}", started.elapsed());
        assert_eq!(snapshot.reviews.len(), 20_000);
        assert!(!snapshot.status_truncated);
    }

    #[test]
    #[ignore = "explicit 20,000-change progressive catalog proof"]
    fn progressive_catalog_discovers_every_large_repository_leaf() {
        let root = initialize_repository();

        for index in 0..20_000 {
            let directory = root.path().join(format!("generated/{:04}", index / 100));
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join(format!("leaf-{index:05}.txt")), b"leaf\n").unwrap();
        }

        let started = std::time::Instant::now();
        let events = futures::executor::block_on(async {
            progressive_catalog_stream(
                root.path().to_path_buf(),
                1,
                GitCatalogCancellation::default(),
            )
            .collect::<Vec<_>>()
            .await
        });
        let mut service = GitRepositoryService::default();
        assert_eq!(service.begin_catalog_refresh(), 1);
        for event in events {
            service
                .apply_catalog_event(event, &HashSet::new())
                .expect("the active generation must accept every batch");
        }
        eprintln!("progressive Git catalog loaded in {:?}", started.elapsed());
        assert_eq!(service.catalog.records.len(), 20_000);
        assert_eq!(
            service.catalog.phase,
            GitCatalogPhase::Complete { total: 20_000 }
        );
        assert!(service.snapshot.as_ref().unwrap().reviews.is_empty());
        assert!(service.snapshot.as_ref().unwrap().files.is_empty());
        assert!(service.catalog.records.iter().all(|review| {
            root.path().join(&review.path).is_file()
                && !review.path.to_string_lossy().ends_with('/')
        }));
    }

    #[test]
    fn progressive_catalog_publishes_first_batch_before_completion() {
        let root = initialize_repository();
        for index in 0..250 {
            let directory = root.path().join(format!("generated/{:03}", index / 25));
            fs::create_dir_all(&directory).unwrap();
            fs::write(
                directory.join(format!("leaf-{index:04}.txt")),
                format!("leaf {index}\n"),
            )
            .unwrap();
        }

        let events = futures::executor::block_on(async {
            progressive_catalog_stream(
                root.path().to_path_buf(),
                9,
                GitCatalogCancellation::default(),
            )
            .collect::<Vec<_>>()
            .await
        });

        assert!(matches!(
            events.first(),
            Some(GitCatalogEvent::Header {
                generation: GitCatalogGeneration(9),
                ..
            })
        ));
        let first_batch = events
            .iter()
            .position(|event| matches!(event, GitCatalogEvent::Batch { .. }))
            .unwrap();
        let completion = events
            .iter()
            .position(|event| matches!(event, GitCatalogEvent::Complete { .. }))
            .unwrap();
        assert!(first_batch < completion);
        assert!(matches!(
            &events[first_batch],
            GitCatalogEvent::Batch { records, .. }
                if records.len() == GIT_STATUS_BATCH_SIZE
        ));
        assert!(events.iter().skip(first_batch + 1).all(|event| {
            !matches!(
                event,
                GitCatalogEvent::Batch { records, .. }
                    if records.len() > GIT_STATUS_STREAM_CHUNK_SIZE
            )
        }));
        assert_eq!(
            events
                .iter()
                .filter_map(|event| match event {
                    GitCatalogEvent::Batch { records, .. } => Some(records.len()),
                    _ => None,
                })
                .sum::<usize>(),
            250
        );
    }

    #[test]
    fn catalog_batches_never_duplicate_records_into_the_snapshot() {
        let review = |index| GitFileReview {
            path: PathBuf::from(format!("generated/leaf-{index:05}.txt")),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Untracked),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut service = GitRepositoryService::default();
        let generation = service.begin_catalog_refresh();
        service
            .apply_catalog_event(
                GitCatalogEvent::Header {
                    generation: GitCatalogGeneration(generation),
                    snapshot: GitSnapshot::default(),
                },
                &HashSet::new(),
            )
            .unwrap();
        service
            .apply_catalog_event(
                GitCatalogEvent::Batch {
                    generation: GitCatalogGeneration(generation),
                    records: (0..100).map(review).collect(),
                },
                &HashSet::new(),
            )
            .unwrap();
        assert!(service.snapshot.as_ref().unwrap().reviews.is_empty());

        service
            .apply_catalog_event(
                GitCatalogEvent::Batch {
                    generation: GitCatalogGeneration(generation),
                    records: (100..200).map(review).collect(),
                },
                &HashSet::new(),
            )
            .unwrap();
        assert_eq!(service.catalog.records.len(), 200);
        assert!(service.snapshot.as_ref().unwrap().reviews.is_empty());

        service
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(generation),
                },
                &HashSet::new(),
            )
            .unwrap();
        assert!(service.snapshot.as_ref().unwrap().reviews.is_empty());
        assert!(service.snapshot.as_ref().unwrap().files.is_empty());
    }

    #[test]
    fn catalog_filter_indexes_only_newly_discovered_records() {
        let review = |path: &str| GitFileReview {
            path: PathBuf::from(path),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut catalog = GitStatusCatalog::loading(7);
        catalog.push_batch(
            vec![review("src/git.rs"), review("docs/notes.md")],
            &HashMap::new(),
        );
        let mut state = GitWorkspaceState::default();
        state.set_catalog_filter("git".to_owned(), &catalog);
        assert_eq!(state.catalog_filter_indices, vec![0]);

        catalog.push_batch(
            vec![review("tests/git_catalog.rs"), review("src/main.rs")],
            &HashMap::new(),
        );
        state.sync_catalog_filter(&catalog);
        assert_eq!(state.catalog_filter_indices, vec![0, 2]);
        assert_eq!(state.catalog_filter_record_count, 4);
    }

    #[test]
    fn superseding_catalog_refresh_cancels_previous_worker() {
        let mut service = GitRepositoryService::default();
        assert_eq!(service.begin_catalog_refresh(), 1);
        let first = service.catalog_cancellation();
        assert!(!first.is_cancelled());

        assert_eq!(service.begin_catalog_refresh(), 2);
        let second = service.catalog_cancellation();
        assert!(first.is_cancelled());
        assert!(!second.is_cancelled());
    }

    #[test]
    fn progressive_catalog_keeps_last_good_snapshot_until_shadow_completes() {
        let mut service = GitRepositoryService::default();
        let first = service.begin_catalog_refresh();
        let original = GitFileReview {
            path: PathBuf::from("original.txt"),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats {
                added: 3,
                removed: 1,
                binary: false,
            },
            conflicted: false,
        };
        service
            .apply_catalog_event(
                GitCatalogEvent::Header {
                    generation: GitCatalogGeneration(first),
                    snapshot: GitSnapshot::default(),
                },
                &HashSet::new(),
            )
            .unwrap();
        service
            .apply_catalog_event(
                GitCatalogEvent::Batch {
                    generation: GitCatalogGeneration(first),
                    records: vec![original.clone()],
                },
                &HashSet::new(),
            )
            .unwrap();
        service
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(first),
                },
                &HashSet::new(),
            )
            .unwrap();

        let second = service.begin_catalog_refresh();
        service
            .apply_catalog_event(
                GitCatalogEvent::Batch {
                    generation: GitCatalogGeneration(second),
                    records: vec![GitFileReview {
                        path: PathBuf::from("replacement.txt"),
                        ..original.clone()
                    }],
                },
                &HashSet::new(),
            )
            .unwrap();
        assert_eq!(
            service.catalog.records[0].path,
            PathBuf::from("original.txt")
        );
        assert!(
            service
                .apply_catalog_event(
                    GitCatalogEvent::Complete {
                        generation: GitCatalogGeneration(first),
                    },
                    &HashSet::new(),
                )
                .is_none()
        );
        service
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(second),
                },
                &HashSet::new(),
            )
            .unwrap();
        assert_eq!(
            service.catalog.records[0].path,
            PathBuf::from("replacement.txt")
        );
    }

    #[test]
    fn refreshing_a_clean_repository_uses_a_shadow_catalog() {
        let mut service = GitRepositoryService::default();
        let first = service.begin_catalog_refresh();
        service
            .apply_catalog_event(
                GitCatalogEvent::Header {
                    generation: GitCatalogGeneration(first),
                    snapshot: GitSnapshot::default(),
                },
                &HashSet::new(),
            )
            .unwrap();
        service
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(first),
                },
                &HashSet::new(),
            )
            .unwrap();
        assert!(service.snapshot.is_some());
        assert!(service.catalog.records.is_empty());

        let second = service.begin_catalog_refresh();
        assert_eq!(
            service.catalog.phase,
            GitCatalogPhase::Complete { total: 0 }
        );
        assert!(service.shadow_catalog.is_some());
        assert_eq!(
            service.shadow_catalog.as_ref().unwrap().generation,
            GitCatalogGeneration(second)
        );
    }

    #[test]
    fn identical_shadow_refresh_skips_catalog_swap_and_repaint() {
        let review = GitFileReview {
            path: PathBuf::from("stable.txt"),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut service = GitRepositoryService::default();
        let first = service.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(first),
                snapshot: GitSnapshot {
                    branch: "main".to_owned(),
                    ..GitSnapshot::default()
                },
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(first),
                records: vec![review.clone()],
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(first),
            },
        ] {
            service.apply_catalog_event(event, &HashSet::new()).unwrap();
        }

        let second = service.begin_catalog_refresh();
        service
            .apply_catalog_event(
                GitCatalogEvent::Header {
                    generation: GitCatalogGeneration(second),
                    snapshot: GitSnapshot {
                        branch: "main".to_owned(),
                        ..GitSnapshot::default()
                    },
                },
                &HashSet::new(),
            )
            .unwrap();
        service
            .apply_catalog_event(
                GitCatalogEvent::Batch {
                    generation: GitCatalogGeneration(second),
                    records: vec![review],
                },
                &HashSet::new(),
            )
            .unwrap();
        let completion = service
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(second),
                },
                &HashSet::new(),
            )
            .unwrap();
        assert!(!completion.visible_changed);
        assert!(completion.completed);
    }

    #[test]
    fn enrichment_jobs_respect_concurrency_limits() {
        let mut service = GitRepositoryService::default();
        service.queue_stats((0..12).map(|index| PathBuf::from(format!("file-{index}.txt"))));
        let stats = service.take_stat_jobs();
        assert_eq!(stats.len(), MAX_GIT_STAT_JOBS);
        assert!(service.take_stat_jobs().is_empty());
        service.finish_stat_job(stats[0].clone(), Ok(GitReviewStats::default()));
        assert_eq!(service.take_stat_jobs().len(), 1);

        service.queue_patches((0..8).map(|index| {
            GitPatchKey::new(
                PathBuf::from(format!("file-{index}.txt")),
                DiffSource::Unstaged,
            )
        }));
        let patches = service.take_patch_jobs();
        assert_eq!(patches.len(), MAX_GIT_PATCH_JOBS);
        assert!(service.take_patch_jobs().is_empty());
        service.finish_patch_job(&patches[0]);
        assert_eq!(service.take_patch_jobs().len(), 1);
    }

    #[test]
    fn enrichment_caches_are_bounded_without_evicting_retained_entries() {
        let mut service = GitRepositoryService::default();
        for index in 0..MAX_GIT_STAT_CACHE_ENTRIES + 32 {
            let path = PathBuf::from(format!("stats-{index:05}.txt"));
            service.finish_stat_job(path, Ok(GitReviewStats::default()));
        }
        for index in 0..MAX_GIT_PATCH_CACHE_ENTRIES + 8 {
            let key = GitPatchKey::new(
                PathBuf::from(format!("patch-{index:05}.txt")),
                DiffSource::Unstaged,
            );
            service
                .patches
                .insert(key.clone(), GitPatchState::Failed("fixture".to_owned()));
            service.finish_patch_job(&GitPatchJob::stable(key));
        }
        let retained_stat =
            PathBuf::from(format!("stats-{:05}.txt", MAX_GIT_STAT_CACHE_ENTRIES + 31));
        let retained_patch = GitPatchKey::new(
            PathBuf::from(format!("patch-{:05}.txt", MAX_GIT_PATCH_CACHE_ENTRIES + 7)),
            DiffSource::Unstaged,
        );
        service.trim_enrichment_caches(
            &HashSet::from([retained_stat.clone()]),
            &HashSet::from([retained_patch.clone()]),
        );

        assert!(service.stats.len() <= MAX_GIT_STAT_CACHE_ENTRIES);
        assert!(service.patches.len() <= MAX_GIT_PATCH_CACHE_ENTRIES);
        assert!(service.stats.contains_key(&retained_stat));
        assert!(service.patches.contains_key(&retained_patch));
    }

    #[test]
    fn catalog_filter_matches_fuzzy_subsequences_across_discovered_paths() {
        let review = GitFileReview {
            path: PathBuf::from("src/workbench/progressive_catalog.rs"),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };

        assert!(review_matches_filter(&review, "progcat"));
        assert!(review_matches_filter(&review, "SRC WORK"));
        assert!(!review_matches_filter(&review, "unrelated"));
    }

    #[test]
    fn large_untracked_files_do_not_get_read_for_line_counts() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("large.bin");
        let file = fs::File::create(&path).unwrap();
        file.set_len(MAX_UNTRACKED_STATS_BYTES + 1).unwrap();

        assert_eq!(
            untracked_stats(root.path(), Path::new("large.bin")),
            GitLineStats {
                added: 0,
                removed: 0,
                binary: true,
            }
        );
    }

    #[test]
    fn action_mapping_validates_paths_and_messages() {
        assert_eq!(
            action_command(&GitAction::CreateBranch {
                name: "feature/git".into(),
                switch_after_creation: true,
            })
            .unwrap(),
            ActionCommand::Git(vec!["switch".into(), "-c".into(), "feature/git".into()])
        );
        assert_eq!(
            action_command(&GitAction::CreateBranch {
                name: "merge-safety".into(),
                switch_after_creation: false,
            })
            .unwrap(),
            ActionCommand::Git(vec!["branch".into(), "merge-safety".into()])
        );
    }

    #[test]
    fn snapshot_and_core_actions_work_in_a_real_repository() {
        let root = tempfile::tempdir().unwrap();
        git_shared::run_git_checked(root.path(), &["init", "-q"]).unwrap();
        git_shared::run_git_checked(root.path(), &["config", "user.email", "test@example.com"])
            .unwrap();
        git_shared::run_git_checked(root.path(), &["config", "user.name", "Test User"]).unwrap();
        fs::write(root.path().join("tracked.txt"), "one\n").unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::File(GitFileMutation::Stage(PathBuf::from("tracked.txt"))),
        );
        let fingerprint = snapshot_fingerprint(&load_snapshot(root.path()).unwrap());
        execute_test_mutation(
            root.path(),
            GitMutation::Commit(GitCommitRequest {
                subject: "Initial commit".into(),
                body: String::new(),
                staged_fingerprint: fingerprint,
            }),
        );
        fs::write(root.path().join("tracked.txt"), "two\n").unwrap();
        fs::write(root.path().join("untracked.txt"), "new\n").unwrap();

        let snapshot = load_snapshot(root.path()).unwrap();
        assert_eq!(snapshot.files.len(), 2);
        assert!(snapshot.diffs.is_empty());
        assert_eq!(snapshot.reviews.len(), 2);
        let untracked = load_file_diff(
            root.path(),
            Path::new("untracked.txt"),
            DiffSource::Unstaged,
        )
        .unwrap();
        assert!(
            untracked
                .hunks
                .iter()
                .flat_map(|hunk| &hunk.lines)
                .any(|line| line.text == "new" && line.new_line == Some(1))
        );
        execute_action(
            root.path(),
            GitAction::CreateBranch {
                name: "feature/iced-git".into(),
                switch_after_creation: true,
            },
        )
        .result
        .unwrap();
        assert_eq!(
            git_shared::run_git_checked(root.path(), &["branch", "--show-current"])
                .unwrap()
                .trim(),
            "feature/iced-git"
        );
        execute_test_mutation(
            root.path(),
            GitMutation::File(GitFileMutation::Stage(PathBuf::from("untracked.txt"))),
        );
        assert!(
            load_snapshot(root.path())
                .unwrap()
                .files
                .iter()
                .any(|file| file.path == PathBuf::from("untracked.txt") && file.staged)
        );
        execute_test_mutation(
            root.path(),
            GitMutation::File(GitFileMutation::Unstage(PathBuf::from("untracked.txt"))),
        );
        execute_test_mutation(
            root.path(),
            GitMutation::File(GitFileMutation::Stage(PathBuf::from("tracked.txt"))),
        );
        fs::write(root.path().join("tracked.txt"), "three\n").unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::File(GitFileMutation::Revert(PathBuf::from("tracked.txt"))),
        );
        assert_eq!(
            fs::read_to_string(root.path().join("tracked.txt")).unwrap(),
            "one\n"
        );
        execute_test_mutation(
            root.path(),
            GitMutation::File(GitFileMutation::DeleteUntracked(PathBuf::from(
                "untracked.txt",
            ))),
        );
        assert!(load_snapshot(root.path()).unwrap().files.is_empty());
    }

    #[test]
    fn exact_hunk_mutations_move_only_the_targeted_patch() {
        let root = initialize_repository();
        // Expand the one-line fixture baseline so Git produces two independent hunks.
        fs::write(
            root.path().join("tracked.txt"),
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n",
        )
        .unwrap();
        git_shared::run_git_checked(root.path(), &["add", "tracked.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Expand fixture"])
            .unwrap();
        fs::write(
            root.path().join("tracked.txt"),
            "changed-first\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\nchanged-last\n",
        )
        .unwrap();

        let unstaged =
            load_file_diff(root.path(), Path::new("tracked.txt"), DiffSource::Unstaged).unwrap();
        assert_eq!(unstaged.hunks.len(), 2);
        let first = GitHunkTarget {
            path: PathBuf::from("tracked.txt"),
            source: DiffSource::Unstaged,
            fingerprint: unstaged.hunks[0].fingerprint,
        };
        execute_test_mutation(
            root.path(),
            GitMutation::Hunk(GitHunkMutation::Stage(first)),
        );

        let staged =
            load_file_diff(root.path(), Path::new("tracked.txt"), DiffSource::Staged).unwrap();
        let remaining =
            load_file_diff(root.path(), Path::new("tracked.txt"), DiffSource::Unstaged).unwrap();
        assert_eq!(staged.hunks.len(), 1);
        assert_eq!(remaining.hunks.len(), 1);
        assert!(
            staged.hunks[0]
                .lines
                .iter()
                .any(|line| line.text == "changed-first")
        );
        assert!(
            remaining.hunks[0]
                .lines
                .iter()
                .any(|line| line.text == "changed-last")
        );

        let staged_target = GitHunkTarget {
            path: PathBuf::from("tracked.txt"),
            source: DiffSource::Staged,
            fingerprint: staged.hunks[0].fingerprint,
        };
        execute_test_mutation(
            root.path(),
            GitMutation::Hunk(GitHunkMutation::Unstage(staged_target)),
        );
        let unstaged =
            load_file_diff(root.path(), Path::new("tracked.txt"), DiffSource::Unstaged).unwrap();
        assert_eq!(unstaged.hunks.len(), 2);

        let last = unstaged
            .hunks
            .iter()
            .find(|hunk| hunk.lines.iter().any(|line| line.text == "changed-last"))
            .unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::Hunk(GitHunkMutation::RevertWorkingTree(GitHunkTarget {
                path: PathBuf::from("tracked.txt"),
                source: DiffSource::Unstaged,
                fingerprint: last.fingerprint,
            })),
        );
        let text = fs::read_to_string(root.path().join("tracked.txt")).unwrap();
        assert!(text.starts_with("changed-first\n"));
        assert!(text.ends_with("12\n"));
    }

    #[test]
    fn stale_hunk_fingerprints_are_rejected_without_retrying() {
        let root = initialize_repository();
        fs::write(root.path().join("tracked.txt"), "changed\n").unwrap();
        let diff =
            load_file_diff(root.path(), Path::new("tracked.txt"), DiffSource::Unstaged).unwrap();
        let stale = diff.hunks[0].fingerprint;
        fs::write(root.path().join("tracked.txt"), "changed again\n").unwrap();
        let mutation = GitMutation::Hunk(GitHunkMutation::Stage(GitHunkTarget {
            path: PathBuf::from("tracked.txt"),
            source: DiffSource::Unstaged,
            fingerprint: stale,
        }));
        let result = execute_mutation(root.path(), test_mutation_scope(root.path()), mutation);
        assert_eq!(result.result.unwrap_err().kind, GitBackendErrorKind::Stale);
        assert!(
            git_shared::run_git_checked(root.path(), &["diff", "--cached"])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn commit_uses_exact_subject_and_body_over_stdin() {
        let root = initialize_repository();
        fs::write(root.path().join("tracked.txt"), "ready\n").unwrap();
        execute_test_mutation(
            root.path(),
            GitMutation::File(GitFileMutation::Stage(PathBuf::from("tracked.txt"))),
        );
        let fingerprint = snapshot_fingerprint(&load_snapshot(root.path()).unwrap());
        execute_test_mutation(
            root.path(),
            GitMutation::Commit(GitCommitRequest {
                subject: "  Exact subject  ".to_owned(),
                body: "First body line\n\n  indented body line".to_owned(),
                staged_fingerprint: fingerprint,
            }),
        );
        let commit =
            git_shared::run_git_checked(root.path(), &["cat-file", "commit", "HEAD"]).unwrap();
        assert_eq!(
            commit.split_once("\n\n").unwrap().1,
            "Exact subject\n\nFirst body line\n\n  indented body line\n"
        );
    }

    #[test]
    fn mutation_coordinator_rejects_busy_requests() {
        let root = initialize_repository();
        let scope = test_mutation_scope(root.path());
        let mut service = GitRepositoryService::default();
        service
            .begin_mutation(scope, "first".to_owned())
            .expect("first mutation begins");
        assert_eq!(
            service
                .begin_mutation(scope, "second".to_owned())
                .unwrap_err(),
            "Another Git operation is already in progress."
        );
        service.finish_mutation(scope);
        assert!(service.begin_mutation(scope, "third".to_owned()).is_ok());
    }

    #[test]
    fn lightweight_mutation_fingerprint_matches_catalog_semantics() {
        let root = initialize_repository();
        fs::write(root.path().join("tracked.txt"), "working\n").unwrap();
        fs::write(root.path().join("untracked.txt"), "new\n").unwrap();

        assert_eq!(
            load_mutation_fingerprint(root.path()).unwrap(),
            snapshot_fingerprint(&load_snapshot(root.path()).unwrap())
        );
    }

    #[test]
    fn path_scoped_mutation_publishes_without_catalog_refresh() {
        let root = initialize_repository();
        fs::write(root.path().join("tracked.txt"), "working\n").unwrap();
        let initial = load_snapshot(root.path()).unwrap();
        let initial_review = initial.reviews[0].clone();
        let mut service = GitRepositoryService::default();
        service.catalog.push_record(initial_review, &HashMap::new());
        service.catalog.phase = GitCatalogPhase::Complete { total: 1 };
        service.snapshot = Some(initial);
        let scope = test_mutation_scope(root.path());
        service
            .begin_mutation(scope, "Stage tracked.txt".to_owned())
            .unwrap();

        let result = execute_mutation(
            root.path(),
            scope,
            GitMutation::File(GitFileMutation::Stage(PathBuf::from("tracked.txt"))),
        );
        assert!(result.result.is_ok());
        let presentation = result
            .path_presentation
            .expect("path mutation produces a local projection")
            .unwrap();

        service.finish_mutation(scope);
        service.prepare_mutation_refresh(&result.mutation, 144.0);
        let apply = service.apply_path_presentation(presentation);

        assert!(apply.completed);
        assert_eq!(apply.anchor.unwrap().absolute_scroll_y, 144.0);
        assert!(!service.refresh_in_flight);
        assert!(!service.mutation_refresh_in_progress());
        assert!(service.mutation_actions_enabled());
        let review = service.catalog.record(Path::new("tracked.txt")).unwrap();
        assert!(review.staged_kind.is_some());
        assert!(review.unstaged_kind.is_none());
        assert!(matches!(
            service.patches.get(&GitPatchKey::new(
                PathBuf::from("tracked.txt"),
                DiffSource::Staged
            )),
            Some(GitPatchState::Loaded(_))
        ));
    }

    #[test]
    fn consecutive_hunk_mutations_reuse_the_path_local_projection() {
        let root = initialize_repository();
        fs::write(
            root.path().join("tracked.txt"),
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n",
        )
        .unwrap();
        git_shared::run_git_checked(root.path(), &["add", "tracked.txt"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Expand fixture"])
            .unwrap();
        fs::write(
            root.path().join("tracked.txt"),
            "changed-first\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\nchanged-last\n",
        )
        .unwrap();

        let initial = load_snapshot(root.path()).unwrap();
        let initial_review = initial.reviews[0].clone();
        let initial_diff =
            load_file_diff(root.path(), Path::new("tracked.txt"), DiffSource::Unstaged).unwrap();
        assert_eq!(initial_diff.hunks.len(), 2);

        let mut service = GitRepositoryService::default();
        service.catalog.push_record(initial_review, &HashMap::new());
        service.catalog.phase = GitCatalogPhase::Complete { total: 1 };
        service.snapshot = Some(initial);
        service.patches.insert(
            GitPatchKey::new(PathBuf::from("tracked.txt"), DiffSource::Unstaged),
            GitPatchState::Loaded(initial_diff),
        );

        for expected_line in ["changed-first", "changed-last"] {
            let current = service
                .patches
                .get(&GitPatchKey::new(
                    PathBuf::from("tracked.txt"),
                    DiffSource::Unstaged,
                ))
                .and_then(GitPatchState::visible_diff)
                .expect("remaining working-tree patch stays visible");
            let target = current
                .hunks
                .iter()
                .find(|hunk| hunk.lines.iter().any(|line| line.text == expected_line))
                .expect("target hunk remains addressable");
            let scope = GitMutationScope {
                repository_fingerprint: service.mutation_fingerprint(),
                ..test_mutation_scope(root.path())
            };
            let mutation = GitMutation::Hunk(GitHunkMutation::Stage(GitHunkTarget {
                path: PathBuf::from("tracked.txt"),
                source: DiffSource::Unstaged,
                fingerprint: target.fingerprint,
            }));

            service
                .begin_mutation(scope, format!("Stage {expected_line}"))
                .unwrap();
            let result = execute_mutation(root.path(), scope, mutation.clone());
            assert!(result.result.is_ok());
            let presentation = result.path_presentation.unwrap().unwrap();
            service.finish_mutation(scope);
            service.prepare_mutation_refresh(&mutation, 96.0);
            let apply = service.apply_path_presentation(presentation);

            assert!(apply.completed);
            assert!(!service.refresh_in_flight);
            assert!(!service.mutation_refresh_in_progress());
            assert!(service.mutation_actions_enabled());
        }

        let review = service.catalog.record(Path::new("tracked.txt")).unwrap();
        assert!(review.staged_kind.is_some());
        assert!(review.unstaged_kind.is_none());
        let staged = service
            .patches
            .get(&GitPatchKey::new(
                PathBuf::from("tracked.txt"),
                DiffSource::Staged,
            ))
            .and_then(GitPatchState::visible_diff)
            .unwrap();
        assert_eq!(staged.hunks.len(), 2);
    }

    #[test]
    fn delete_all_untracked_removes_only_exact_cataloged_leaves() {
        let root = initialize_repository();
        fs::write(root.path().join(".gitignore"), "ignored/\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", ".gitignore"]).unwrap();
        git_shared::run_git_checked(root.path(), &["commit", "-q", "-m", "Ignore fixture"])
            .unwrap();
        fs::create_dir_all(root.path().join("ignored")).unwrap();
        fs::write(root.path().join("ignored/keep.txt"), "keep\n").unwrap();
        fs::write(root.path().join("delete-one.txt"), "one\n").unwrap();
        fs::write(root.path().join("delete-two.txt"), "two\n").unwrap();

        execute_test_mutation(
            root.path(),
            GitMutation::Index(GitIndexMutation::DeleteAllUntracked(vec![
                PathBuf::from("delete-one.txt"),
                PathBuf::from("delete-two.txt"),
            ])),
        );
        assert!(!root.path().join("delete-one.txt").exists());
        assert!(!root.path().join("delete-two.txt").exists());
        assert!(root.path().join("ignored/keep.txt").exists());
    }

    #[test]
    fn unborn_repositories_can_unstage_without_a_head_baseline() {
        let root = tempfile::tempdir().unwrap();
        git_shared::run_git_checked(root.path(), &["init", "-q"]).unwrap();
        fs::write(root.path().join("new.txt"), "new\n").unwrap();
        git_shared::run_git_checked(root.path(), &["add", "new.txt"]).unwrap();

        execute_test_mutation(
            root.path(),
            GitMutation::Index(GitIndexMutation::UnstageAll),
        );
        let snapshot = load_snapshot(root.path()).unwrap();
        assert!(
            snapshot
                .reviews
                .iter()
                .any(|review| review.unstaged_kind == Some(FileChangeKind::Untracked))
        );
        assert!(
            !snapshot
                .reviews
                .iter()
                .any(|review| review.staged_kind.is_some())
        );
    }

    #[test]
    fn parses_structured_hunks_and_dual_line_numbers() {
        let raw =
            b"@@ -10,3 +10,4 @@ fn example()\n context\n-removed\n+added\n+second\n context\n";
        let hunks = parse_diff_hunks(
            Path::new("src/main.rs"),
            DiffSource::Unstaged,
            b"diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n",
            raw,
        );
        assert_eq!(hunks.len(), 1);
        let hunk = &hunks[0];
        assert_eq!(
            hunk.old_range,
            LineRange {
                start: 10,
                count: 3
            }
        );
        assert_eq!(
            hunk.new_range,
            LineRange {
                start: 10,
                count: 4
            }
        );
        assert_eq!(hunk.lines[0].old_line, Some(10));
        assert_eq!(hunk.lines[0].new_line, Some(10));
        assert_eq!(hunk.lines[1].old_line, Some(11));
        assert_eq!(hunk.lines[1].new_line, None);
        assert_eq!(hunk.lines[2].old_line, None);
        assert_eq!(hunk.lines[2].new_line, Some(11));
        assert_eq!(hunk.lines[4].new_line, Some(13));
    }

    #[test]
    fn snapshot_counts_added_and_removed_lines_across_hunks() {
        let snapshot = GitSnapshot {
            reviews: vec![GitFileReview {
                path: PathBuf::from("src/main.rs"),
                staged_kind: Some(FileChangeKind::Modified),
                unstaged_kind: Some(FileChangeKind::Modified),
                staged_stats: GitLineStats {
                    added: 2,
                    removed: 1,
                    binary: false,
                },
                unstaged_stats: GitLineStats {
                    added: 3,
                    removed: 4,
                    binary: false,
                },
                conflicted: false,
            }],
            ..GitSnapshot::default()
        };

        assert_eq!(snapshot.line_change_counts(), (5, 5));
    }

    #[test]
    fn default_expansion_limits_eager_diff_work() {
        let reviews = (0..DEFAULT_EXPANDED_REVIEW_LIMIT + 5)
            .map(|index| GitFileReview {
                path: PathBuf::from(format!("src/file-{index}.rs")),
                staged_kind: None,
                unstaged_kind: Some(FileChangeKind::Modified),
                staged_stats: GitLineStats::default(),
                unstaged_stats: GitLineStats {
                    added: 1,
                    removed: 1,
                    binary: false,
                },
                conflicted: false,
            })
            .collect();
        let snapshot = GitSnapshot {
            reviews,
            ..GitSnapshot::default()
        };

        assert_eq!(
            snapshot.default_expanded_paths().len(),
            DEFAULT_EXPANDED_REVIEW_LIMIT
        );
    }

    #[test]
    fn unchanged_snapshot_retains_loaded_patches_without_requesting_more_work() {
        let path = PathBuf::from("src/main.rs");
        let review = GitFileReview {
            path: path.clone(),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats {
                added: 1,
                removed: 1,
                binary: false,
            },
            conflicted: false,
        };
        let snapshot = GitSnapshot {
            branch: "main".to_owned(),
            reviews: vec![review],
            ..GitSnapshot::default()
        };
        let expanded = HashSet::from([path.clone()]);
        let mut repository = GitRepositoryService::default();
        let requested = repository.apply_snapshot(snapshot.clone(), &expanded);
        assert_eq!(
            requested,
            vec![GitPatchKey::new(path.clone(), DiffSource::Unstaged)]
        );
        let key = requested[0].clone();
        repository.patches.insert(
            key.clone(),
            GitPatchState::Loaded(GitDiff {
                path,
                source: DiffSource::Unstaged,
                file_header: Vec::new(),
                hunks: Vec::new(),
            }),
        );

        assert!(repository.apply_snapshot(snapshot, &expanded).is_empty());
        assert!(matches!(
            repository.patches.get(&key),
            Some(GitPatchState::Loaded(_))
        ));
    }

    #[test]
    fn changed_snapshot_reloads_only_changed_review_patches() {
        let stable_path = PathBuf::from("src/stable.rs");
        let changed_path = PathBuf::from("src/changed.rs");
        let review = |path: PathBuf, added| GitFileReview {
            path,
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats {
                added,
                removed: 0,
                binary: false,
            },
            conflicted: false,
        };
        let initial = GitSnapshot {
            branch: "main".to_owned(),
            reviews: vec![
                review(stable_path.clone(), 1),
                review(changed_path.clone(), 1),
            ],
            ..GitSnapshot::default()
        };
        let expanded = HashSet::from([stable_path.clone(), changed_path.clone()]);
        let mut repository = GitRepositoryService::default();
        let initial_requests = repository.apply_snapshot(initial, &expanded);
        for key in initial_requests {
            repository.patches.insert(
                key.clone(),
                GitPatchState::Loaded(GitDiff {
                    path: key.path,
                    source: key.source,
                    file_header: Vec::new(),
                    hunks: Vec::new(),
                }),
            );
        }

        let requested = repository.apply_snapshot(
            GitSnapshot {
                branch: "main".to_owned(),
                reviews: vec![
                    review(stable_path.clone(), 1),
                    review(changed_path.clone(), 2),
                ],
                ..GitSnapshot::default()
            },
            &expanded,
        );

        assert_eq!(
            requested,
            vec![GitPatchKey::new(changed_path.clone(), DiffSource::Unstaged)]
        );
        assert!(matches!(
            repository
                .patches
                .get(&GitPatchKey::new(stable_path, DiffSource::Unstaged)),
            Some(GitPatchState::Loaded(_))
        ));
        assert!(matches!(
            repository
                .patches
                .get(&GitPatchKey::new(changed_path, DiffSource::Unstaged)),
            Some(GitPatchState::Refreshing(_))
        ));
    }

    #[test]
    fn mutation_refresh_keeps_the_complete_stable_projection_until_atomic_commit() {
        let path = PathBuf::from("mixed.txt");
        let expanded = HashSet::from([path.clone()]);
        let review = GitFileReview {
            path: path.clone(),
            staged_kind: Some(FileChangeKind::Modified),
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut repository = GitRepositoryService::default();
        let first = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(first),
                snapshot: GitSnapshot {
                    branch: "main".to_owned(),
                    ..GitSnapshot::default()
                },
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(first),
                records: vec![review.clone()],
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(first),
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        for source in [DiffSource::Staged, DiffSource::Unstaged] {
            repository.patches.insert(
                GitPatchKey::new(path.clone(), source),
                GitPatchState::Loaded(GitDiff {
                    path: path.clone(),
                    source,
                    file_header: Vec::new(),
                    hunks: Vec::new(),
                }),
            );
        }
        repository.prepare_mutation_refresh(
            &GitMutation::Hunk(GitHunkMutation::Stage(GitHunkTarget {
                path: path.clone(),
                source: DiffSource::Unstaged,
                fingerprint: GitHunkFingerprint([3; 32]),
            })),
            96.0,
        );

        let second = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(second),
                snapshot: GitSnapshot {
                    branch: "main".to_owned(),
                    ..GitSnapshot::default()
                },
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(second),
                records: vec![review],
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        let completion = repository
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(second),
                },
                &expanded,
            )
            .unwrap();

        assert!(!completion.visible_changed);
        assert!(!completion.completed);
        assert!(repository.presentation_reconciling());
        assert_eq!(
            repository.presentation_generation(),
            GitPresentationGeneration(first)
        );
        assert_eq!(
            completion
                .requested_patches
                .into_iter()
                .map(|job| job.key)
                .collect::<HashSet<_>>(),
            HashSet::from([
                GitPatchKey::new(path.clone(), DiffSource::Staged),
                GitPatchKey::new(path, DiffSource::Unstaged),
            ])
        );
    }

    #[test]
    fn mutation_refresh_requests_only_the_changed_expanded_card() {
        let changed_path = PathBuf::from("changed.txt");
        let stable_path = PathBuf::from("stable.txt");
        let expanded = HashSet::from([changed_path.clone(), stable_path.clone()]);
        let review = |path: PathBuf| GitFileReview {
            path,
            staged_kind: Some(FileChangeKind::Modified),
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let records = vec![review(changed_path.clone()), review(stable_path.clone())];
        let mut repository = GitRepositoryService::default();
        let first = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(first),
                snapshot: GitSnapshot::default(),
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(first),
                records: records.clone(),
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(first),
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        for path in [&changed_path, &stable_path] {
            for source in [DiffSource::Staged, DiffSource::Unstaged] {
                repository.patches.insert(
                    GitPatchKey::new(path.clone(), source),
                    GitPatchState::Loaded(GitDiff {
                        path: path.clone(),
                        source,
                        file_header: Vec::new(),
                        hunks: Vec::new(),
                    }),
                );
            }
        }
        repository.prepare_mutation_refresh(
            &GitMutation::Hunk(GitHunkMutation::Stage(GitHunkTarget {
                path: changed_path.clone(),
                source: DiffSource::Unstaged,
                fingerprint: GitHunkFingerprint([8; 32]),
            })),
            128.0,
        );

        let second = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(second),
                snapshot: GitSnapshot::default(),
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(second),
                records,
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        let completion = repository
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(second),
                },
                &expanded,
            )
            .unwrap();

        assert_eq!(
            completion
                .requested_patches
                .into_iter()
                .map(|job| job.key)
                .collect::<HashSet<_>>(),
            HashSet::from([
                GitPatchKey::new(changed_path.clone(), DiffSource::Staged),
                GitPatchKey::new(changed_path, DiffSource::Unstaged),
            ])
        );
        assert!(
            repository
                .patches
                .contains_key(&GitPatchKey::new(stable_path.clone(), DiffSource::Staged))
        );
        assert!(
            repository
                .patches
                .contains_key(&GitPatchKey::new(stable_path, DiffSource::Unstaged))
        );
    }

    #[test]
    fn mutation_refresh_publishes_catalog_and_both_patch_sources_once() {
        let path = PathBuf::from("mixed.txt");
        let staged_key = GitPatchKey::new(path.clone(), DiffSource::Staged);
        let unstaged_key = GitPatchKey::new(path.clone(), DiffSource::Unstaged);
        let expanded = HashSet::from([path.clone()]);
        let review = GitFileReview {
            path: path.clone(),
            staged_kind: Some(FileChangeKind::Modified),
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut repository = GitRepositoryService::default();
        let initial_generation = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(initial_generation),
                snapshot: GitSnapshot {
                    branch: "main".to_owned(),
                    ..GitSnapshot::default()
                },
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(initial_generation),
                records: vec![review.clone()],
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(initial_generation),
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        for key in [&staged_key, &unstaged_key] {
            repository.patches.insert(
                key.clone(),
                GitPatchState::Loaded(GitDiff {
                    path: path.clone(),
                    source: key.source,
                    file_header: Vec::new(),
                    hunks: Vec::new(),
                }),
            );
        }
        repository.queue_patches([staged_key.clone()]);
        let stale_stable_job = repository.take_patch_jobs().remove(0);
        repository.prepare_mutation_refresh(
            &GitMutation::Hunk(GitHunkMutation::Stage(GitHunkTarget {
                path: path.clone(),
                source: DiffSource::Unstaged,
                fingerprint: GitHunkFingerprint([4; 32]),
            })),
            96.0,
        );

        let generation = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(generation),
                snapshot: GitSnapshot {
                    branch: "main".to_owned(),
                    ..GitSnapshot::default()
                },
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(generation),
                records: vec![review],
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        let completion = repository
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(generation),
                },
                &expanded,
            )
            .unwrap();
        let mut jobs = completion.requested_patches;
        jobs.sort_by_key(|job| match job.key.source {
            DiffSource::Staged => 0,
            DiffSource::Unstaged => 1,
        });
        let before_generation = repository.presentation_generation();
        let before_patches = repository.patches.clone();

        let first_job = jobs.remove(0);
        let first_source = first_job.key.source;
        let first = repository.apply_patch_result(
            first_job,
            Ok(GitDiff {
                path: path.clone(),
                source: first_source,
                file_header: b"replacement".to_vec(),
                hunks: Vec::new(),
            }),
        );
        assert!(!first.visible_changed);
        assert_eq!(repository.presentation_generation(), before_generation);
        assert_eq!(repository.patches, before_patches);
        assert!(!repository.mutation_actions_enabled());

        let second_job = jobs.remove(0);
        let second_source = second_job.key.source;
        let second = repository.apply_patch_result(
            second_job,
            Ok(GitDiff {
                path: path.clone(),
                source: second_source,
                file_header: b"replacement".to_vec(),
                hunks: Vec::new(),
            }),
        );
        assert!(second.visible_changed);
        assert!(second.completed);
        assert_eq!(
            second.anchor,
            Some(GitPresentationAnchor {
                path: path.clone(),
                absolute_scroll_y: 96.0,
            })
        );
        assert_eq!(
            repository.presentation_generation(),
            GitPresentationGeneration(generation)
        );
        assert!(!repository.presentation_reconciling());
        assert!(repository.patches.contains_key(&staged_key));
        assert!(repository.patches.contains_key(&unstaged_key));
        assert!(repository.mutation_actions_enabled());

        let stale = repository.apply_patch_result(
            stale_stable_job,
            Ok(GitDiff {
                path,
                source: DiffSource::Staged,
                file_header: b"stale".to_vec(),
                hunks: Vec::new(),
            }),
        );
        assert!(!stale.visible_changed);
        assert!(matches!(
            repository.patches.get(&staged_key),
            Some(GitPatchState::Loaded(diff)) if diff.file_header == b"replacement"
        ));
    }

    #[test]
    fn failed_replacement_patch_keeps_stable_projection_and_retries_once() {
        let path = PathBuf::from("mixed.txt");
        let expanded = HashSet::from([path.clone()]);
        let review = GitFileReview {
            path: path.clone(),
            staged_kind: Some(FileChangeKind::Modified),
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut repository = GitRepositoryService::default();
        let initial_generation = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(initial_generation),
                snapshot: GitSnapshot::default(),
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(initial_generation),
                records: vec![review.clone()],
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(initial_generation),
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        repository.prepare_mutation_refresh(
            &GitMutation::Hunk(GitHunkMutation::Stage(GitHunkTarget {
                path: path.clone(),
                source: DiffSource::Unstaged,
                fingerprint: GitHunkFingerprint([5; 32]),
            })),
            96.0,
        );
        let generation = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(generation),
                snapshot: GitSnapshot::default(),
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(generation),
                records: vec![review],
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        let completion = repository
            .apply_catalog_event(
                GitCatalogEvent::Complete {
                    generation: GitCatalogGeneration(generation),
                },
                &expanded,
            )
            .unwrap();
        let stable_catalog = repository.catalog.clone();
        let failed = repository.apply_patch_result(
            completion.requested_patches[0].clone(),
            Err("fixture replacement failure".to_owned()),
        );

        assert_eq!(repository.catalog, stable_catalog);
        assert!(!repository.presentation_reconciling());
        assert!(failed.retry_refresh);
        assert_eq!(failed.error.as_deref(), Some("fixture replacement failure"));
        assert!(!repository.mutation_actions_enabled());

        let retry_generation = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(retry_generation),
                snapshot: GitSnapshot::default(),
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(retry_generation),
                records: vec![GitFileReview {
                    path,
                    staged_kind: Some(FileChangeKind::Modified),
                    unstaged_kind: Some(FileChangeKind::Modified),
                    staged_stats: GitLineStats::default(),
                    unstaged_stats: GitLineStats::default(),
                    conflicted: false,
                }],
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(retry_generation),
            },
        ] {
            let result = repository.apply_catalog_event(event, &expanded).unwrap();
            if let Some(job) = result.requested_patches.first() {
                let second_failure = repository.apply_patch_result(
                    job.clone(),
                    Err("fixture replacement failure again".to_owned()),
                );
                assert!(!second_failure.retry_refresh);
                assert!(repository.presentation_stale);
                break;
            }
        }
    }

    #[test]
    fn superseded_transaction_patch_completion_cannot_publish_stale_projection() {
        let path = PathBuf::from("mixed.txt");
        let expanded = HashSet::from([path.clone()]);
        let review = GitFileReview {
            path: path.clone(),
            staged_kind: Some(FileChangeKind::Modified),
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        let mut repository = GitRepositoryService::default();
        let initial_generation = repository.begin_catalog_refresh();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(initial_generation),
                snapshot: GitSnapshot::default(),
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(initial_generation),
                records: vec![review.clone()],
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(initial_generation),
            },
        ] {
            repository.apply_catalog_event(event, &expanded).unwrap();
        }
        repository.prepare_mutation_refresh(
            &GitMutation::Hunk(GitHunkMutation::Stage(GitHunkTarget {
                path: path.clone(),
                source: DiffSource::Unstaged,
                fingerprint: GitHunkFingerprint([6; 32]),
            })),
            48.0,
        );
        let replacement_generation = repository.begin_catalog_refresh();
        let mut replacement_jobs = Vec::new();
        for event in [
            GitCatalogEvent::Header {
                generation: GitCatalogGeneration(replacement_generation),
                snapshot: GitSnapshot::default(),
            },
            GitCatalogEvent::Batch {
                generation: GitCatalogGeneration(replacement_generation),
                records: vec![review],
            },
            GitCatalogEvent::Complete {
                generation: GitCatalogGeneration(replacement_generation),
            },
        ] {
            replacement_jobs.extend(
                repository
                    .apply_catalog_event(event, &expanded)
                    .unwrap()
                    .requested_patches,
            );
        }
        let stable_generation = repository.presentation_generation();
        let stale_job = replacement_jobs.remove(0);

        repository.begin_catalog_refresh();
        let stale_result = repository.apply_patch_result(
            stale_job.clone(),
            Ok(GitDiff {
                path,
                source: stale_job.key.source,
                file_header: Vec::new(),
                hunks: Vec::new(),
            }),
        );

        assert!(!stale_result.visible_changed);
        assert_eq!(repository.presentation_generation(), stable_generation);
        assert!(!repository.presentation_reconciling());
    }

    #[test]
    fn only_the_latest_snapshot_refresh_generation_is_accepted() {
        let mut repository = GitRepositoryService::default();
        let first = repository.begin_refresh();
        let second = repository.begin_refresh();

        assert!(!repository.accepts_refresh(first));
        assert!(repository.accepts_refresh(second));
    }

    #[test]
    fn event_driven_refreshes_coalesce_into_one_followup() {
        let mut repository = GitRepositoryService::default();
        let first = repository.begin_catalog_refresh_if_idle().unwrap();

        assert_eq!(repository.begin_catalog_refresh_if_idle(), None);
        assert_eq!(repository.begin_catalog_refresh_if_idle(), None);
        repository.finish_refresh(first);
        assert!(repository.take_followup_refresh());
        assert!(!repository.take_followup_refresh());
    }

    #[test]
    fn repository_fingerprint_changes_only_after_git_metadata_changes() {
        let root = tempfile::tempdir().unwrap();
        let run_git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(root.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run_git(&["init", "-q"]);
        run_git(&["config", "user.email", "fixture@example.com"]);
        run_git(&["config", "user.name", "Fixture"]);
        fs::write(root.path().join("README.md"), "baseline\n").unwrap();
        run_git(&["add", "README.md"]);
        run_git(&["commit", "-qm", "baseline"]);

        let baseline = load_git_repository_fingerprint(root.path()).unwrap();
        fs::write(root.path().join("README.md"), "working tree only\n").unwrap();
        assert_eq!(
            load_git_repository_fingerprint(root.path()).unwrap(),
            baseline,
            "ordinary worktree changes are observed by the file watcher, not the metadata probe"
        );

        run_git(&["add", "README.md"]);
        let staged = load_git_repository_fingerprint(root.path()).unwrap();
        assert_ne!(staged, baseline);
    }

    #[test]
    fn repository_fingerprint_state_gates_safety_refreshes() {
        let mut repository = GitRepositoryService::default();
        let first = GitRepositoryFingerprint(1);
        let second = GitRepositoryFingerprint(2);

        assert!(!repository.repository_fingerprint_changed(first));
        repository.record_repository_fingerprint(first);
        assert!(!repository.repository_fingerprint_changed(first));
        assert!(repository.repository_fingerprint_changed(second));
    }

    #[test]
    fn staged_and_unstaged_changes_share_one_review_section() {
        let root = tempfile::tempdir().unwrap();
        let path = PathBuf::from("src/lib.rs");
        let reviews = build_file_reviews(
            root.path(),
            &[
                GitFileStatus {
                    path: path.clone(),
                    kind: FileChangeKind::Modified,
                    staged: true,
                },
                GitFileStatus {
                    path: path.clone(),
                    kind: FileChangeKind::Modified,
                    staged: false,
                },
            ],
            &HashMap::from([(
                path.clone(),
                GitLineStats {
                    added: 3,
                    removed: 1,
                    binary: false,
                },
            )]),
            &HashMap::from([(
                path.clone(),
                GitLineStats {
                    added: 2,
                    removed: 4,
                    binary: false,
                },
            )]),
        );

        assert_eq!(reviews.len(), 1);
        assert!(reviews[0].has_source(DiffSource::Staged));
        assert!(reviews[0].has_source(DiffSource::Unstaged));
        assert_eq!(reviews[0].total_changes(), 10);
    }

    #[test]
    fn file_header_actions_follow_staged_and_worktree_state() {
        let tracked = GitFileReview {
            path: PathBuf::from("src/lib.rs"),
            staged_kind: Some(FileChangeKind::Modified),
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        assert_eq!(
            tracked.action_availability(),
            GitFileActionAvailability {
                stage: true,
                unstage: true,
                discard: true,
                delete: false,
            }
        );

        let untracked = GitFileReview {
            path: PathBuf::from("notes.txt"),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Untracked),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        assert_eq!(
            untracked.action_availability(),
            GitFileActionAvailability {
                stage: true,
                unstage: false,
                discard: false,
                delete: true,
            }
        );

        let staged_only = GitFileReview {
            path: PathBuf::from("src/main.rs"),
            staged_kind: Some(FileChangeKind::Modified),
            unstaged_kind: None,
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats::default(),
            conflicted: false,
        };
        assert_eq!(
            staged_only.action_availability(),
            GitFileActionAvailability {
                stage: false,
                unstage: true,
                discard: true,
                delete: false,
            }
        );
    }

    #[test]
    fn large_binary_and_conflicted_reviews_start_collapsed() {
        let base = GitFileReview {
            path: PathBuf::from("fixture.dat"),
            staged_kind: None,
            unstaged_kind: Some(FileChangeKind::Modified),
            staged_stats: GitLineStats::default(),
            unstaged_stats: GitLineStats {
                added: 60,
                removed: 61,
                binary: false,
            },
            conflicted: false,
        };
        assert!(!base.expands_by_default());
        assert!(
            !GitFileReview {
                unstaged_stats: GitLineStats {
                    binary: true,
                    ..GitLineStats::default()
                },
                ..base.clone()
            }
            .expands_by_default()
        );
        assert!(
            !GitFileReview {
                conflicted: true,
                ..base
            }
            .expands_by_default()
        );
    }

    #[test]
    fn numstat_marks_binary_changes_without_inventing_line_counts() {
        let stats = parse_numstat("-\t-\tassets/logo.bin\n4\t2\tsrc/lib.rs\n");
        assert_eq!(
            stats.get(Path::new("assets/logo.bin")),
            Some(&GitLineStats {
                added: 0,
                removed: 0,
                binary: true,
            })
        );
        assert_eq!(
            stats.get(Path::new("src/lib.rs")),
            Some(&GitLineStats {
                added: 4,
                removed: 2,
                binary: false,
            })
        );
    }

    #[test]
    fn conflict_comparison_aligns_replacements_and_shared_lines() {
        let comparison = compare_conflict_text(
            "shared\nmain choice\nshared tail\n",
            "shared\nside choice\nshared tail\nextra\n",
        );
        assert!(!comparison.truncated);
        assert_eq!(comparison.rows.len(), 4);
        assert!(comparison.rows[0].equal);
        assert_eq!(
            comparison.rows[1].target_text.as_deref(),
            Some("main choice")
        );
        assert_eq!(
            comparison.rows[1].incoming_text.as_deref(),
            Some("side choice")
        );
        assert!(!comparison.rows[1].equal);
        assert!(comparison.rows[2].equal);
        assert_eq!(comparison.rows[3].target_text, None);
        assert_eq!(comparison.rows[3].incoming_text.as_deref(), Some("extra"));
    }

    #[test]
    fn authoritative_conflict_selection_expands_the_card() {
        let mut state = GitWorkspaceState {
            selected_path: Some(PathBuf::from("README.md")),
            selected_source: Some(DiffSource::Staged),
            ..GitWorkspaceState::default()
        };
        let conflict = PathBuf::from("conflict.txt");

        state.select_and_expand_conflict(conflict.clone());

        assert_eq!(state.selected_path.as_ref(), Some(&conflict));
        assert_eq!(state.selected_source, None);
        assert!(state.expanded_paths.contains(&conflict));
    }
}
