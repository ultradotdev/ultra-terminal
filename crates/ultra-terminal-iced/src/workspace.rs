use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use crossbeam_channel::Receiver;
use iced::Task;
use iced_code_editor::Message as EditorMessage;
use serde::{Deserialize, Serialize};
use ultra_terminal_core::{
    TerminalCellPoint, TerminalEngine, TerminalEvent, TerminalMouseButton, TerminalMouseEvent,
    TerminalSpawnCommand, TerminalSpawnOptions,
};

use crate::agents::{
    AgentCheckoutKind, AgentLaunchSpec, AgentProviderCapabilities, AgentProviderDescriptor,
    AgentProviderId, AgentRepositoryContext, AgentSessionKey, AgentSessionRegistry,
};
use crate::documents::{
    DocumentId, DocumentStore, DocumentStoreError, EditorDocument, EditorViewId,
    EditorViewRegistry, EditorViewState,
};
use crate::files::{
    ExternalDecision, FileError, FileIndex, FileIndexStatus, FileOperationResult, FilesState,
    MarkdownPresentation, ProjectFileWatcher, SaveOutcome, SearchCatalog,
};
use crate::git::{
    GitMetadataWatcher, GitRepositoryDiscovery, GitRepositoryService, GitWorkspaceState,
    discover_git_repository,
};
use crate::persistence::{
    CandidateConfig, PersistedBufferState, PersistedEditorView, PersistedFiles, PersistedProject,
    PersistedProjectWorkbench, PersistedWorkspaceTab,
};
use crate::preview::{
    InspectorPreviewState, PreviewRegistry, PreviewViewId, PreviewViewState,
    revalidate_persisted_location,
};
use crate::terminal_canvas::TerminalCanvasMessage;
use crate::ui::code_surface::{CodeSurfaceConfig, SyntaxId, WrapMode};
use crate::ui::layout::{InspectorIntent, InspectorUtilityIntent, InspectorUtilityRevealState};

pub type ProjectId = u64;
pub type TabId = u64;
pub type TerminalTabId = TabId;
pub type AgentTabId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct WorkspaceTabId(pub u64);

static NEXT_WORKSPACE_TAB_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_AGENT_TAB_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct WorkspacePaneId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct InspectorInstanceId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneScope {
    pub project_id: ProjectId,
    pub pane_id: WorkspacePaneId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InspectorWorkspaceScope {
    pub project_id: ProjectId,
    pub pane_id: WorkspacePaneId,
    pub instance_id: InspectorInstanceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EditorViewScope {
    pub project_id: ProjectId,
    pub pane_id: WorkspacePaneId,
    pub view_id: EditorViewId,
}

impl From<InspectorWorkspaceScope> for PaneScope {
    fn from(scope: InspectorWorkspaceScope) -> Self {
        Self {
            project_id: scope.project_id,
            pane_id: scope.pane_id,
        }
    }
}

impl From<EditorViewScope> for PaneScope {
    fn from(scope: EditorViewScope) -> Self {
        Self {
            project_id: scope.project_id,
            pane_id: scope.pane_id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneWorkspaceScope {
    pub project_id: ProjectId,
    pub pane_id: WorkspacePaneId,
}

impl From<PaneScope> for PaneWorkspaceScope {
    fn from(scope: PaneScope) -> Self {
        Self {
            project_id: scope.project_id,
            pane_id: scope.pane_id,
        }
    }
}

impl From<PaneWorkspaceScope> for PaneScope {
    fn from(scope: PaneWorkspaceScope) -> Self {
        Self {
            project_id: scope.project_id,
            pane_id: scope.pane_id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceTabScope {
    pub workspace: PaneWorkspaceScope,
    pub tab_id: WorkspaceTabId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TerminalTabScope {
    pub workspace: PaneWorkspaceScope,
    pub tab_id: TerminalTabId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TerminalRuntimeScope {
    pub project_id: ProjectId,
    pub tab_id: TerminalTabId,
}

impl From<TerminalTabScope> for TerminalRuntimeScope {
    fn from(scope: TerminalTabScope) -> Self {
        Self {
            project_id: scope.workspace.project_id,
            tab_id: scope.tab_id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AgentTabScope {
    pub workspace: PaneWorkspaceScope,
    pub workspace_tab_id: WorkspaceTabId,
    pub agent_tab_id: AgentTabId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AgentRuntimeScope {
    pub project_id: ProjectId,
    pub agent_tab_id: AgentTabId,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PtyTabScope {
    Terminal(TerminalTabScope),
    Agent(AgentTabScope),
}

impl PtyTabScope {
    pub const fn workspace(self) -> PaneWorkspaceScope {
        match self {
            Self::Terminal(scope) => scope.workspace,
            Self::Agent(scope) => scope.workspace,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedTerminalMouseEvent {
    pub scope: TerminalTabScope,
    pub event: TerminalMouseEvent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub enum WorkspaceLayoutNode {
    Leaf(WorkspacePaneId),
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<WorkspaceLayoutNode>,
        second: Box<WorkspaceLayoutNode>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitPlacement {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptySourceDisposition {
    Preserve,
    Collapse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceSplitBranch {
    First,
    Second,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkspaceSplitAddress(pub Vec<WorkspaceSplitBranch>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneCloseRisk {
    pub orphaned_modified_documents: Vec<DocumentId>,
    pub active_shell_processes: usize,
    pub running_agent_processes: usize,
    pub terminal_tabs: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabTransferRequest {
    pub source: PaneWorkspaceScope,
    pub target: PaneWorkspaceScope,
    pub tab_id: WorkspaceTabId,
    pub target_index: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RootGeneration(pub u64);

impl RootGeneration {
    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

pub struct ProjectRootRuntime {
    pub generation: RootGeneration,
    pub root: PathBuf,
    pub display_name: String,
}

pub struct PreparedProjectRoot {
    pub identity: ProjectRootRuntime,
    pub inspector: InspectorContextRuntime,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum InspectorScopeSource {
    ProjectRoot,
    FollowTerminal,
    Custom(PathBuf),
}

impl Default for InspectorScopeSource {
    fn default() -> Self {
        Self::ProjectRoot
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilesContextState {
    pub filter_query: String,
    pub expanded_directories: HashSet<PathBuf>,
    pub selected_path: Option<PathBuf>,
    pub tree_scroll: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitContextState {
    pub selected_path: Option<PathBuf>,
    pub selected_source: Option<crate::git::DiffSource>,
    pub expanded_paths: HashSet<PathBuf>,
    pub expansion_initialized: bool,
    pub review_scroll: f32,
    pub commit_subject: String,
    pub commit_body: String,
    pub branch_input: String,
    pub recent_branches: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ContextCache<K, V> {
    limit: usize,
    entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V> ContextCache<K, V> {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            entries: VecDeque::new(),
        }
    }

    pub fn insert(&mut self, key: K, value: V) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|(candidate, _)| candidate == &key)
        {
            self.entries.remove(index);
        }
        self.entries.push_front((key, value));
        self.entries.truncate(self.limit);
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let index = self
            .entries
            .iter()
            .position(|(candidate, _)| candidate == key)?;
        self.entries.remove(index).map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries.iter().map(|(key, value)| (key, value))
    }
}

impl<K: PartialEq, V> Default for ContextCache<K, V> {
    fn default() -> Self {
        Self::new(16)
    }
}

#[derive(Clone, Debug)]
pub struct InspectorContextState {
    pub source: InspectorScopeSource,
    pub custom_folder: Option<PathBuf>,
    pub followed_terminal: Option<TerminalTabScope>,
    pub last_requested_root: Option<PathBuf>,
    pub generation: RootGeneration,
    pub browse_states: ContextCache<PathBuf, FilesContextState>,
    pub repository_states: ContextCache<PathBuf, GitContextState>,
}

impl InspectorContextState {
    pub fn new(source: InspectorScopeSource) -> Self {
        let custom_folder = match &source {
            InspectorScopeSource::Custom(path) => Some(path.clone()),
            InspectorScopeSource::ProjectRoot | InspectorScopeSource::FollowTerminal => None,
        };
        Self {
            source,
            custom_folder,
            followed_terminal: None,
            last_requested_root: None,
            generation: RootGeneration::default(),
            browse_states: ContextCache::default(),
            repository_states: ContextCache::default(),
        }
    }
}

pub struct InspectorContextRuntime {
    pub generation: RootGeneration,
    pub browse_root: PathBuf,
    pub file_index: FileIndex,
    pub file_watcher: Option<ProjectFileWatcher>,
    /// Watchers are released while the project is in the background and
    /// recreated when it becomes active again.
    pub watchers_suspended: bool,
    pub git_metadata_watcher: Option<GitMetadataWatcher>,
    pub git_discovery: GitRepositoryDiscovery,
}

/// A request to load the search catalog off the UI thread.
pub struct CatalogLoadRequest {
    pub root: PathBuf,
    pub generation: u64,
}

impl ProjectRootRuntime {
    fn placeholder(root: PathBuf) -> Self {
        let display_name = display_name(&root);
        Self {
            generation: RootGeneration::default(),
            root,
            display_name,
        }
    }

    pub fn prepare(
        requested_root: PathBuf,
        generation: RootGeneration,
    ) -> Result<PreparedProjectRoot, String> {
        let root = requested_root.canonicalize().map_err(|error| {
            format!("Cannot open project {}: {error}", requested_root.display())
        })?;
        if !root.is_dir() {
            return Err(format!(
                "Project path is not a directory: {}",
                root.display()
            ));
        }
        let file_index =
            FileIndex::initial(&root, generation.0).map_err(|error| error.to_string())?;
        let file_watcher = ProjectFileWatcher::start(&root).map_err(|error| error.to_string())?;
        let git_discovery = discover_git_repository(&root);
        let git_metadata_watcher = git_discovery
            .root()
            .and_then(|_| GitMetadataWatcher::start(&root).ok());
        Ok(PreparedProjectRoot {
            identity: Self {
                generation,
                display_name: display_name(&root),
                root: root.clone(),
            },
            inspector: InspectorContextRuntime {
                generation,
                browse_root: root.clone(),
                git_discovery,
                file_index,
                file_watcher: Some(file_watcher),
                watchers_suspended: false,
                git_metadata_watcher,
            },
        })
    }
}

impl InspectorContextRuntime {
    fn placeholder(root: PathBuf) -> Self {
        Self {
            generation: RootGeneration::default(),
            browse_root: root,
            file_index: FileIndex::loading(0),
            file_watcher: None,
            watchers_suspended: false,
            git_metadata_watcher: None,
            git_discovery: GitRepositoryDiscovery::NotRepository,
        }
    }

    pub fn prepare(
        requested_root: PathBuf,
        generation: RootGeneration,
        watch: bool,
    ) -> Result<Self, String> {
        let browse_root = requested_root.canonicalize().map_err(|error| {
            format!(
                "Cannot inspect folder {}: {error}",
                requested_root.display()
            )
        })?;
        if !browse_root.is_dir() {
            return Err(format!(
                "Inspector path is not a directory: {}",
                browse_root.display()
            ));
        }
        let file_index =
            FileIndex::initial(&browse_root, generation.0).map_err(|error| error.to_string())?;
        let file_watcher = watch
            .then(|| ProjectFileWatcher::start(&browse_root))
            .transpose()
            .map_err(|error| error.to_string())?;
        let git_discovery = discover_git_repository(&browse_root);
        let git_metadata_watcher = git_discovery
            .root()
            .and_then(|_| GitMetadataWatcher::start(&browse_root).ok());
        Ok(Self {
            generation,
            git_discovery,
            browse_root,
            file_index,
            file_watcher,
            watchers_suspended: false,
            git_metadata_watcher,
        })
    }
}

pub enum InspectorContextRuntimeState {
    Ready(InspectorContextRuntime),
    Retargeting {
        generation: RootGeneration,
        requested_root: PathBuf,
        current: Box<InspectorContextRuntime>,
    },
    Error {
        current: Box<InspectorContextRuntime>,
        message: String,
    },
}

impl InspectorContextRuntimeState {
    fn runtime(&self) -> &InspectorContextRuntime {
        match self {
            Self::Ready(runtime) => runtime,
            Self::Retargeting { current, .. } | Self::Error { current, .. } => current,
        }
    }

    fn runtime_mut(&mut self) -> &mut InspectorContextRuntime {
        match self {
            Self::Ready(runtime) => runtime,
            Self::Retargeting { current, .. } | Self::Error { current, .. } => current,
        }
    }

    fn take_runtime(&mut self) -> InspectorContextRuntime {
        let placeholder = InspectorContextRuntime::placeholder(self.runtime().browse_root.clone());
        match std::mem::replace(self, Self::Ready(placeholder)) {
            Self::Ready(runtime) => runtime,
            Self::Retargeting { current, .. } | Self::Error { current, .. } => *current,
        }
    }
}

pub enum ProjectRootState {
    Ready(ProjectRootRuntime),
    Retargeting {
        generation: RootGeneration,
        requested_root: PathBuf,
        current: Box<ProjectRootRuntime>,
    },
    Error {
        current: Box<ProjectRootRuntime>,
        message: String,
    },
}

impl ProjectRootState {
    fn runtime(&self) -> &ProjectRootRuntime {
        match self {
            Self::Ready(runtime) => runtime,
            Self::Retargeting { current, .. } | Self::Error { current, .. } => current,
        }
    }

    fn runtime_mut(&mut self) -> &mut ProjectRootRuntime {
        match self {
            Self::Ready(runtime) => runtime,
            Self::Retargeting { current, .. } | Self::Error { current, .. } => current,
        }
    }

    fn take_runtime(&mut self) -> ProjectRootRuntime {
        let placeholder = ProjectRootRuntime::placeholder(self.runtime().root.clone());
        match std::mem::replace(self, Self::Ready(placeholder)) {
            Self::Ready(runtime) => runtime,
            Self::Retargeting { current, .. } | Self::Error { current, .. } => *current,
        }
    }
}

pub struct PtyTabRuntime {
    pub working_directory: PathBuf,
    pub engine: Arc<Mutex<TerminalEngine>>,
    pub events: Receiver<TerminalEvent>,
    pub view: TerminalTabViewState,
}

impl PtyTabRuntime {
    fn spawn(command: TerminalSpawnCommand, cwd: PathBuf, scrollback: usize) -> Result<Self> {
        let engine = TerminalEngine::spawn_with_options(TerminalSpawnOptions {
            command,
            cwd: cwd.clone(),
            scrollback,
        })
        .with_context(|| format!("failed to start terminal process in {}", cwd.display()))?;
        let events = engine.event_receiver();
        Ok(Self {
            working_directory: cwd,
            engine: Arc::new(Mutex::new(engine)),
            events,
            view: TerminalTabViewState::default(),
        })
    }

    pub fn spawn_shell(config: &CandidateConfig, cwd: PathBuf) -> Result<Self> {
        let shell = PathBuf::from(&config.shell);
        let command = if config.zsh_suggestions || config.prompt_editing {
            TerminalSpawnCommand::ShellWithOptions {
                shell,
                suggestions: config.zsh_suggestions,
                prompt_editing: config.prompt_editing,
            }
        } else {
            TerminalSpawnCommand::Shell(shell)
        };
        Self::spawn(command, cwd, config.scrollback)
    }

    pub fn spawn_program(
        executable: PathBuf,
        args: Vec<OsString>,
        env: Vec<(OsString, OsString)>,
        cwd: PathBuf,
        scrollback: usize,
    ) -> Result<Self> {
        Self::spawn(
            TerminalSpawnCommand::Program {
                executable,
                args,
                env,
            },
            cwd,
            scrollback,
        )
    }
}

pub struct TerminalTab {
    pub id: TabId,
    legacy_title: String,
    pub activity: TerminalTabActivity,
    pub runtime: PtyTabRuntime,
    process_exited: bool,
}

impl Deref for TerminalTab {
    type Target = PtyTabRuntime;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

impl DerefMut for TerminalTab {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.runtime
    }
}

pub type TerminalSelection = ultra_terminal_core::buffer::Span;

impl PtyTabRuntime {
    pub fn begin_selection(&mut self, start: (u16, u16), end: (u16, u16)) {
        self.view.selection = self
            .engine
            .lock()
            .ok()
            .map(|e| e.viewport().span(start, end));
    }
    pub fn extend_selection(&mut self, row: u16, col: u16) {
        if let Some(sel) = &mut self.view.selection
            && let Ok(e) = self.engine.lock()
        {
            sel.end = e.viewport().position(row, col);
        }
    }
    pub fn visible_span(&self) -> Option<TerminalSelection> {
        self.view
            .selection
            .filter(|s| s.start != s.end || self.view.pointer_capture.is_none())
    }
    pub fn has_selection(&self) -> bool {
        self.visible_span()
            .is_some_and(|s| self.engine.lock().is_ok_and(|e| e.viewport().contains(s)))
    }
    pub fn selected_text(&self) -> Option<String> {
        let sel = self.visible_span()?;
        self.engine.lock().ok()?.buffer_text(sel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalGeometry {
    pub rows: u16,
    pub cols: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalTabViewState {
    pub selection: Option<TerminalSelection>,
    pub last_geometry: Option<TerminalGeometry>,
    pub pointer_capture: Option<TerminalPointerCapture>,
    pub pending_application_motion: Option<TerminalMouseEvent>,
    pub last_application_motion: Option<TerminalMouseEvent>,
    pub motion_flush_scheduled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalMotionQueueResult {
    Duplicate,
    Pending,
    ScheduleFlush,
}

impl TerminalTabViewState {
    pub fn queue_application_motion(
        &mut self,
        event: TerminalMouseEvent,
    ) -> TerminalMotionQueueResult {
        if self.pending_application_motion == Some(event)
            || (self.pending_application_motion.is_none()
                && self.last_application_motion == Some(event))
        {
            return TerminalMotionQueueResult::Duplicate;
        }
        self.pending_application_motion = Some(event);
        if self.motion_flush_scheduled {
            TerminalMotionQueueResult::Pending
        } else {
            self.motion_flush_scheduled = true;
            TerminalMotionQueueResult::ScheduleFlush
        }
    }

    pub fn flush_application_motion(&mut self) -> Option<TerminalMouseEvent> {
        self.motion_flush_scheduled = false;
        let event = self.pending_application_motion.take();
        if let Some(event) = event {
            self.last_application_motion = Some(event);
        }
        event
    }

    pub fn reset_application_motion(&mut self) {
        self.pending_application_motion = None;
        self.last_application_motion = None;
        self.motion_flush_scheduled = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalPointerCapture {
    pub button: TerminalMouseButton,
    pub last_cell: TerminalCellPoint,
    pub kind: TerminalPointerCaptureKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalPointerCaptureKind {
    LocalSelection,
    Application,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalTabActivity {
    pub outcome: Option<(i32, std::time::Duration)>,
    pub output: Option<TerminalSelection>,
    pub previous: std::collections::VecDeque<TerminalSelection>,
    pub index: Option<usize>,
    pub unread: Option<Attention>,
    pub running_command: Option<CommandLabel>,
    outer_command: Option<CommandLabel>,
    osc_running: bool,
    pub last_from_osc: bool,
    pub last_command: Option<CommandLabel>,
    pub osc_title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLabel {
    pub concise: String,
    pub raw: String,
}

impl CommandLabel {
    pub fn from_raw(raw: impl Into<String>) -> Self {
        let raw = raw.into();
        Self {
            concise: concise_command(&raw),
            raw,
        }
    }
}

impl TerminalTab {
    fn spawn(
        id: TerminalTabId,
        legacy_title: String,
        cwd: PathBuf,
        config: &CandidateConfig,
    ) -> Result<Self> {
        let runtime = PtyTabRuntime::spawn_shell(config, cwd)?;
        Ok(Self {
            id,
            legacy_title,
            activity: TerminalTabActivity::default(),
            runtime,
            process_exited: false,
        })
    }

    pub fn is_running(&self) -> bool {
        !self.process_exited
    }

    pub fn has_active_process(&self) -> bool {
        self.is_running()
            && (self.activity.running_command.is_some()
                || self.activity.osc_running
                || self.activity.outer_command.is_some())
    }

    pub fn mark_process_exited(&mut self) {
        self.process_exited = true;
        self.activity.running_command = None;
        self.activity.outer_command = None;
        self.activity.osc_running = false;
    }

    pub fn display_title(&self) -> String {
        self.activity
            .running_command
            .as_ref()
            .or(self.activity.last_command.as_ref())
            .map(|command| command.concise.clone())
            .or_else(|| self.activity.osc_title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| compact_terminal_path(&self.working_directory))
    }

    pub fn title_tooltip(&self) -> String {
        self.activity
            .running_command
            .as_ref()
            .or(self.activity.last_command.as_ref())
            .map(|command| command.raw.clone())
            .or_else(|| self.activity.osc_title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| self.working_directory.display().to_string())
    }

    pub fn command_started(&mut self, raw: String) {
        self.activity.unread = None;
        self.activity.outcome = None;
        self.activity.outer_command = None;
        self.activity.osc_running = false;
        self.activity.running_command = Some(CommandLabel::from_raw(raw));
    }

    pub fn osc_command_started(&mut self, label: Option<String>) {
        let activity = &mut self.activity;
        activity.unread = None;
        activity.outcome = None;
        // Keep the outer SSH process alive for close confirmation between commands.
        if activity.outer_command.is_none() {
            activity.outer_command = activity.running_command.take();
        }
        activity.osc_running = true;
        activity.last_command = None;
        activity.running_command = label.map(CommandLabel::from_raw);
    }

    pub fn osc_command_finished(&mut self) {
        self.activity.osc_running = false;
        self.activity.last_from_osc = true;
        self.activity.last_command = self.activity.running_command.take();
    }

    pub fn command_finished(&mut self) {
        self.activity.osc_running = false;
        self.activity.last_from_osc = false;
        if let Some(outer) = self.activity.outer_command.take() {
            self.activity.running_command = Some(outer);
        }
        if let Some(command) = self.activity.running_command.take() {
            self.activity.last_command = Some(command);
        }
    }

    pub fn set_osc_title(&mut self, title: String) {
        self.activity.osc_title = (!title.trim().is_empty()).then_some(title);
    }

    pub fn persisted_legacy_title(&self) -> &str {
        &self.legacy_title
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentExitState {
    pub status: Option<i32>,
    pub message: Option<String>,
}

pub enum AgentRuntimeState {
    Running(PtyTabRuntime),
    Exited(AgentExitState),
    Dormant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Attention {
    Running,
    Done,
    Failed,
    Bell,
}
impl Attention {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Running => "▶",
            Self::Done => "✓",
            Self::Failed => "×",
            Self::Bell => "!",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Done => "Finished",
            Self::Failed => "Command failed",
            Self::Bell => "Needs attention",
        }
    }
    pub fn title(state: Option<Self>, title: String) -> String {
        state.map_or_else(|| title.clone(), |v| format!("{} {title}", v.symbol()))
    }
}
impl TerminalTab {
    pub fn attention(&self) -> Option<Attention> {
        self.activity.unread.or_else(|| {
            (self.is_running()
                && (self.activity.osc_running || self.activity.running_command.is_some()))
            .then_some(Attention::Running)
        })
    }
}
pub struct AgentTab {
    pub unread: Option<Attention>,
    pub id: AgentTabId,
    pub provider: AgentProviderId,
    pub session: Option<AgentSessionKey>,
    pub title: String,
    pub cwd: PathBuf,
    pub runtime: AgentRuntimeState,
    runtime_generation: u64,
    session_discovery_started_at_ms: Option<u64>,
}

impl AgentTab {
    pub fn allocate_id() -> AgentTabId {
        NEXT_AGENT_TAB_ID.fetch_add(1, Ordering::Relaxed)
    }

    pub fn dormant(
        provider: AgentProviderId,
        session: Option<AgentSessionKey>,
        title: String,
        cwd: PathBuf,
    ) -> Self {
        Self {
            id: Self::allocate_id(),
            unread: None,
            provider,
            session,
            title,
            cwd,
            runtime: AgentRuntimeState::Dormant,
            runtime_generation: 0,
            session_discovery_started_at_ms: None,
        }
    }

    pub fn launch(
        provider: AgentProviderId,
        title: String,
        launch: AgentLaunchSpec,
        scrollback: usize,
    ) -> Result<Self> {
        let session_discovery_started_at_ms =
            launch.pending_session.is_none().then(current_timestamp_ms);
        let runtime = PtyTabRuntime::spawn_program(
            launch.executable,
            launch.args,
            launch.env,
            launch.cwd.clone(),
            scrollback,
        )?;
        Ok(Self {
            id: Self::allocate_id(),
            unread: None,
            provider,
            session: launch.pending_session,
            title,
            cwd: launch.cwd,
            runtime: AgentRuntimeState::Running(runtime),
            runtime_generation: 1,
            session_discovery_started_at_ms,
        })
    }

    pub fn running_runtime(&self) -> Option<&PtyTabRuntime> {
        match &self.runtime {
            AgentRuntimeState::Running(runtime) => Some(runtime),
            AgentRuntimeState::Exited(_) | AgentRuntimeState::Dormant => None,
        }
    }

    pub fn running_runtime_mut(&mut self) -> Option<&mut PtyTabRuntime> {
        match &mut self.runtime {
            AgentRuntimeState::Running(runtime) => Some(runtime),
            AgentRuntimeState::Exited(_) | AgentRuntimeState::Dormant => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.runtime, AgentRuntimeState::Running(_))
    }

    pub fn session_discovery_started_at_ms(&self) -> Option<u64> {
        self.session_discovery_started_at_ms
    }

    pub fn runtime_generation(&self) -> u64 {
        self.runtime_generation
    }

    pub fn adopt_session_identity(&mut self, key: AgentSessionKey, title: String) -> bool {
        if self.session.is_some() || key.provider != self.provider {
            return false;
        }
        self.session = Some(key);
        if !title.trim().is_empty() {
            self.title = title;
        }
        self.session_discovery_started_at_ms = None;
        true
    }

    pub fn refresh_session_title(&mut self, key: &AgentSessionKey, title: &str) -> bool {
        if self.session.as_ref() != Some(key) || title.trim().is_empty() || self.title == title {
            return false;
        }
        self.title = title.to_owned();
        true
    }

    pub fn resume(&mut self, launch: AgentLaunchSpec, scrollback: usize) -> Result<()> {
        let session_discovery_started_at_ms =
            (self.session.is_none() && launch.pending_session.is_none()).then(current_timestamp_ms);
        let runtime = PtyTabRuntime::spawn_program(
            launch.executable,
            launch.args,
            launch.env,
            launch.cwd.clone(),
            scrollback,
        )?;
        self.cwd = launch.cwd;
        if launch.pending_session.is_some() {
            self.session = launch.pending_session;
        }
        self.runtime_generation = self.runtime_generation.wrapping_add(1).max(1);
        self.session_discovery_started_at_ms = session_discovery_started_at_ms;
        self.runtime = AgentRuntimeState::Running(runtime);
        Ok(())
    }

    pub fn mark_exited(&mut self, status: Option<i32>, message: Option<String>) {
        self.runtime = AgentRuntimeState::Exited(AgentExitState { status, message });
    }
}

fn current_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn concise_command(raw: &str) -> String {
    let words = shell_words::split(raw).unwrap_or_else(|_| {
        raw.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    let mut words = words.into_iter().peekable();
    while words
        .peek()
        .is_some_and(|word| is_environment_assignment(word))
    {
        words.next();
    }
    while words.peek().is_some_and(|word| {
        matches!(
            word.as_str(),
            "command" | "builtin" | "env" | "exec" | "noglob" | "sudo" | "time"
        )
    }) {
        words.next();
        while words.peek().is_some_and(|word| word.starts_with('-')) {
            words.next();
        }
        while words
            .peek()
            .is_some_and(|word| is_environment_assignment(word))
        {
            words.next();
        }
    }
    let Some(executable) = words.next() else {
        return raw.trim().to_owned();
    };
    let executable = Path::new(&executable)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&executable)
        .to_owned();
    let mut concise = vec![executable];
    for word in words.filter(|word| !word.starts_with('-')).take(2) {
        concise.push(word);
    }
    concise.join(" ")
}

fn is_environment_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .all(|character| character == '_' || character.is_ascii_alphanumeric())
        && name
            .chars()
            .next()
            .is_some_and(|character| character == '_' || character.is_ascii_alphabetic())
}

fn compact_terminal_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home
        && let Ok(relative) = path.strip_prefix(home)
    {
        if relative.as_os_str().is_empty() {
            return "~".to_owned();
        }
        return format!("~/{}", relative.display());
    }
    path.display().to_string()
}

pub struct ProjectServices {
    pub root_state: ProjectRootState,
    pub inspector_context: InspectorContextRuntimeState,
    pub git: GitRepositoryService,
    pub documents: DocumentStore,
    pub agent_sessions: AgentSessionRegistry,
    pub previews: PreviewRegistry,
}

pub struct WorkspaceTabEntry {
    pub id: WorkspaceTabId,
    pub content: WorkspaceTab,
}

pub enum WorkspaceTab {
    Terminal(TerminalTab),
    Editor(EditorViewId),
    Agent(AgentTab),
    Preview(PreviewViewId),
}

impl WorkspaceTab {
    pub fn terminal(&self) -> Option<&TerminalTab> {
        match self {
            Self::Terminal(tab) => Some(tab),
            Self::Editor(_) | Self::Agent(_) | Self::Preview(_) => None,
        }
    }

    pub fn terminal_mut(&mut self) -> Option<&mut TerminalTab> {
        match self {
            Self::Terminal(tab) => Some(tab),
            Self::Editor(_) | Self::Agent(_) | Self::Preview(_) => None,
        }
    }

    pub const fn editor_view_id(&self) -> Option<EditorViewId> {
        match self {
            Self::Terminal(_) => None,
            Self::Editor(view_id) => Some(*view_id),
            Self::Agent(_) | Self::Preview(_) => None,
        }
    }

    pub fn agent(&self) -> Option<&AgentTab> {
        match self {
            Self::Agent(tab) => Some(tab),
            Self::Terminal(_) | Self::Editor(_) | Self::Preview(_) => None,
        }
    }

    pub fn agent_mut(&mut self) -> Option<&mut AgentTab> {
        match self {
            Self::Agent(tab) => Some(tab),
            Self::Terminal(_) | Self::Editor(_) | Self::Preview(_) => None,
        }
    }

    pub const fn preview_view_id(&self) -> Option<PreviewViewId> {
        match self {
            Self::Preview(view_id) => Some(*view_id),
            Self::Terminal(_) | Self::Editor(_) | Self::Agent(_) => None,
        }
    }
}

impl WorkspaceTabId {
    pub fn allocate() -> Self {
        Self(NEXT_WORKSPACE_TAB_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub fn reserve_after(id: Self) {
        let next = id.0.saturating_add(1);
        let _ =
            NEXT_WORKSPACE_TAB_ID.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                (current < next).then_some(next)
            });
    }
}

pub struct PaneWorkspace {
    pub tabs: Vec<WorkspaceTabEntry>,
    pub active_tab_id: Option<WorkspaceTabId>,
    pub presentation: PaneWorkspacePresentation,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneWorkspacePresentation {
    pub tab_navigator_open: bool,
}

#[derive(Clone, Debug)]
pub enum PaneWorkspaceMessage {
    SelectTab(TerminalTabId),
    CloseTab(TerminalTabId),
    SelectWorkspaceTab(WorkspaceTabId),
    CloseWorkspaceTab(WorkspaceTabId),
    ConfirmCloseWorkspaceTab(WorkspaceTabId),
    AddTab,
    ToggleNavigator,
    DismissNavigator,
    Canvas(TerminalTabId, TerminalCanvasMessage),
    FlushMouseMotion(TerminalTabId),
    AgentCanvas(AgentTabId, TerminalCanvasMessage),
    FlushAgentMouseMotion(AgentTabId),
    ResumeAgent(AgentTabId),
}

impl PaneWorkspace {
    pub fn spawn_initial(
        next_tab_id: &mut TerminalTabId,
        cwd: PathBuf,
        config: &CandidateConfig,
    ) -> Result<Self> {
        let id = *next_tab_id;
        *next_tab_id = next_tab_id.saturating_add(1);
        let workspace_tab_id = WorkspaceTabId::allocate();
        Ok(Self {
            tabs: vec![WorkspaceTabEntry {
                id: workspace_tab_id,
                content: WorkspaceTab::Terminal(TerminalTab::spawn(
                    id,
                    "shell".to_owned(),
                    cwd,
                    config,
                )?),
            }],
            active_tab_id: Some(workspace_tab_id),
            presentation: PaneWorkspacePresentation::default(),
        })
    }

    pub fn active_index(&self) -> Option<usize> {
        let active_tab_id = self.active_tab_id?;
        self.tabs.iter().position(|tab| tab.id == active_tab_id)
    }

    pub fn active_workspace_tab(&self) -> Option<&WorkspaceTabEntry> {
        self.active_index().and_then(|index| self.tabs.get(index))
    }

    pub fn active_workspace_tab_mut(&mut self) -> Option<&mut WorkspaceTabEntry> {
        let index = self.active_index()?;
        self.tabs.get_mut(index)
    }

    pub fn active_tab(&self) -> Option<&TerminalTab> {
        self.preferred_terminal_tab()
    }

    pub fn active_terminal_tab(&self) -> Option<&TerminalTab> {
        self.active_workspace_tab()?.content.terminal()
    }

    pub fn preferred_terminal_tab(&self) -> Option<&TerminalTab> {
        self.active_terminal_tab()
            .or_else(|| self.terminal_tabs().next())
    }

    pub fn active_editor_view_id(&self) -> Option<EditorViewId> {
        self.active_workspace_tab()
            .and_then(|entry| entry.content.editor_view_id())
    }

    pub fn tab(&self, tab_id: TerminalTabId) -> Option<&TerminalTab> {
        self.tabs
            .iter()
            .filter_map(|entry| entry.content.terminal())
            .find(|tab| tab.id == tab_id)
    }

    pub fn tab_mut(&mut self, tab_id: TerminalTabId) -> Option<&mut TerminalTab> {
        self.tabs
            .iter_mut()
            .filter_map(|entry| entry.content.terminal_mut())
            .find(|tab| tab.id == tab_id)
    }

    pub fn workspace_tab(&self, tab_id: WorkspaceTabId) -> Option<&WorkspaceTabEntry> {
        self.tabs.iter().find(|entry| entry.id == tab_id)
    }

    pub fn workspace_tab_mut(&mut self, tab_id: WorkspaceTabId) -> Option<&mut WorkspaceTabEntry> {
        self.tabs.iter_mut().find(|entry| entry.id == tab_id)
    }

    pub fn workspace_tab_id_for_terminal(
        &self,
        terminal_tab_id: TerminalTabId,
    ) -> Option<WorkspaceTabId> {
        self.tabs.iter().find_map(|entry| {
            (entry.content.terminal().map(|tab| tab.id) == Some(terminal_tab_id))
                .then_some(entry.id)
        })
    }

    pub fn workspace_tab_id_for_editor(&self, view_id: EditorViewId) -> Option<WorkspaceTabId> {
        self.tabs
            .iter()
            .find_map(|entry| (entry.content.editor_view_id() == Some(view_id)).then_some(entry.id))
    }

    pub fn workspace_tab_id_for_agent(&self, agent_tab_id: AgentTabId) -> Option<WorkspaceTabId> {
        self.tabs.iter().find_map(|entry| {
            (entry.content.agent().map(|tab| tab.id) == Some(agent_tab_id)).then_some(entry.id)
        })
    }

    pub fn workspace_tab_id_for_preview(
        &self,
        preview_view_id: PreviewViewId,
    ) -> Option<WorkspaceTabId> {
        self.tabs.iter().find_map(|entry| {
            (entry.content.preview_view_id() == Some(preview_view_id)).then_some(entry.id)
        })
    }

    pub fn terminal_tabs(&self) -> impl Iterator<Item = &TerminalTab> {
        self.tabs
            .iter()
            .filter_map(|entry| entry.content.terminal())
    }

    pub fn terminal_tabs_mut(&mut self) -> impl Iterator<Item = &mut TerminalTab> {
        self.tabs
            .iter_mut()
            .filter_map(|entry| entry.content.terminal_mut())
    }

    pub fn editor_view_ids(&self) -> impl Iterator<Item = EditorViewId> + '_ {
        self.tabs
            .iter()
            .filter_map(|entry| entry.content.editor_view_id())
    }

    pub fn agent_tabs(&self) -> impl Iterator<Item = &AgentTab> {
        self.tabs.iter().filter_map(|entry| entry.content.agent())
    }

    pub fn agent_tabs_mut(&mut self) -> impl Iterator<Item = &mut AgentTab> {
        self.tabs
            .iter_mut()
            .filter_map(|entry| entry.content.agent_mut())
    }

    pub fn agent_tab(&self, agent_tab_id: AgentTabId) -> Option<&AgentTab> {
        self.agent_tabs().find(|tab| tab.id == agent_tab_id)
    }

    pub fn agent_tab_mut(&mut self, agent_tab_id: AgentTabId) -> Option<&mut AgentTab> {
        self.agent_tabs_mut().find(|tab| tab.id == agent_tab_id)
    }

    pub fn terminal_count(&self) -> usize {
        self.terminal_tabs().count()
    }

    pub fn select_workspace_tab(&mut self, tab_id: WorkspaceTabId) -> bool {
        if self.tabs.iter().any(|entry| entry.id == tab_id) {
            self.active_tab_id = Some(tab_id);
            true
        } else {
            false
        }
    }

    pub fn open_editor(&mut self, view_id: EditorViewId) -> WorkspaceTabId {
        if let Some(entry) = self
            .tabs
            .iter()
            .find(|entry| entry.content.editor_view_id() == Some(view_id))
        {
            self.active_tab_id = Some(entry.id);
            return entry.id;
        }
        let id = WorkspaceTabId::allocate();
        self.tabs.push(WorkspaceTabEntry {
            id,
            content: WorkspaceTab::Editor(view_id),
        });
        self.active_tab_id = Some(id);
        id
    }

    pub fn open_preview(&mut self, view_id: PreviewViewId) -> WorkspaceTabId {
        if let Some(entry) = self
            .tabs
            .iter()
            .find(|entry| entry.content.preview_view_id() == Some(view_id))
        {
            self.active_tab_id = Some(entry.id);
            return entry.id;
        }
        let id = WorkspaceTabId::allocate();
        self.tabs.push(WorkspaceTabEntry {
            id,
            content: WorkspaceTab::Preview(view_id),
        });
        self.active_tab_id = Some(id);
        id
    }

    pub fn add_restored_preview(
        &mut self,
        workspace_tab_id: WorkspaceTabId,
        view_id: PreviewViewId,
    ) -> Result<()> {
        if self.workspace_tab(workspace_tab_id).is_some() {
            anyhow::bail!("duplicate workspace tab identity {}", workspace_tab_id.0);
        }
        WorkspaceTabId::reserve_after(workspace_tab_id);
        self.tabs.push(WorkspaceTabEntry {
            id: workspace_tab_id,
            content: WorkspaceTab::Preview(view_id),
        });
        if self.active_tab_id.is_none() {
            self.active_tab_id = Some(workspace_tab_id);
        }
        Ok(())
    }

    pub fn add_agent(&mut self, tab: AgentTab) -> WorkspaceTabId {
        if let Some(session) = &tab.session
            && let Some(existing) = self.tabs.iter().find(|entry| {
                entry
                    .content
                    .agent()
                    .and_then(|candidate| candidate.session.as_ref())
                    == Some(session)
            })
        {
            self.active_tab_id = Some(existing.id);
            return existing.id;
        }
        let id = WorkspaceTabId::allocate();
        self.tabs.push(WorkspaceTabEntry {
            id,
            content: WorkspaceTab::Agent(tab),
        });
        self.active_tab_id = Some(id);
        id
    }

    pub fn add_restored_agent(
        &mut self,
        workspace_tab_id: WorkspaceTabId,
        tab: AgentTab,
    ) -> Result<()> {
        if self.workspace_tab(workspace_tab_id).is_some() {
            anyhow::bail!("duplicate workspace tab identity {}", workspace_tab_id.0);
        }
        WorkspaceTabId::reserve_after(workspace_tab_id);
        self.tabs.push(WorkspaceTabEntry {
            id: workspace_tab_id,
            content: WorkspaceTab::Agent(tab),
        });
        if self.active_tab_id.is_none() {
            self.active_tab_id = Some(workspace_tab_id);
        }
        Ok(())
    }

    pub fn add_tab(
        &mut self,
        next_tab_id: &mut TerminalTabId,
        fallback_cwd: &Path,
        config: &CandidateConfig,
    ) -> Result<TerminalTabId> {
        let cwd = self
            .active_terminal_tab()
            .map(|tab| tab.working_directory.clone())
            .unwrap_or_else(|| fallback_cwd.to_path_buf());
        self.add_tab_at(next_tab_id, cwd, config)
    }

    pub fn add_ssh(
        &mut self,
        next_tab_id: &mut TerminalTabId,
        host: String,
        scrollback: usize,
    ) -> Result<TerminalTabId> {
        anyhow::ensure!(
            !host.is_empty()
                && !host.starts_with('-')
                && host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
            "Invalid SSH alias"
        );
        let id = *next_tab_id;
        let cwd = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("Home directory unavailable"))?;
        let runtime = PtyTabRuntime::spawn_program(
            "/usr/bin/ssh".into(),
            vec!["--".into(), host.clone().into()],
            vec![],
            cwd,
            scrollback,
        )?;
        let mut tab = TerminalTab {
            id,
            legacy_title: host.clone(),
            runtime,
            activity: Default::default(),
            process_exited: false,
        };
        tab.command_started(format!("ssh {host}"));
        *next_tab_id = next_tab_id.saturating_add(1);
        let entry = WorkspaceTabId::allocate();
        self.tabs.push(WorkspaceTabEntry {
            id: entry,
            content: WorkspaceTab::Terminal(tab),
        });
        self.active_tab_id = Some(entry);
        Ok(id)
    }

    pub fn add_tab_at(
        &mut self,
        next_tab_id: &mut TerminalTabId,
        cwd: PathBuf,
        config: &CandidateConfig,
    ) -> Result<TerminalTabId> {
        let id = *next_tab_id;
        *next_tab_id = next_tab_id.saturating_add(1);
        let legacy_title = if self.terminal_count() == 0 {
            "shell".to_owned()
        } else {
            format!("shell {}", self.terminal_count() + 1)
        };
        let workspace_tab_id = WorkspaceTabId::allocate();
        self.tabs.push(WorkspaceTabEntry {
            id: workspace_tab_id,
            content: WorkspaceTab::Terminal(TerminalTab::spawn(id, legacy_title, cwd, config)?),
        });
        self.active_tab_id = Some(workspace_tab_id);
        Ok(id)
    }

    pub fn add_restored_tab(
        &mut self,
        id: TerminalTabId,
        legacy_title: String,
        cwd: PathBuf,
        config: &CandidateConfig,
    ) -> Result<()> {
        if self.tab(id).is_some() {
            anyhow::bail!("duplicate terminal tab identity {id}");
        }
        let workspace_tab_id = WorkspaceTabId::allocate();
        self.add_restored_workspace_tab(id, workspace_tab_id, legacy_title, cwd, config)
    }

    pub fn add_restored_workspace_tab(
        &mut self,
        id: TerminalTabId,
        workspace_tab_id: WorkspaceTabId,
        legacy_title: String,
        cwd: PathBuf,
        config: &CandidateConfig,
    ) -> Result<()> {
        if self.tab(id).is_some() {
            anyhow::bail!("duplicate terminal tab identity {id}");
        }
        if self.workspace_tab(workspace_tab_id).is_some() {
            anyhow::bail!("duplicate workspace tab identity {}", workspace_tab_id.0);
        }
        WorkspaceTabId::reserve_after(workspace_tab_id);
        self.tabs.push(WorkspaceTabEntry {
            id: workspace_tab_id,
            content: WorkspaceTab::Terminal(TerminalTab::spawn(id, legacy_title, cwd, config)?),
        });
        if self.active_tab_id.is_none() {
            self.active_tab_id = Some(workspace_tab_id);
        }
        Ok(())
    }

    pub fn select_tab(&mut self, tab_id: TerminalTabId) -> bool {
        self.workspace_tab_id_for_terminal(tab_id)
            .is_some_and(|workspace_tab_id| self.select_workspace_tab(workspace_tab_id))
    }

    pub fn close_tab(&mut self, tab_id: TerminalTabId) -> bool {
        self.workspace_tab_id_for_terminal(tab_id)
            .and_then(|workspace_tab_id| self.close_workspace_tab(workspace_tab_id))
            .is_some()
    }

    pub fn close_workspace_tab(&mut self, tab_id: WorkspaceTabId) -> Option<WorkspaceTabEntry> {
        let index = self.tabs.iter().position(|tab| tab.id == tab_id)?;
        let was_active = self.active_tab_id == Some(tab_id);
        let removed = self.tabs.remove(index);
        if was_active {
            self.active_tab_id = self
                .tabs
                .get(index.min(self.tabs.len().saturating_sub(1)))
                .map(|entry| entry.id);
        }
        Some(removed)
    }

    pub fn can_close_tab(&self, tab_id: TerminalTabId) -> bool {
        self.tab(tab_id).is_some()
    }

    pub fn remove_workspace_tab(
        &mut self,
        tab_id: WorkspaceTabId,
    ) -> Option<(usize, WorkspaceTabEntry)> {
        let index = self.tabs.iter().position(|entry| entry.id == tab_id)?;
        let was_active = self.active_tab_id == Some(tab_id);
        let entry = self.tabs.remove(index);
        if was_active {
            self.active_tab_id = self
                .tabs
                .get(index.min(self.tabs.len().saturating_sub(1)))
                .map(|entry| entry.id);
        }
        Some((index, entry))
    }

    pub fn insert_workspace_tab(&mut self, index: usize, entry: WorkspaceTabEntry) {
        let index = index.min(self.tabs.len());
        self.active_tab_id = Some(entry.id);
        self.tabs.insert(index, entry);
    }

    pub fn clear_pointer_captures(&mut self) {
        for tab in self.terminal_tabs_mut() {
            tab.view.pointer_capture = None;
            tab.view.reset_application_motion();
        }
    }

    pub fn active_working_directory(&self) -> Option<&Path> {
        self.preferred_terminal_tab()
            .map(|tab| tab.working_directory.as_path())
    }
}

pub struct PrimaryPanePersistenceAdapter;

impl PrimaryPanePersistenceAdapter {
    pub fn restore(
        state: &PersistedProject,
        root: &Path,
        next_tab_id: &mut TerminalTabId,
        config: &CandidateConfig,
        warnings: &mut Vec<String>,
    ) -> Result<PaneWorkspace> {
        let mut terminal = if let Some(first) = state.tabs.first() {
            let cwd = restored_terminal_cwd(&first.working_directory, root);
            let mut terminal = PaneWorkspace {
                tabs: Vec::new(),
                active_tab_id: None,
                presentation: PaneWorkspacePresentation::default(),
            };
            terminal.add_restored_tab(first.id, first.title.clone(), cwd, config)?;
            *next_tab_id = (*next_tab_id).max(first.id.saturating_add(1));
            terminal
        } else {
            PaneWorkspace::spawn_initial(next_tab_id, root.to_path_buf(), config)?
        };

        for tab in state.tabs.iter().skip(1) {
            let cwd = restored_terminal_cwd(&tab.working_directory, root);
            match terminal.add_restored_tab(tab.id, tab.title.clone(), cwd, config) {
                Ok(()) => *next_tab_id = (*next_tab_id).max(tab.id.saturating_add(1)),
                Err(error) => warnings.push(error.to_string()),
            }
        }
        if !terminal.select_tab(state.active_tab_id) {
            let first_terminal = terminal
                .terminal_tabs()
                .next()
                .and_then(|tab| terminal.workspace_tab_id_for_terminal(tab.id))
                .expect("restored primary pane must retain one terminal");
            terminal.active_tab_id = Some(first_terminal);
        }
        Ok(terminal)
    }

    pub fn active_tab_id(terminal: &PaneWorkspace) -> Option<TerminalTabId> {
        terminal.preferred_terminal_tab().map(|tab| tab.id)
    }
}

struct RestoredGeneralWorkbench {
    primary_id: WorkspacePaneId,
    primary: PaneWorkspace,
    additional: Vec<(WorkspacePaneId, PaneWorkspace)>,
    layout: WorkspaceLayoutNode,
    active_pane: WorkspacePaneId,
    editor_views: EditorViewRegistry,
}

pub struct PersistedWorkbenchPersistenceAdapter;

impl PersistedWorkbenchPersistenceAdapter {
    fn restore(
        state: &PersistedProjectWorkbench,
        root: &Path,
        next_tab_id: &mut TerminalTabId,
        config: &CandidateConfig,
        documents: &mut DocumentStore,
        previews: &mut PreviewRegistry,
        allowed_preview_roots: &[PathBuf],
        warnings: &mut Vec<String>,
    ) -> Result<RestoredGeneralWorkbench> {
        let mut editor_views = EditorViewRegistry::default();
        let mut panes = Vec::new();
        for persisted_pane in &state.panes {
            let persisted_active_tab_id = persisted_pane.active_tab_id;
            let mut workspace = PaneWorkspace {
                tabs: Vec::new(),
                active_tab_id: persisted_active_tab_id,
                presentation: PaneWorkspacePresentation::default(),
            };
            for persisted_tab in &persisted_pane.tabs {
                WorkspaceTabId::reserve_after(persisted_tab.id);
                match &persisted_tab.content {
                    PersistedWorkspaceTab::Terminal(tab) => {
                        let cwd = restored_terminal_cwd(&tab.working_directory, root);
                        match workspace.add_restored_workspace_tab(
                            tab.id,
                            persisted_tab.id,
                            tab.title.clone(),
                            cwd,
                            config,
                        ) {
                            Ok(()) => {
                                *next_tab_id = (*next_tab_id).max(tab.id.saturating_add(1));
                            }
                            Err(error) => warnings.push(format!(
                                "could not restore terminal tab {}: {error}",
                                tab.id
                            )),
                        }
                    }
                    PersistedWorkspaceTab::Editor(view) => {
                        match Self::restore_editor_view(documents, &mut editor_views, view) {
                            Ok(view_id) => workspace.tabs.push(WorkspaceTabEntry {
                                id: persisted_tab.id,
                                content: WorkspaceTab::Editor(view_id),
                            }),
                            Err(error) => warnings.push(format!(
                                "could not restore editor view {} for {}: {error}",
                                view.view_id.0,
                                view.document_path.display()
                            )),
                        }
                    }
                    PersistedWorkspaceTab::Agent(tab) => {
                        let provider = AgentProviderId::new(tab.provider.clone());
                        let session =
                            tab.native_session_id
                                .as_ref()
                                .map(|native_id| AgentSessionKey {
                                    provider: provider.clone(),
                                    native_id: native_id.clone(),
                                });
                        let agent = AgentTab::dormant(
                            provider,
                            session,
                            tab.title.clone(),
                            restored_terminal_cwd(&tab.working_directory, root),
                        );
                        if let Err(error) = workspace.add_restored_agent(persisted_tab.id, agent) {
                            warnings.push(format!(
                                "could not restore Agent tab {}: {error}",
                                tab.title
                            ));
                        }
                    }
                    PersistedWorkspaceTab::Preview(view) => {
                        match revalidate_persisted_location(&view.location, allowed_preview_roots) {
                            Ok(location) => {
                                let preview = PreviewViewState::restore(
                                    view.view_id,
                                    location,
                                    Some(view.title.clone()),
                                );
                                previews.insert(preview);
                                if let Err(error) =
                                    workspace.add_restored_preview(persisted_tab.id, view.view_id)
                                {
                                    warnings.push(format!(
                                        "could not restore Preview tab {}: {error}",
                                        view.title
                                    ));
                                }
                            }
                            Err(error) => warnings
                                .push(format!("could not restore Preview {}: {error}", view.title)),
                        }
                    }
                }
            }
            workspace.active_tab_id = workspace
                .active_tab_id
                .filter(|active_tab_id| workspace.tabs.iter().any(|tab| tab.id == *active_tab_id))
                .or_else(|| workspace.tabs.first().map(|tab| tab.id));
            panes.push((persisted_pane.id, workspace));
        }
        let primary_index = panes
            .iter()
            .position(|(pane_id, _)| *pane_id == state.primary_general_pane_id)
            .ok_or_else(|| anyhow::anyhow!("persisted primary general pane is missing"))?;
        let (_, primary) = panes.remove(primary_index);
        Ok(RestoredGeneralWorkbench {
            primary_id: state.primary_general_pane_id,
            primary,
            additional: panes,
            layout: (&state.general_layout).into(),
            active_pane: state.active_pane_id,
            editor_views,
        })
    }

    fn restore_editor_view(
        documents: &mut DocumentStore,
        editor_views: &mut EditorViewRegistry,
        view: &PersistedEditorView,
    ) -> Result<EditorViewId> {
        let document_root = view
            .document_path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("persisted editor path has no parent"))?;
        let document_id = documents
            .restore_path(document_root, &view.document_path, view.document_id)
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        let selection = view.language_override.clone().unwrap_or_default();
        let effective = documents
            .set_language_selection(document_id, selection)
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        let syntax = documents
            .document(document_id)
            .map(EditorDocument::editor_syntax)
            .unwrap_or_else(|| SyntaxId(effective.definition.syntax));
        editor_views
            .restore_view(
                documents,
                view.view_id,
                document_id,
                CodeSurfaceConfig {
                    wrap_mode: WrapMode::from_enabled(view.wrap),
                    syntax,
                    ..CodeSurfaceConfig::default()
                },
                (view.cursor_line, view.cursor_column),
                view.viewport_scroll,
                view.markdown_presentation,
                view.markdown_preview_scroll,
            )
            .map_err(|error| anyhow::anyhow!("{error:?}"))
    }
}

/// Temporary source-compatibility alias removed after packaged Layer 7B
/// approval. Runtime persistence already routes through the pane adapter.
fn restored_terminal_cwd(cwd: &Path, root: &Path) -> PathBuf {
    cwd.canonicalize()
        .ok()
        .filter(|path| path.is_dir())
        .unwrap_or_else(|| root.to_path_buf())
}

pub struct InspectorWorkspace {
    pub id: InspectorInstanceId,
    pub mode: InspectorMode,
    pub context: InspectorContextState,
    pub utility_intent: InspectorUtilityIntent,
    pub presentation: InspectorWorkspacePresentation,
    pub agent_sessions: AgentSessionsPresentation,
    pub files: FilesState,
    pub git: GitWorkspaceState,
    pub previews: InspectorPreviewState,
}

impl InspectorWorkspace {
    /// Selects an Inspector-owned editor and transfers the shared content
    /// surface back to Files in one domain operation.
    ///
    /// The content-tab strip spans both Files and Previews, so selecting only
    /// the editor ID leaves a previously active native Preview painted above
    /// the editor. Keeping the mode transition here makes the tab selection
    /// and surface ownership atomic for every caller.
    pub fn select_editor_view(&mut self, view_id: EditorViewId) -> bool {
        if !self.files.select_shared_editor_view(view_id) {
            return false;
        }
        self.mode = InspectorMode::Files;
        self.presentation.tab_navigator_open = false;
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentSessionTarget {
    Open(AgentTabScope),
    Catalog(AgentSessionKey),
}

impl AgentSessionTarget {
    pub fn persisted_key(&self, project: &Project) -> Option<AgentSessionKey> {
        match self {
            Self::Catalog(key) => Some(key.clone()),
            Self::Open(scope) => project
                .general_at(scope.workspace)?
                .agent_tab(scope.agent_tab_id)?
                .session
                .clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentSessionStatus {
    Running,
    Exited,
    Dormant,
    Resumable,
    PendingIdentity,
    Unavailable,
    Stale,
}

impl AgentSessionStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Exited => "Exited",
            Self::Dormant => "Dormant",
            Self::Resumable => "Resumable",
            Self::PendingIdentity => "Pending identity",
            Self::Unavailable => "Unavailable",
            Self::Stale => "Stale",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AgentSessionDetailsProjection {
    pub target: AgentSessionTarget,
    pub provider: AgentProviderDescriptor,
    pub title: String,
    pub status: AgentSessionStatus,
    pub model: Option<String>,
    pub cwd: PathBuf,
    pub repository: Option<AgentRepositoryContext>,
    pub pane_location: Option<PaneWorkspaceScope>,
    pub created_at_ms: Option<u64>,
    pub updated_at_ms: Option<u64>,
    pub native_id: Option<String>,
    pub capabilities: AgentProviderCapabilities,
}

impl AgentSessionDetailsProjection {
    pub fn checkout_label(&self) -> Option<String> {
        self.repository
            .as_ref()
            .map(|repository| match &repository.checkout {
                AgentCheckoutKind::MainCheckout => "Main checkout".to_owned(),
                AgentCheckoutKind::LinkedWorktree { common_root } => {
                    format!("Linked worktree · {}", common_root.display())
                }
            })
    }
}

#[derive(Clone, Debug, Default)]
pub struct AgentSessionsPresentation {
    pub query: String,
    pub selected_target: Option<AgentSessionTarget>,
    pub selected_session: Option<AgentSessionKey>,
    pub expanded_providers: HashSet<AgentProviderId>,
    pub provider_expansion_initialized: bool,
    pub new_session_menu_open: bool,
    pub action_menu_target: Option<AgentSessionTarget>,
}

impl AgentSessionsPresentation {
    pub fn action_menu_open_for(&self, target: &AgentSessionTarget) -> bool {
        self.action_menu_target.as_ref() == Some(target)
    }

    pub fn toggle_action_menu(&mut self, target: AgentSessionTarget) {
        self.new_session_menu_open = false;
        if self.action_menu_open_for(&target) {
            self.action_menu_target = None;
        } else {
            self.action_menu_target = Some(target);
        }
    }

    pub fn dismiss_action_menu(&mut self) {
        self.action_menu_target = None;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InspectorWorkspacePresentation {
    pub tab_navigator_open: bool,
    pub scope_menu_open: bool,
    pub utility_reveal: InspectorUtilityRevealState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorPanePlacement {
    pub intent: InspectorIntent,
    pub preferred_fraction: f32,
}

impl Default for InspectorPanePlacement {
    fn default() -> Self {
        Self {
            intent: InspectorIntent::Closed,
            preferred_fraction: 0.5,
        }
    }
}

pub struct PrimaryInspectorPersistenceAdapter;

impl PrimaryInspectorPersistenceAdapter {
    pub fn restore_placement(
        state: &PersistedProject,
        legacy_inspector_visible: bool,
    ) -> InspectorPanePlacement {
        InspectorPanePlacement {
            intent: state
                .inspector_intent
                .unwrap_or(if legacy_inspector_visible {
                    InspectorIntent::Open
                } else {
                    InspectorIntent::Closed
                }),
            preferred_fraction: if state.preferred_inspector_fraction.is_finite() {
                state.preferred_inspector_fraction.clamp(0.35, 0.65)
            } else {
                0.5
            },
        }
    }

    pub fn primary(project: &Project) -> (&InspectorWorkspace, InspectorPanePlacement) {
        let scope = project.inspector_scope();
        (
            project
                .inspector_at(scope)
                .expect("primary Inspector persistence scope must remain live"),
            project.inspector_placement(),
        )
    }
}

pub enum WorkspacePane {
    General(PaneWorkspace),
    Inspector(InspectorWorkspace),
}

pub struct ProjectWorkbench {
    pub panes: HashMap<WorkspacePaneId, WorkspacePane>,
    pub layout: WorkspaceLayoutNode,
    pub active_pane: WorkspacePaneId,
    pub editor_views: EditorViewRegistry,
    primary_general: WorkspacePaneId,
    primary_inspector: WorkspacePaneId,
    inspector_placement: InspectorPanePlacement,
    next_pane_id: u64,
}

impl ProjectWorkbench {
    const PRIMARY_GENERAL: WorkspacePaneId = WorkspacePaneId(1);
    const PRIMARY_INSPECTOR: WorkspacePaneId = WorkspacePaneId(2);

    pub fn new(
        general: PaneWorkspace,
        inspector: InspectorWorkspace,
        inspector_placement: InspectorPanePlacement,
    ) -> Self {
        let mut panes = HashMap::new();
        panes.insert(Self::PRIMARY_GENERAL, WorkspacePane::General(general));
        panes.insert(Self::PRIMARY_INSPECTOR, WorkspacePane::Inspector(inspector));
        Self {
            panes,
            layout: WorkspaceLayoutNode::Leaf(Self::PRIMARY_GENERAL),
            active_pane: Self::PRIMARY_GENERAL,
            editor_views: EditorViewRegistry::default(),
            primary_general: Self::PRIMARY_GENERAL,
            primary_inspector: Self::PRIMARY_INSPECTOR,
            inspector_placement,
            next_pane_id: Self::PRIMARY_INSPECTOR.0.saturating_add(1),
        }
    }

    fn restore(
        general: RestoredGeneralWorkbench,
        inspector: InspectorWorkspace,
        inspector_placement: InspectorPanePlacement,
    ) -> Result<Self> {
        let mut panes = HashMap::new();
        panes.insert(general.primary_id, WorkspacePane::General(general.primary));
        panes.insert(Self::PRIMARY_INSPECTOR, WorkspacePane::Inspector(inspector));
        let mut workbench = Self {
            panes,
            layout: WorkspaceLayoutNode::Leaf(general.primary_id),
            active_pane: general.primary_id,
            editor_views: EditorViewRegistry::default(),
            primary_general: general.primary_id,
            primary_inspector: Self::PRIMARY_INSPECTOR,
            inspector_placement,
            next_pane_id: Self::PRIMARY_INSPECTOR.0.saturating_add(1),
        };
        for (pane_id, pane) in general.additional {
            workbench.insert_pane(pane_id, WorkspacePane::General(pane))?;
        }
        workbench.editor_views = general.editor_views;
        workbench.layout = general.layout;
        workbench.active_pane = if workbench.general_at(general.active_pane).is_some() {
            general.active_pane
        } else {
            general.primary_id
        };
        workbench.sync_primary_inspector_layout();
        workbench.validate()?;
        Ok(workbench)
    }

    pub fn primary_general_id(&self) -> WorkspacePaneId {
        self.primary_general
    }

    pub fn general_at(&self, pane_id: WorkspacePaneId) -> Option<&PaneWorkspace> {
        match self.panes.get(&pane_id) {
            Some(WorkspacePane::General(workspace)) => Some(workspace),
            Some(WorkspacePane::Inspector(_)) | None => None,
        }
    }

    pub fn general_at_mut(&mut self, pane_id: WorkspacePaneId) -> Option<&mut PaneWorkspace> {
        match self.panes.get_mut(&pane_id) {
            Some(WorkspacePane::General(workspace)) => Some(workspace),
            Some(WorkspacePane::Inspector(_)) | None => None,
        }
    }

    pub fn pane(&self, pane_id: WorkspacePaneId) -> Option<&WorkspacePane> {
        self.panes.get(&pane_id)
    }

    pub fn general_pane_ids(&self) -> impl Iterator<Item = WorkspacePaneId> + '_ {
        self.panes.iter().filter_map(|(pane_id, pane)| {
            matches!(pane, WorkspacePane::General(_)).then_some(*pane_id)
        })
    }

    pub fn general_pane_ids_in_layout(&self) -> Vec<WorkspacePaneId> {
        fn visit(
            node: &WorkspaceLayoutNode,
            panes: &HashMap<WorkspacePaneId, WorkspacePane>,
            ordered: &mut Vec<WorkspacePaneId>,
        ) {
            match node {
                WorkspaceLayoutNode::Leaf(pane_id) => {
                    if matches!(panes.get(pane_id), Some(WorkspacePane::General(_))) {
                        ordered.push(*pane_id);
                    }
                }
                WorkspaceLayoutNode::Split { first, second, .. } => {
                    visit(first, panes, ordered);
                    visit(second, panes, ordered);
                }
            }
        }
        let mut ordered = Vec::new();
        visit(&self.layout, &self.panes, &mut ordered);
        ordered
    }

    pub fn general_layout(&self) -> WorkspaceLayoutNode {
        layout_without_pane(&self.layout, self.primary_inspector)
            .unwrap_or(WorkspaceLayoutNode::Leaf(self.primary_general))
    }

    pub fn terminal_count(&self) -> usize {
        self.general_workspaces()
            .map(|(_, workspace)| workspace.terminal_count())
            .sum()
    }

    pub fn general_workspaces(
        &self,
    ) -> impl Iterator<Item = (WorkspacePaneId, &PaneWorkspace)> + '_ {
        self.panes.iter().filter_map(|(pane_id, pane)| match pane {
            WorkspacePane::General(workspace) => Some((*pane_id, workspace)),
            WorkspacePane::Inspector(_) => None,
        })
    }

    pub fn general_workspaces_mut(
        &mut self,
    ) -> impl Iterator<Item = (WorkspacePaneId, &mut PaneWorkspace)> + '_ {
        self.panes
            .iter_mut()
            .filter_map(|(pane_id, pane)| match pane {
                WorkspacePane::General(workspace) => Some((*pane_id, workspace)),
                WorkspacePane::Inspector(_) => None,
            })
    }

    pub fn allocate_pane_id(&mut self) -> WorkspacePaneId {
        let pane_id = WorkspacePaneId(self.next_pane_id);
        self.next_pane_id = self.next_pane_id.saturating_add(1);
        pane_id
    }

    pub fn insert_pane(&mut self, pane_id: WorkspacePaneId, pane: WorkspacePane) -> Result<()> {
        if self.panes.contains_key(&pane_id) {
            anyhow::bail!("workspace pane {} already exists", pane_id.0);
        }
        if matches!(pane, WorkspacePane::Inspector(_))
            && self
                .panes
                .values()
                .any(|candidate| matches!(candidate, WorkspacePane::Inspector(_)))
        {
            anyhow::bail!("a project workbench supports exactly one Inspector pane");
        }
        self.next_pane_id = self.next_pane_id.max(pane_id.0.saturating_add(1));
        self.panes.insert(pane_id, pane);
        Ok(())
    }

    pub fn transfer_tab(&mut self, request: TabTransferRequest) -> Result<WorkspaceTabScope> {
        self.transfer_tab_with_disposition(request, EmptySourceDisposition::Preserve)
    }

    pub fn transfer_tab_with_disposition(
        &mut self,
        request: TabTransferRequest,
        empty_source: EmptySourceDisposition,
    ) -> Result<WorkspaceTabScope> {
        self.validate_tab_transfer_with_disposition(&request, empty_source)?;
        if request.source.pane_id == request.target.pane_id {
            let workspace = self
                .general_at_mut(request.source.pane_id)
                .expect("validated transfer pane must remain live");
            let source_index = workspace
                .tabs
                .iter()
                .position(|entry| entry.id == request.tab_id)
                .expect("validated transfer tab must remain live");
            let entry = workspace.tabs.remove(source_index);
            let target_index = if source_index < request.target_index {
                request.target_index.saturating_sub(1)
            } else {
                request.target_index
            }
            .min(workspace.tabs.len());
            workspace.tabs.insert(target_index, entry);
            workspace.active_tab_id = Some(request.tab_id);
            debug_assert!(self.validate().is_ok());
            return Ok(WorkspaceTabScope {
                workspace: request.target,
                tab_id: request.tab_id,
            });
        }

        let source_will_empty = self
            .general_at(request.source.pane_id)
            .is_some_and(|workspace| workspace.tabs.len() == 1);
        let entry = if source_will_empty && empty_source == EmptySourceDisposition::Collapse {
            let pane = self
                .panes
                .remove(&request.source.pane_id)
                .expect("validated source pane must remain live");
            let WorkspacePane::General(mut workspace) = pane else {
                unreachable!("validated transfer source must be general");
            };
            let entry = workspace
                .tabs
                .pop()
                .expect("validated collapsing source must retain its tab");
            self.layout = layout_without_pane(&self.layout, request.source.pane_id)
                .expect("validated transfer must retain a workspace layout");
            if self.primary_general == request.source.pane_id {
                self.primary_general = request.target.pane_id;
            }
            entry
        } else {
            self.general_at_mut(request.source.pane_id)
                .expect("validated source pane must remain live")
                .remove_workspace_tab(request.tab_id)
                .expect("validated source tab must remain movable")
                .1
        };
        self.general_at_mut(request.target.pane_id)
            .expect("validated target pane must remain live")
            .insert_workspace_tab(request.target_index, entry);
        self.active_pane = request.target.pane_id;
        debug_assert!(self.validate().is_ok());
        Ok(WorkspaceTabScope {
            workspace: request.target,
            tab_id: request.tab_id,
        })
    }

    pub fn validate_tab_transfer(&self, request: &TabTransferRequest) -> Result<()> {
        self.validate_tab_transfer_with_disposition(request, EmptySourceDisposition::Preserve)
    }

    pub fn validate_tab_transfer_with_disposition(
        &self,
        request: &TabTransferRequest,
        _empty_source: EmptySourceDisposition,
    ) -> Result<()> {
        self.validate()?;
        if request.source.project_id != request.target.project_id {
            anyhow::bail!("tab transfer cannot cross project boundaries");
        }
        if request.source.pane_id == request.target.pane_id {
            let workspace = self
                .general_at(request.source.pane_id)
                .ok_or_else(|| anyhow::anyhow!("tab transfer source is not a general pane"))?;
            if workspace
                .tabs
                .iter()
                .all(|entry| entry.id != request.tab_id)
            {
                anyhow::bail!("tab transfer source tab is missing");
            }
            return Ok(());
        }

        let source = self
            .general_at(request.source.pane_id)
            .ok_or_else(|| anyhow::anyhow!("tab transfer source is not a general pane"))?;
        if source.workspace_tab(request.tab_id).is_none() {
            anyhow::bail!("tab transfer source tab is missing");
        }
        let target = self
            .general_at(request.target.pane_id)
            .ok_or_else(|| anyhow::anyhow!("tab transfer target is not a general pane"))?;
        if target.workspace_tab(request.tab_id).is_some() {
            anyhow::bail!("tab transfer target already contains the tab");
        }
        Ok(())
    }

    pub fn merge_general_pane(
        &mut self,
        source: WorkspacePaneId,
        target: WorkspacePaneId,
    ) -> Result<Option<WorkspaceTabId>> {
        self.validate()?;
        if source == target {
            anyhow::bail!("pane merge requires distinct source and target panes");
        }
        let source_active = self
            .general_at(source)
            .ok_or_else(|| anyhow::anyhow!("pane merge source is not a general pane"))?
            .active_tab_id;
        if self.general_at(target).is_none() {
            anyhow::bail!("pane merge target is not a general pane");
        }
        let pane = self
            .panes
            .remove(&source)
            .expect("validated merge source must remain live");
        let WorkspacePane::General(source_workspace) = pane else {
            unreachable!("validated merge source must be general");
        };
        let target_workspace = self
            .general_at_mut(target)
            .expect("validated merge target must remain live");
        target_workspace.tabs.extend(source_workspace.tabs);
        if source_active.is_some() {
            target_workspace.active_tab_id = source_active;
        }
        self.layout = layout_without_pane(&self.layout, source)
            .expect("pane merge must retain a workspace layout");
        if self.primary_general == source {
            self.primary_general = target;
        }
        self.active_pane = target;
        self.validate()?;
        Ok(source_active)
    }

    pub fn split_general_pane(
        &mut self,
        source: PaneWorkspaceScope,
        axis: SplitAxis,
        placement: SplitPlacement,
        initial_tab: WorkspaceTabEntry,
    ) -> Result<WorkspacePaneId> {
        self.validate()?;
        if self.general_at(source.pane_id).is_none() {
            anyhow::bail!("split source is not a general pane");
        }
        let pane_id = self.allocate_pane_id();
        let active_tab_id = initial_tab.id;
        let pane = PaneWorkspace {
            tabs: vec![initial_tab],
            active_tab_id: Some(active_tab_id),
            presentation: PaneWorkspacePresentation::default(),
        };
        let replacement = split_layout_leaf(&self.layout, source.pane_id, pane_id, axis, placement)
            .ok_or_else(|| {
                anyhow::anyhow!("split source is not present in the workspace layout")
            })?;
        self.insert_pane(pane_id, WorkspacePane::General(pane))?;
        self.layout = replacement;
        self.active_pane = pane_id;
        debug_assert!(self.validate().is_ok());
        Ok(pane_id)
    }

    pub fn open_editor_in_pane(
        &mut self,
        pane: PaneWorkspaceScope,
        document_id: DocumentId,
        documents: &DocumentStore,
        config: CodeSurfaceConfig,
    ) -> Result<WorkspaceTabScope> {
        if self.general_at(pane.pane_id).is_none() {
            anyhow::bail!("editor target is not a general pane");
        }
        let view_id = self
            .editor_views
            .open_view(documents, document_id, config)
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        let tab_id = self
            .general_at_mut(pane.pane_id)
            .expect("validated general pane must remain live")
            .open_editor(view_id);
        self.active_pane = pane.pane_id;
        Ok(WorkspaceTabScope {
            workspace: pane,
            tab_id,
        })
    }

    pub fn remove_general_pane(&mut self, pane_id: WorkspacePaneId) -> Result<()> {
        self.take_general_pane(pane_id).map(|_| ())
    }

    pub fn take_general_pane(&mut self, pane_id: WorkspacePaneId) -> Result<PaneWorkspace> {
        match self.panes.get(&pane_id) {
            Some(WorkspacePane::General(_)) => {}
            Some(WorkspacePane::Inspector(_)) => {
                anyhow::bail!("workspace pane {} is not a general pane", pane_id.0)
            }
            None => anyhow::bail!("workspace pane {} is missing", pane_id.0),
        }
        if self.general_pane_ids().count() <= 1 {
            anyhow::bail!("a project workbench requires at least one general pane");
        }
        let replacement = self
            .general_pane_ids_in_layout()
            .into_iter()
            .find(|candidate| *candidate != pane_id)
            .expect("validated pane removal must retain a general pane");
        let layout = layout_without_pane(&self.layout, pane_id)
            .ok_or_else(|| anyhow::anyhow!("removing the pane would empty the workspace layout"))?;
        let removed = self
            .panes
            .remove(&pane_id)
            .expect("validated general pane must remain live");
        self.layout = layout;
        if self.primary_general == pane_id {
            self.primary_general = replacement;
        }
        if self.active_pane == pane_id {
            self.active_pane = replacement;
        }
        self.validate()?;
        let WorkspacePane::General(workspace) = removed else {
            unreachable!("validated removed pane must be general");
        };
        Ok(workspace)
    }

    pub fn split_ratio(&self, address: &WorkspaceSplitAddress) -> Option<f32> {
        split_node_at(&self.layout, address).map(|node| match node {
            WorkspaceLayoutNode::Split { ratio, .. } => *ratio,
            WorkspaceLayoutNode::Leaf(_) => unreachable!("split address resolved to a leaf"),
        })
    }

    pub fn set_split_ratio(&mut self, address: &WorkspaceSplitAddress, ratio: f32) -> Result<()> {
        if !ratio.is_finite() {
            anyhow::bail!("workspace split ratio must be finite");
        }
        let node = split_node_at_mut(&mut self.layout, address)
            .ok_or_else(|| anyhow::anyhow!("workspace split address is stale"))?;
        let WorkspaceLayoutNode::Split { ratio: current, .. } = node else {
            anyhow::bail!("workspace split address does not reference a split");
        };
        *current = ratio.clamp(0.0, 1.0);
        self.validate()
    }

    pub fn set_layout(&mut self, layout: WorkspaceLayoutNode) -> Result<()> {
        validate_layout(&layout, &self.panes)?;
        self.layout = layout;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        match self.panes.get(&self.primary_general) {
            Some(WorkspacePane::General(_)) => {}
            Some(WorkspacePane::Inspector(_)) => {
                anyhow::bail!("primary general pane references an Inspector pane")
            }
            None => anyhow::bail!("primary general pane is missing"),
        }
        match self.panes.get(&self.primary_inspector) {
            Some(WorkspacePane::Inspector(_)) => {}
            Some(WorkspacePane::General(_)) => {
                anyhow::bail!("primary Inspector references a general pane")
            }
            None => anyhow::bail!("primary Inspector pane is missing"),
        }
        if !self.panes.contains_key(&self.active_pane) {
            anyhow::bail!("active workspace pane is missing");
        }
        for (_, workspace) in self.general_workspaces() {
            match workspace.active_tab_id {
                None if workspace.tabs.is_empty() => {}
                Some(active_tab_id)
                    if workspace.tabs.iter().any(|entry| entry.id == active_tab_id) => {}
                None => anyhow::bail!("nonempty general pane has no active tab"),
                Some(_) => anyhow::bail!("general pane has a missing active tab"),
            }
        }
        if self.inspector_workspaces().count() != 1 {
            anyhow::bail!("a project workbench requires exactly one Inspector workspace");
        }
        validate_layout(&self.layout, &self.panes)
    }

    pub fn inspector_at(
        &self,
        pane_id: WorkspacePaneId,
        instance_id: InspectorInstanceId,
    ) -> Option<&InspectorWorkspace> {
        match self.panes.get(&pane_id) {
            Some(WorkspacePane::Inspector(inspector)) if inspector.id == instance_id => {
                Some(inspector)
            }
            Some(WorkspacePane::Inspector(_)) | Some(WorkspacePane::General(_)) | None => None,
        }
    }

    pub fn primary_inspector_id(&self) -> WorkspacePaneId {
        self.primary_inspector
    }

    pub fn primary_inspector_instance_id(&self) -> InspectorInstanceId {
        match self.panes.get(&self.primary_inspector) {
            Some(WorkspacePane::Inspector(inspector)) => inspector.id,
            _ => unreachable!("project workbench must contain its primary Inspector"),
        }
    }

    pub fn contains(&self, pane_id: WorkspacePaneId) -> bool {
        self.panes.contains_key(&pane_id)
    }

    pub fn inspector_at_mut(
        &mut self,
        pane_id: WorkspacePaneId,
        instance_id: InspectorInstanceId,
    ) -> Option<&mut InspectorWorkspace> {
        match self.panes.get_mut(&pane_id) {
            Some(WorkspacePane::Inspector(inspector)) if inspector.id == instance_id => {
                Some(inspector)
            }
            Some(WorkspacePane::Inspector(_)) | Some(WorkspacePane::General(_)) | None => None,
        }
    }

    pub fn inspector_workspaces(
        &self,
    ) -> impl Iterator<Item = (WorkspacePaneId, &InspectorWorkspace)> + '_ {
        self.panes.iter().filter_map(|(pane_id, pane)| match pane {
            WorkspacePane::Inspector(workspace) => Some((*pane_id, workspace)),
            WorkspacePane::General(_) => None,
        })
    }

    pub fn inspector_workspaces_mut(
        &mut self,
    ) -> impl Iterator<Item = (WorkspacePaneId, &mut InspectorWorkspace)> + '_ {
        self.panes
            .iter_mut()
            .filter_map(|(pane_id, pane)| match pane {
                WorkspacePane::Inspector(workspace) => Some((*pane_id, workspace)),
                WorkspacePane::General(_) => None,
            })
    }

    pub const fn inspector_placement(&self) -> InspectorPanePlacement {
        self.inspector_placement
    }

    pub fn set_inspector_intent(&mut self, intent: InspectorIntent) {
        self.inspector_placement.intent = intent;
        self.sync_primary_inspector_layout();
    }

    pub fn set_preferred_inspector_fraction(&mut self, fraction: f32) {
        self.inspector_placement.preferred_fraction = if fraction.is_finite() {
            fraction.clamp(0.35, 0.65)
        } else {
            0.5
        };
        self.sync_primary_inspector_layout();
    }

    pub fn sync_primary_inspector_layout(&mut self) {
        let inspector_intent = self.inspector_placement.intent;
        let inspector_fraction = self.inspector_placement.preferred_fraction;
        let terminal_layout = layout_without_pane(&self.layout, self.primary_inspector)
            .unwrap_or(WorkspaceLayoutNode::Leaf(self.primary_general));
        self.layout = if inspector_intent == InspectorIntent::Open {
            WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 1.0 - inspector_fraction,
                first: Box::new(terminal_layout),
                second: Box::new(WorkspaceLayoutNode::Leaf(self.primary_inspector)),
            }
        } else {
            terminal_layout
        };
    }
}

fn validate_layout(
    layout: &WorkspaceLayoutNode,
    panes: &HashMap<WorkspacePaneId, WorkspacePane>,
) -> Result<()> {
    fn visit(
        node: &WorkspaceLayoutNode,
        panes: &HashMap<WorkspacePaneId, WorkspacePane>,
        leaves: &mut HashSet<WorkspacePaneId>,
    ) -> Result<()> {
        match node {
            WorkspaceLayoutNode::Leaf(pane_id) => {
                if !panes.contains_key(pane_id) {
                    anyhow::bail!("workspace layout references missing pane {}", pane_id.0);
                }
                if !leaves.insert(*pane_id) {
                    anyhow::bail!("workspace pane {} appears more than once", pane_id.0);
                }
            }
            WorkspaceLayoutNode::Split {
                ratio,
                first,
                second,
                ..
            } => {
                if !ratio.is_finite() || !(0.0..=1.0).contains(ratio) {
                    anyhow::bail!("workspace split ratio must be finite and between zero and one");
                }
                visit(first, panes, leaves)?;
                visit(second, panes, leaves)?;
            }
        }
        Ok(())
    }

    visit(layout, panes, &mut HashSet::new())
}

fn layout_without_pane(
    layout: &WorkspaceLayoutNode,
    pane_id: WorkspacePaneId,
) -> Option<WorkspaceLayoutNode> {
    match layout {
        WorkspaceLayoutNode::Leaf(candidate) => (*candidate != pane_id).then_some(layout.clone()),
        WorkspaceLayoutNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let first = layout_without_pane(first, pane_id);
            let second = layout_without_pane(second, pane_id);
            match (first, second) {
                (Some(first), Some(second)) => Some(WorkspaceLayoutNode::Split {
                    axis: *axis,
                    ratio: *ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (Some(remaining), None) | (None, Some(remaining)) => Some(remaining),
                (None, None) => None,
            }
        }
    }
}

fn split_node_at<'a>(
    layout: &'a WorkspaceLayoutNode,
    address: &WorkspaceSplitAddress,
) -> Option<&'a WorkspaceLayoutNode> {
    let mut node = layout;
    for branch in &address.0 {
        node = match (node, branch) {
            (WorkspaceLayoutNode::Split { first, .. }, WorkspaceSplitBranch::First) => first,
            (WorkspaceLayoutNode::Split { second, .. }, WorkspaceSplitBranch::Second) => second,
            (WorkspaceLayoutNode::Leaf(_), _) => return None,
        };
    }
    matches!(node, WorkspaceLayoutNode::Split { .. }).then_some(node)
}

fn split_node_at_mut<'a>(
    layout: &'a mut WorkspaceLayoutNode,
    address: &WorkspaceSplitAddress,
) -> Option<&'a mut WorkspaceLayoutNode> {
    let mut node = layout;
    for branch in &address.0 {
        node = match (node, branch) {
            (WorkspaceLayoutNode::Split { first, .. }, WorkspaceSplitBranch::First) => first,
            (WorkspaceLayoutNode::Split { second, .. }, WorkspaceSplitBranch::Second) => second,
            (WorkspaceLayoutNode::Leaf(_), _) => return None,
        };
    }
    matches!(node, WorkspaceLayoutNode::Split { .. }).then_some(node)
}

fn split_layout_leaf(
    layout: &WorkspaceLayoutNode,
    source: WorkspacePaneId,
    inserted: WorkspacePaneId,
    axis: SplitAxis,
    placement: SplitPlacement,
) -> Option<WorkspaceLayoutNode> {
    match layout {
        WorkspaceLayoutNode::Leaf(candidate) if *candidate == source => {
            let source = WorkspaceLayoutNode::Leaf(source);
            let inserted = WorkspaceLayoutNode::Leaf(inserted);
            let (first, second) = match placement {
                SplitPlacement::Before => (inserted, source),
                SplitPlacement::After => (source, inserted),
            };
            Some(WorkspaceLayoutNode::Split {
                axis,
                ratio: 0.5,
                first: Box::new(first),
                second: Box::new(second),
            })
        }
        WorkspaceLayoutNode::Leaf(_) => None,
        WorkspaceLayoutNode::Split {
            axis: existing_axis,
            ratio,
            first,
            second,
        } => {
            if let Some(updated) = split_layout_leaf(first, source, inserted, axis, placement) {
                return Some(WorkspaceLayoutNode::Split {
                    axis: *existing_axis,
                    ratio: *ratio,
                    first: Box::new(updated),
                    second: second.clone(),
                });
            }
            split_layout_leaf(second, source, inserted, axis, placement).map(|updated| {
                WorkspaceLayoutNode::Split {
                    axis: *existing_axis,
                    ratio: *ratio,
                    first: first.clone(),
                    second: Box::new(updated),
                }
            })
        }
    }
}

pub struct PrimaryEditorPersistenceAdapter;

impl PrimaryEditorPersistenceAdapter {
    pub fn restore(
        project: &mut Project,
        state: &PersistedProject,
        config: &CandidateConfig,
        warnings: &mut Vec<String>,
    ) {
        let inspector_scope = project.inspector_scope();
        let mut restored_paths = Vec::new();
        for path in state
            .files
            .open_files
            .iter()
            .chain(state.files.buffer_states.iter().map(|buffer| &buffer.path))
        {
            if restored_paths.contains(path) {
                continue;
            }
            restored_paths.push(path.clone());
            match project.open_editor_path(path, config.wrap_long_lines) {
                Ok(scope) => {
                    if let Some(saved) = state
                        .files
                        .buffer_states
                        .iter()
                        .find(|saved| saved.path == *path)
                    {
                        let document_id = project
                            .workbench
                            .editor_views
                            .document_id(scope.view_id)
                            .expect("restored editor view must retain its document");
                        let selection = saved.language_override.clone().unwrap_or_default();
                        if let Ok(effective) = project
                            .services
                            .documents
                            .set_language_selection(document_id, selection)
                        {
                            let syntax = project
                                .services
                                .documents
                                .document(document_id)
                                .map(EditorDocument::editor_syntax)
                                .unwrap_or_else(|| SyntaxId(effective.definition.syntax.clone()));
                            project
                                .workbench
                                .editor_views
                                .set_document_syntax(document_id, syntax);
                            if !effective.supports_markdown_preview() {
                                project
                                    .workbench
                                    .editor_views
                                    .leave_markdown_preview(document_id);
                            }
                        }
                        let supports_markdown_preview = project
                            .services
                            .documents
                            .document(document_id)
                            .is_some_and(EditorDocument::supports_markdown_preview);
                        if let Some(view) = project.editor_view_mut_at(scope) {
                            view.surface.set_wrap_enabled(saved.wrap);
                            view.markdown_presentation = if supports_markdown_preview {
                                saved.markdown_presentation
                            } else {
                                MarkdownPresentation::Raw
                            };
                            view.markdown_preview_scroll =
                                saved.markdown_preview_scroll.clamp(0.0, 1.0);
                        }
                    }
                }
                Err(error) => warnings.push(format!(
                    "could not restore editor file {}: {error}",
                    path.display()
                )),
            }
        }
        if let Some(active_path) = state.files.active_file.as_ref()
            && let Some(document_id) = project.services.documents.document_for_path(active_path)
            && let Some(view_id) = project
                .inspector_at(inspector_scope)
                .expect("restored Inspector scope must remain live")
                .files
                .shared_editor_views
                .iter()
                .copied()
                .find(|view_id| {
                    project.workbench.editor_views.document_id(*view_id) == Some(document_id)
                })
        {
            project
                .inspector_at_mut(inspector_scope)
                .expect("restored Inspector scope must remain live")
                .files
                .active_shared_editor_view = Some(view_id);
        }
    }

    pub fn persist(project: &Project, inspector: &InspectorWorkspace) -> PersistedFiles {
        PersistedFiles {
            filter_query: inspector.files.filter_query.clone(),
            open_files: inspector
                .files
                .shared_editor_views
                .iter()
                .filter_map(|view_id| {
                    project
                        .editor_view_scope(*view_id)
                        .and_then(|scope| project.editor_view_at(scope))
                        .map(|(_, document)| document.path.clone())
                })
                .collect(),
            active_file: inspector
                .files
                .active_shared_editor_view
                .and_then(|view_id| project.editor_view_scope(view_id))
                .and_then(|scope| project.editor_view_at(scope))
                .map(|(_, document)| document.path.clone()),
            expanded_directories: inspector
                .files
                .expanded_directories
                .iter()
                .cloned()
                .collect(),
            buffer_states: inspector
                .files
                .shared_editor_views
                .iter()
                .filter_map(|view_id| {
                    let scope = project.editor_view_scope(*view_id)?;
                    let (view, document) = project.editor_view_at(scope)?;
                    Some(PersistedBufferState {
                        path: document.path.clone(),
                        wrap: view.surface.wrap_enabled(),
                        markdown_presentation: view.markdown_presentation,
                        markdown_preview_scroll: view.markdown_preview_scroll,
                        language_override: document.language_override(),
                    })
                })
                .collect(),
        }
    }
}

pub struct Project {
    // Only the founding tab can arrive from another project. Keep its original
    // subscription so a retiring event stream cannot swallow queued output.
    moved_terminal: Option<TerminalRuntimeScope>,
    pub terminal_workspace: bool,
    pub id: ProjectId,
    pub services: ProjectServices,
    pub workbench: ProjectWorkbench,
}

impl Project {
    pub fn attention(&self) -> Option<Attention> {
        self.general_workspaces()
            .flat_map(|(_, w)| {
                w.terminal_tabs()
                    .filter_map(TerminalTab::attention)
                    .chain(w.agent_tabs().filter_map(|a| a.unread))
            })
            .max()
    }

    pub fn accepts_scope(&self, active_project_id: ProjectId, scope: PaneScope) -> bool {
        self.id == active_project_id
            && self.id == scope.project_id
            && self.workbench.contains(scope.pane_id)
    }

    pub fn accepts_generation(&self, generation: RootGeneration) -> bool {
        self.inspector_context_generation() == generation
    }

    pub fn primary_general_scope(&self) -> PaneScope {
        PaneScope {
            project_id: self.id,
            pane_id: self.workbench.primary_general_id(),
        }
    }

    pub fn primary_pane_scope(&self) -> PaneWorkspaceScope {
        self.primary_general_scope().into()
    }

    pub fn persistence_pane_scope(&self) -> Option<PaneWorkspaceScope> {
        let primary = self.workbench.primary_general_id();
        let pane_id = self
            .workbench
            .general_at(primary)
            .filter(|workspace| workspace.terminal_count() > 0)
            .map(|_| primary)
            .or_else(|| {
                self.workbench
                    .general_pane_ids_in_layout()
                    .into_iter()
                    .find(|pane_id| {
                        self.workbench
                            .general_at(*pane_id)
                            .is_some_and(|workspace| workspace.terminal_count() > 0)
                    })
            })?;
        Some(PaneWorkspaceScope {
            project_id: self.id,
            pane_id,
        })
    }

    pub fn active_terminal_pane_scope(&self) -> Option<PaneWorkspaceScope> {
        let pane_id = self
            .workbench
            .general_at(self.workbench.active_pane)
            .filter(|workspace| workspace.terminal_count() > 0)
            .map(|_| self.workbench.active_pane)
            .or_else(|| {
                self.workbench
                    .general_at(self.workbench.primary_general_id())
                    .filter(|workspace| workspace.terminal_count() > 0)
                    .map(|_| self.workbench.primary_general_id())
            })
            .or_else(|| {
                self.workbench
                    .general_pane_ids_in_layout()
                    .into_iter()
                    .find(|pane_id| {
                        self.workbench
                            .general_at(*pane_id)
                            .is_some_and(|workspace| workspace.terminal_count() > 0)
                    })
            })?;
        Some(PaneWorkspaceScope {
            project_id: self.id,
            pane_id,
        })
    }

    pub fn set_terminal_directory(&mut self, root: PathBuf) {
        if self.terminal_workspace {
            self.services.root_state =
                ProjectRootState::Ready(ProjectRootRuntime::placeholder(root));
        }
    }

    pub fn terminal_inspector_target(&self) -> Option<(Option<TerminalTabScope>, PathBuf)> {
        let context = &self.inspector_at(self.inspector_scope())?.context;
        let tab = |scope: TerminalTabScope| self.general_at(scope.workspace)?.tab(scope.tab_id);
        // Focusing the Inspector itself must not jump back to the primary split.
        let terminal = self
            .workbench
            .general_at(self.workbench.active_pane)
            .and_then(|pane| pane.active_terminal_tab())
            .map(|active| TerminalTabScope {
                workspace: PaneWorkspaceScope {
                    project_id: self.id,
                    pane_id: self.workbench.active_pane,
                },
                tab_id: active.id,
            })
            .or_else(|| {
                context
                    .followed_terminal
                    .filter(|scope| tab(*scope).is_some())
            })
            .or_else(|| self.active_terminal_tab_scope());
        let root = terminal
            .and_then(tab)
            .map(|tab| tab.working_directory.as_path())
            .unwrap_or_else(|| self.root());
        if context.followed_terminal == terminal
            && context.last_requested_root.as_deref() == Some(root)
        {
            return None;
        }
        Some((terminal, root.to_path_buf()))
    }

    pub fn active_terminal_tab_scope(&self) -> Option<TerminalTabScope> {
        let workspace = self.active_terminal_pane_scope()?;
        let tab_id = self.general_at(workspace)?.preferred_terminal_tab()?.id;
        Some(TerminalTabScope { workspace, tab_id })
    }

    pub fn general_workspaces(
        &self,
    ) -> impl Iterator<Item = (PaneWorkspaceScope, &PaneWorkspace)> + '_ {
        let project_id = self.id;
        self.workbench
            .general_workspaces()
            .map(move |(pane_id, workspace)| {
                (
                    PaneWorkspaceScope {
                        project_id,
                        pane_id,
                    },
                    workspace,
                )
            })
    }

    pub fn general_workspaces_mut(
        &mut self,
    ) -> impl Iterator<Item = (PaneWorkspaceScope, &mut PaneWorkspace)> + '_ {
        let project_id = self.id;
        self.workbench
            .general_workspaces_mut()
            .map(move |(pane_id, workspace)| {
                (
                    PaneWorkspaceScope {
                        project_id,
                        pane_id,
                    },
                    workspace,
                )
            })
    }

    pub fn add_general_workspace_with_terminal(
        &mut self,
        cwd: PathBuf,
        next_tab_id: &mut TerminalTabId,
        config: &CandidateConfig,
    ) -> Result<WorkspacePaneId> {
        let workspace = PaneWorkspace::spawn_initial(next_tab_id, cwd, config)?;
        let pane_id = self.workbench.allocate_pane_id();
        self.workbench
            .insert_pane(pane_id, WorkspacePane::General(workspace))?;
        Ok(pane_id)
    }

    pub fn general_at(&self, scope: PaneWorkspaceScope) -> Option<&PaneWorkspace> {
        (scope.project_id == self.id)
            .then(|| self.workbench.general_at(scope.pane_id))
            .flatten()
    }

    pub fn general_at_mut(&mut self, scope: PaneWorkspaceScope) -> Option<&mut PaneWorkspace> {
        (scope.project_id == self.id)
            .then(|| self.workbench.general_at_mut(scope.pane_id))
            .flatten()
    }

    pub fn terminal_runtime_scope(&self, tab_id: TerminalTabId) -> TerminalRuntimeScope {
        self.moved_terminal
            .filter(|runtime| runtime.tab_id == tab_id)
            .unwrap_or(TerminalRuntimeScope {
                project_id: self.id,
                tab_id,
            })
    }

    pub fn terminal_scope_for_runtime(
        &self,
        runtime: TerminalRuntimeScope,
    ) -> Option<TerminalTabScope> {
        (self.terminal_runtime_scope(runtime.tab_id) == runtime)
            .then(|| {
                self.general_workspaces().find_map(|(workspace, terminal)| {
                    terminal.tab(runtime.tab_id).map(|_| TerminalTabScope {
                        workspace,
                        tab_id: runtime.tab_id,
                    })
                })
            })
            .flatten()
    }

    pub fn agent_scope_for_runtime(&self, runtime: AgentRuntimeScope) -> Option<AgentTabScope> {
        (runtime.project_id == self.id)
            .then(|| {
                self.general_workspaces()
                    .find_map(|(workspace_scope, workspace)| {
                        let tab = workspace.agent_tab(runtime.agent_tab_id)?;
                        (tab.runtime_generation() == runtime.generation).then(|| AgentTabScope {
                            workspace: workspace_scope,
                            workspace_tab_id: workspace
                                .workspace_tab_id_for_agent(runtime.agent_tab_id)
                                .expect(
                                    "resolved Agent tab must retain its workspace-tab identity",
                                ),
                            agent_tab_id: runtime.agent_tab_id,
                        })
                    })
            })
            .flatten()
    }

    pub fn pane_workspace_scope(&self, pane_id: WorkspacePaneId) -> Option<PaneWorkspaceScope> {
        self.workbench
            .general_at(pane_id)
            .map(|_| PaneWorkspaceScope {
                project_id: self.id,
                pane_id,
            })
    }

    pub fn transfer_tab(&mut self, request: TabTransferRequest) -> Result<WorkspaceTabScope> {
        if request.source.project_id != self.id || request.target.project_id != self.id {
            anyhow::bail!("tab transfer does not belong to this project");
        }
        self.workbench.transfer_tab(request)
    }

    pub fn transfer_tab_collapsing_source(
        &mut self,
        request: TabTransferRequest,
    ) -> Result<WorkspaceTabScope> {
        if request.source.project_id != self.id || request.target.project_id != self.id {
            anyhow::bail!("tab transfer does not belong to this project");
        }
        self.workbench
            .transfer_tab_with_disposition(request, EmptySourceDisposition::Collapse)
    }

    pub fn transfer_inspector_editor_to_general(
        &mut self,
        source: InspectorWorkspaceScope,
        view_id: EditorViewId,
        target: PaneWorkspaceScope,
        target_index: usize,
    ) -> Result<WorkspaceTabScope> {
        if source.project_id != self.id || target.project_id != self.id {
            anyhow::bail!("editor transfer does not belong to this project");
        }
        if self.inspector_at(source).is_none() {
            anyhow::bail!("editor transfer source Inspector is unavailable");
        }
        if !self
            .inspector_at(source)
            .expect("validated Inspector must remain live")
            .files
            .shared_editor_views
            .contains(&view_id)
        {
            anyhow::bail!("editor transfer source view is missing");
        }
        if self.workbench.editor_views.view(view_id).is_none() {
            anyhow::bail!("editor transfer source view is unavailable");
        }
        let target_workspace = self
            .general_at(target)
            .ok_or_else(|| anyhow::anyhow!("editor transfer target is not a general pane"))?;
        if target_workspace
            .editor_view_ids()
            .any(|candidate| candidate == view_id)
        {
            anyhow::bail!("editor transfer target already contains the view");
        }

        let removed = self
            .inspector_at_mut(source)
            .expect("validated Inspector must remain live")
            .files
            .close_shared_editor_view(view_id);
        debug_assert!(removed);
        let tab_id = WorkspaceTabId::allocate();
        self.general_at_mut(target)
            .expect("validated general pane must remain live")
            .insert_workspace_tab(
                target_index,
                WorkspaceTabEntry {
                    id: tab_id,
                    content: WorkspaceTab::Editor(view_id),
                },
            );
        self.workbench.active_pane = target.pane_id;
        debug_assert!(
            self.workbench.validate().is_ok(),
            "Inspector editor transfer left an invalid workbench: {:?}",
            self.workbench.validate()
        );
        Ok(WorkspaceTabScope {
            workspace: target,
            tab_id,
        })
    }

    pub fn validate_tab_transfer(&self, request: &TabTransferRequest) -> Result<()> {
        if request.source.project_id != self.id || request.target.project_id != self.id {
            anyhow::bail!("tab transfer does not belong to this project");
        }
        self.workbench.validate_tab_transfer(request)
    }

    pub fn validate_tab_transfer_collapsing_source(
        &self,
        request: &TabTransferRequest,
    ) -> Result<()> {
        if request.source.project_id != self.id || request.target.project_id != self.id {
            anyhow::bail!("tab transfer does not belong to this project");
        }
        self.workbench
            .validate_tab_transfer_with_disposition(request, EmptySourceDisposition::Collapse)
    }

    pub fn split_general_pane(
        &mut self,
        source: PaneWorkspaceScope,
        axis: SplitAxis,
        placement: SplitPlacement,
        next_tab_id: &mut TerminalTabId,
        config: &CandidateConfig,
    ) -> Result<PaneWorkspaceScope> {
        if source.project_id != self.id {
            anyhow::bail!("split source does not belong to this project");
        }
        let cwd = self
            .workbench
            .general_at(source.pane_id)
            .and_then(PaneWorkspace::active_terminal_tab)
            .map(|tab| tab.working_directory.clone())
            .or_else(|| {
                self.active_terminal_pane_scope()
                    .and_then(|scope| self.general_at(scope))
                    .and_then(|workspace| {
                        workspace.active_working_directory().map(Path::to_path_buf)
                    })
            })
            .unwrap_or_else(|| self.root().to_path_buf());
        let terminal_id = *next_tab_id;
        *next_tab_id = next_tab_id.saturating_add(1);
        let initial_tab = WorkspaceTabEntry {
            id: WorkspaceTabId::allocate(),
            content: WorkspaceTab::Terminal(TerminalTab::spawn(
                terminal_id,
                "shell".to_owned(),
                cwd,
                config,
            )?),
        };
        let pane_id = self
            .workbench
            .split_general_pane(source, axis, placement, initial_tab)?;
        Ok(PaneWorkspaceScope {
            project_id: self.id,
            pane_id,
        })
    }

    pub fn pane_close_risk(&self, scope: PaneWorkspaceScope) -> Option<PaneCloseRisk> {
        if scope.project_id != self.id {
            return None;
        }
        let workspace = self.general_at(scope)?;
        let source_views = workspace.editor_view_ids().collect::<Vec<_>>();
        let mut source_documents = source_views
            .iter()
            .filter_map(|view_id| self.workbench.editor_views.document_id(*view_id))
            .collect::<Vec<_>>();
        source_documents.sort_unstable_by_key(|id| id.0);
        source_documents.dedup();
        let orphaned_modified_documents = source_documents
            .into_iter()
            .filter(|document_id| {
                let all_views = self
                    .workbench
                    .editor_views
                    .view_ids_for_documents(std::slice::from_ref(document_id));
                all_views
                    .iter()
                    .all(|view_id| source_views.contains(view_id))
                    && self
                        .services
                        .documents
                        .document(*document_id)
                        .is_some_and(EditorDocument::is_modified)
            })
            .collect();
        Some(PaneCloseRisk {
            orphaned_modified_documents,
            active_shell_processes: workspace
                .terminal_tabs()
                .filter(|tab| tab.has_active_process())
                .count(),
            running_agent_processes: workspace
                .agent_tabs()
                .filter(|tab| tab.is_running())
                .count(),
            terminal_tabs: workspace.terminal_count(),
        })
    }

    pub fn close_general_pane_contents(
        &mut self,
        scope: PaneWorkspaceScope,
        save_modified: bool,
    ) -> Result<PaneWorkspace> {
        let risk = self
            .pane_close_risk(scope)
            .ok_or_else(|| anyhow::anyhow!("pane close source is unavailable"))?;
        if save_modified {
            self.services
                .documents
                .save_documents(&risk.orphaned_modified_documents)
                .map_err(anyhow::Error::msg)?;
        }
        let removed = self.workbench.take_general_pane(scope.pane_id)?;
        if !save_modified {
            self.services.documents.discard_documents(
                &mut self.workbench.editor_views,
                &risk.orphaned_modified_documents,
            );
        }
        for view_id in removed.editor_view_ids() {
            if self.editor_view_scope(view_id).is_none() {
                self.release_editor_view(view_id);
            }
        }
        Ok(removed)
    }

    pub fn open_editor_path_in_pane(
        &mut self,
        pane: PaneWorkspaceScope,
        path: &Path,
        wrap: bool,
    ) -> Result<EditorViewScope, FileError> {
        if pane.project_id != self.id || self.workbench.general_at(pane.pane_id).is_none() {
            return Err(FileError::OutsideRoot);
        }
        let root = if path.starts_with(self.inspector_browse_root()) {
            self.inspector_browse_root().to_path_buf()
        } else if self.git_root().is_some_and(|root| path.starts_with(root)) {
            self.git_root()
                .expect("validated Git containment root must remain available")
                .to_path_buf()
        } else {
            self.root().to_path_buf()
        };
        let document_id = self.services.documents.open_path(&root, path)?;
        let existing = self
            .workbench
            .general_at(pane.pane_id)
            .and_then(|workspace| {
                workspace.editor_view_ids().find(|view_id| {
                    self.workbench.editor_views.document_id(*view_id) == Some(document_id)
                })
            });
        let view_id = if let Some(view_id) = existing {
            if let Some(view) = self.workbench.editor_views.view_mut(view_id) {
                view.surface.set_wrap_enabled(wrap);
            }
            self.workbench
                .general_at_mut(pane.pane_id)
                .expect("validated general pane must remain live")
                .open_editor(view_id);
            view_id
        } else {
            let syntax = self
                .services
                .documents
                .document(document_id)
                .expect("opened document must remain available")
                .effective_language()
                .definition
                .syntax;
            let scope = self
                .workbench
                .open_editor_in_pane(
                    pane,
                    document_id,
                    &self.services.documents,
                    CodeSurfaceConfig {
                        wrap_mode: WrapMode::from_enabled(wrap),
                        syntax: SyntaxId(syntax),
                        ..CodeSurfaceConfig::default()
                    },
                )
                .map_err(|error| FileError::Io(std::io::Error::other(error.to_string())))?;
            self.workbench
                .general_at(pane.pane_id)
                .and_then(|workspace| workspace.workspace_tab(scope.tab_id))
                .and_then(|entry| entry.content.editor_view_id())
                .expect("new editor tab must reference a live editor view")
        };
        Ok(EditorViewScope {
            project_id: self.id,
            pane_id: pane.pane_id,
            view_id,
        })
    }

    pub fn inspector_scope(&self) -> InspectorWorkspaceScope {
        InspectorWorkspaceScope {
            project_id: self.id,
            pane_id: self.workbench.primary_inspector_id(),
            instance_id: self.workbench.primary_inspector_instance_id(),
        }
    }

    pub fn inspector_pane_scope(&self) -> PaneScope {
        self.inspector_scope().into()
    }

    pub fn inspector_at(&self, scope: InspectorWorkspaceScope) -> Option<&InspectorWorkspace> {
        (scope.project_id == self.id)
            .then(|| {
                self.workbench
                    .inspector_at(scope.pane_id, scope.instance_id)
            })
            .flatten()
    }

    pub fn inspector_at_mut(
        &mut self,
        scope: InspectorWorkspaceScope,
    ) -> Option<&mut InspectorWorkspace> {
        (scope.project_id == self.id)
            .then(|| {
                self.workbench
                    .inspector_at_mut(scope.pane_id, scope.instance_id)
            })
            .flatten()
    }

    pub fn accepts_editor_view_scope(&self, scope: EditorViewScope) -> bool {
        if scope.project_id != self.id || !self.workbench.editor_views.contains(scope.view_id) {
            return false;
        }
        match self.workbench.pane(scope.pane_id) {
            Some(WorkspacePane::Inspector(inspector)) => {
                inspector.files.shared_editor_views.contains(&scope.view_id)
            }
            Some(WorkspacePane::General(workspace)) => workspace
                .editor_view_ids()
                .any(|view_id| view_id == scope.view_id),
            None => false,
        }
    }

    pub fn editor_view_scope(&self, view_id: EditorViewId) -> Option<EditorViewScope> {
        self.workbench.panes.iter().find_map(|(pane_id, pane)| {
            let contains = match pane {
                WorkspacePane::General(workspace) => workspace
                    .editor_view_ids()
                    .any(|candidate| candidate == view_id),
                WorkspacePane::Inspector(inspector) => {
                    inspector.files.shared_editor_views.contains(&view_id)
                }
            };
            contains.then_some(EditorViewScope {
                project_id: self.id,
                pane_id: *pane_id,
                view_id,
            })
        })
    }

    pub fn editor_view_at(
        &self,
        scope: EditorViewScope,
    ) -> Option<(&EditorViewState, &EditorDocument)> {
        self.accepts_editor_view_scope(scope).then(|| {
            let view = self
                .workbench
                .editor_views
                .view(scope.view_id)
                .expect("validated editor view must remain live");
            let document = self
                .services
                .documents
                .document(view.document)
                .expect("editor view document must remain live");
            (view, document)
        })
    }

    pub fn editor_view_mut_at(&mut self, scope: EditorViewScope) -> Option<&mut EditorViewState> {
        self.accepts_editor_view_scope(scope)
            .then(|| self.workbench.editor_views.view_mut(scope.view_id))
            .flatten()
    }

    pub fn update_editor_view(
        &mut self,
        scope: EditorViewScope,
        message: &EditorMessage,
    ) -> Result<Task<EditorMessage>, DocumentStoreError> {
        if !self.accepts_editor_view_scope(scope) {
            return Err(DocumentStoreError::UnknownView(scope.view_id));
        }
        self.workbench.editor_views.update_view(
            &mut self.services.documents,
            scope.view_id,
            message,
        )
    }

    pub fn open_editor_path(
        &mut self,
        path: &Path,
        wrap: bool,
    ) -> Result<EditorViewScope, FileError> {
        let root = if path.starts_with(self.inspector_browse_root()) {
            self.inspector_browse_root().to_path_buf()
        } else if self.git_root().is_some_and(|root| path.starts_with(root)) {
            self.git_root()
                .expect("validated Git containment root must remain available")
                .to_path_buf()
        } else {
            self.root().to_path_buf()
        };
        self.open_editor_path_from(&root, path, wrap)
    }

    pub fn open_editor_path_from(
        &mut self,
        root: &Path,
        path: &Path,
        wrap: bool,
    ) -> Result<EditorViewScope, FileError> {
        let inspector_scope = self.inspector_scope();
        let document = self.services.documents.open_path(&root, path)?;
        let existing = self
            .inspector_at(inspector_scope)
            .expect("project Inspector must remain live")
            .files
            .shared_editor_views
            .iter()
            .copied()
            .find(|view_id| self.workbench.editor_views.document_id(*view_id) == Some(document));
        let view_id = if let Some(view_id) = existing {
            if let Some(view) = self.workbench.editor_views.view_mut(view_id) {
                view.surface.set_wrap_enabled(wrap);
            }
            view_id
        } else {
            let syntax = self
                .services
                .documents
                .document(document)
                .expect("opened document must remain available")
                .effective_language()
                .definition
                .syntax;
            let view_id = self
                .workbench
                .editor_views
                .open_view(
                    &self.services.documents,
                    document,
                    CodeSurfaceConfig {
                        wrap_mode: WrapMode::from_enabled(wrap),
                        syntax: SyntaxId(syntax),
                        ..CodeSurfaceConfig::default()
                    },
                )
                .expect("newly opened document must be available to its editor view");
            self.inspector_at_mut(inspector_scope)
                .expect("project Inspector must remain live")
                .files
                .shared_editor_views
                .push(view_id);
            view_id
        };
        let selected_path = self
            .services
            .documents
            .document(document)
            .map(|document| document.path.clone());
        let files = &mut self
            .inspector_at_mut(inspector_scope)
            .expect("project Inspector must remain live")
            .files;
        files.active_shared_editor_view = Some(view_id);
        files.selected_path = selected_path;
        files.error = None;
        files.load_state = crate::files::LoadState::Ready;
        Ok(self
            .editor_view_scope(view_id)
            .expect("new editor view must have a valid project scope"))
    }

    pub fn active_editor_scope(&self) -> Option<EditorViewScope> {
        if let Some(workspace) = self.workbench.general_at(self.workbench.active_pane)
            && let Some(view_id) = workspace.active_editor_view_id()
        {
            return Some(EditorViewScope {
                project_id: self.id,
                pane_id: self.workbench.active_pane,
                view_id,
            });
        }
        self.inspector_at(self.inspector_scope())?
            .files
            .active_shared_editor_view
            .and_then(|view_id| self.editor_view_scope(view_id))
    }

    pub fn active_editor_document(&self) -> Option<&EditorDocument> {
        self.active_editor_scope()
            .and_then(|scope| self.editor_view_at(scope))
            .map(|(_, document)| document)
    }

    pub fn inspector_close_document(&self, view: EditorViewId) -> Option<&EditorDocument> {
        let files = &self.inspector_at(self.inspector_scope())?.files;
        if !files.shared_editor_views.contains(&view) {
            return None;
        }
        self.services
            .documents
            .document(self.workbench.editor_views.document_id(view)?)
    }

    pub fn release_editor_view(&mut self, view: EditorViewId) {
        let Some(closed) = self.workbench.editor_views.close_view(view) else {
            return;
        };
        let id = closed.document;
        if self
            .workbench
            .editor_views
            .view_ids_for_documents(&[id])
            .is_empty()
        {
            self.services
                .documents
                .discard_documents(&mut self.workbench.editor_views, &[id]);
        }
    }

    pub fn close_inspector_editor(
        &mut self,
        view: EditorViewId,
        decision: crate::files::CloseDecision,
        overwrite: bool,
    ) -> SaveOutcome {
        use crate::files::CloseDecision;
        let Some(document) = self.inspector_close_document(view) else {
            return SaveOutcome::Failed("Editor tab is no longer available".to_owned());
        };
        let id = document.id;
        match decision {
            CloseDecision::Cancel => return SaveOutcome::Saved,
            CloseDecision::Save if document.is_modified() => {
                let outcome = self.services.documents.save(id, overwrite);
                if !matches!(outcome, SaveOutcome::Saved) {
                    return outcome;
                }
            }
            _ => {}
        }
        self.inspector_at_mut(self.inspector_scope())
            .expect("validated Inspector")
            .files
            .close_shared_editor_view(view);
        self.release_editor_view(view);
        SaveOutcome::Saved
    }

    pub fn save_active_editor(&mut self, overwrite: bool) -> SaveOutcome {
        let Some(scope) = self.active_editor_scope() else {
            return SaveOutcome::Saved;
        };
        let Some(document_id) = self.workbench.editor_views.document_id(scope.view_id) else {
            return SaveOutcome::Failed("Document is no longer available".to_owned());
        };
        self.services.documents.save(document_id, overwrite)
    }

    pub fn resolve_editor_external(
        &mut self,
        scope: EditorViewScope,
        decision: ExternalDecision,
    ) -> Result<(), FileError> {
        if !self.accepts_editor_view_scope(scope) {
            return Ok(());
        }
        let Some(document_id) = self.workbench.editor_views.document_id(scope.view_id) else {
            return Ok(());
        };
        let deleted_path = self
            .services
            .documents
            .document(document_id)
            .filter(|document| {
                decision == ExternalDecision::ReloadDisk
                    && document.external_conflict == Some(crate::files::ExternalConflict::Deleted)
            })
            .map(|document| document.path.clone());
        if let Some(path) = deleted_path {
            self.discard_documents_under(&path);
            return Ok(());
        }
        self.services.documents.resolve_external(
            &mut self.workbench.editor_views,
            document_id,
            decision,
        )
    }

    pub fn has_modified_documents(&self) -> bool {
        self.services.documents.has_modified()
    }

    pub fn has_modified_documents_outside(&self, root: &Path) -> bool {
        self.services.documents.has_modified_outside(root)
    }

    pub fn save_modified_documents(&mut self, outside_root: Option<&Path>) -> Result<(), String> {
        self.services.documents.save_modified(outside_root)
    }

    pub fn modified_document_paths_under(&self, root: &Path) -> Vec<PathBuf> {
        self.services.documents.modified_paths_under(root)
    }

    pub fn save_modified_documents_under(&mut self, root: &Path) -> Result<(), String> {
        self.services.documents.save_modified_under(root)
    }

    pub fn discard_documents_under(&mut self, root: &Path) {
        let removed = self
            .services
            .documents
            .discard_under(&mut self.workbench.editor_views, root);
        if removed.is_empty() {
            return;
        }
        for (_, pane) in self.general_workspaces_mut() {
            for view in &removed {
                if let Some(tab) = pane.workspace_tab_id_for_editor(*view) {
                    pane.close_workspace_tab(tab);
                }
            }
        }
        for (_, inspector) in self.workbench.inspector_workspaces_mut() {
            inspector
                .files
                .shared_editor_views
                .retain(|view_id| !removed.contains(view_id));
            if inspector
                .files
                .active_shared_editor_view
                .is_some_and(|view_id| removed.contains(&view_id))
            {
                inspector.files.active_shared_editor_view =
                    inspector.files.shared_editor_views.first().copied();
            }
            inspector.files.pending_shared_editor_close = None;
        }
    }

    pub fn apply_editor_file_operation(&mut self, result: &FileOperationResult) {
        let affected = self.services.documents.apply_file_operation(result);
        for document_id in affected {
            if let Some(document) = self.services.documents.document(document_id) {
                self.workbench
                    .editor_views
                    .set_document_syntax(document_id, document.editor_syntax());
                if !document.supports_markdown_preview() {
                    self.workbench
                        .editor_views
                        .leave_markdown_preview(document_id);
                }
            }
        }
    }

    pub fn set_editor_annotations(
        &mut self,
        annotations: &HashMap<PathBuf, Vec<crate::ui::code_surface::CodeAnnotation>>,
    ) {
        self.workbench
            .editor_views
            .set_annotations_for_paths(&self.services.documents, annotations);
    }

    pub fn open_document_content(&self, path: &Path) -> Option<&str> {
        let document = self.services.documents.document_for_path(path)?;
        self.services
            .documents
            .document(document)
            .map(crate::documents::EditorDocument::content)
    }

    pub fn set_editor_wrap_enabled(&mut self, enabled: bool) {
        self.workbench.editor_views.set_wrap_enabled(enabled);
    }

    pub fn refresh_editor_theme(&mut self) {
        self.workbench.editor_views.refresh_theme();
    }

    pub fn refresh_editor_font(&mut self) {
        self.workbench.editor_views.refresh_font();
    }

    pub fn git_repository(&self) -> &GitRepositoryService {
        &self.services.git
    }

    pub fn git_repository_mut(&mut self) -> &mut GitRepositoryService {
        &mut self.services.git
    }

    pub fn reconcile_git_catalog_presentation(&mut self, completed: bool) -> HashSet<PathBuf> {
        let catalog = &self.services.git.catalog;
        for (_, inspector) in self.workbench.inspector_workspaces_mut() {
            inspector.git.sync_catalog_filter(catalog);
            let selected_exists = inspector
                .git
                .selected_path
                .as_ref()
                .is_some_and(|selected| catalog.index_of_path(selected).is_some());
            if inspector.git.selected_path.is_none() || (completed && !selected_exists) {
                inspector.git.selected_path =
                    catalog.records.first().map(|review| review.path.clone());
                inspector.git.selected_source = None;
            }
            if !inspector.git.expansion_initialized && !catalog.records.is_empty() {
                inspector.git.expanded_paths = catalog.default_expanded_paths();
                inspector.git.expansion_initialized = true;
            }
        }
        self.inspector_at(self.inspector_scope())
            .map(|inspector| inspector.git.expanded_paths.clone())
            .unwrap_or_default()
    }

    pub fn set_git_catalog_filter(&mut self, query: String) -> Vec<PathBuf> {
        let catalog = &self.services.git.catalog;
        let scope = InspectorWorkspaceScope {
            project_id: self.id,
            pane_id: self.workbench.primary_inspector_id(),
            instance_id: self.workbench.primary_inspector_instance_id(),
        };
        let Some(inspector) = self
            .workbench
            .inspector_at_mut(scope.pane_id, scope.instance_id)
        else {
            return Vec::new();
        };
        inspector.git.set_catalog_filter(query, catalog);
        inspector.git.catalog_paths_in_range(catalog, 0, 48)
    }

    pub fn git_catalog_paths_in_range(&self, start: usize, count: usize) -> Vec<PathBuf> {
        let scope = self.inspector_scope();
        self.inspector_at(scope)
            .map(|inspector| {
                inspector
                    .git
                    .catalog_paths_in_range(&self.services.git.catalog, start, count)
            })
            .unwrap_or_default()
    }

    pub fn set_inspector_intent(&mut self, intent: InspectorIntent) {
        self.workbench.set_inspector_intent(intent);
    }

    pub fn set_preferred_inspector_fraction(&mut self, fraction: f32) {
        self.workbench.set_preferred_inspector_fraction(fraction);
    }

    pub const fn inspector_placement(&self) -> InspectorPanePlacement {
        self.workbench.inspector_placement()
    }

    pub fn spawn(
        id: ProjectId,
        root: PathBuf,
        next_tab_id: &mut TabId,
        config: &CandidateConfig,
        inspector_scope_source: InspectorScopeSource,
    ) -> Result<Self> {
        let root = root.canonicalize().unwrap_or(root);
        let terminal = PaneWorkspace::spawn_initial(next_tab_id, root.clone(), config)?;
        Ok(Self::from_terminal(
            id,
            root,
            terminal,
            inspector_scope_source,
            false,
        ))
    }

    pub fn from_terminal_tab(
        id: ProjectId,
        root: PathBuf,
        entry: WorkspaceTabEntry,
        runtime: TerminalRuntimeScope,
    ) -> Self {
        let mut project = Self::from_terminal(
            id,
            root,
            PaneWorkspace {
                active_tab_id: Some(entry.id),
                tabs: vec![entry],
                presentation: PaneWorkspacePresentation::default(),
            },
            InspectorScopeSource::ProjectRoot,
            false,
        );
        project.moved_terminal = Some(runtime);
        project
    }

    pub fn standalone(id: ProjectId, root: PathBuf) -> Self {
        Self::from_terminal(
            id,
            root,
            PaneWorkspace {
                tabs: Vec::new(),
                active_tab_id: None,
                presentation: PaneWorkspacePresentation::default(),
            },
            InspectorScopeSource::FollowTerminal,
            true,
        )
    }

    fn from_terminal(
        id: ProjectId,
        root: PathBuf,
        terminal: PaneWorkspace,
        inspector_scope_source: InspectorScopeSource,
        terminal_workspace: bool,
    ) -> Self {
        Self {
            moved_terminal: None,
            terminal_workspace,
            id,
            services: ProjectServices {
                root_state: ProjectRootState::Ready(ProjectRootRuntime::placeholder(root.clone())),
                inspector_context: InspectorContextRuntimeState::Ready(
                    InspectorContextRuntime::placeholder(root.clone()),
                ),
                git: GitRepositoryService::default(),
                documents: DocumentStore::default(),
                agent_sessions: AgentSessionRegistry::default(),
                previews: PreviewRegistry::default(),
            },
            workbench: ProjectWorkbench::new(
                terminal,
                InspectorWorkspace {
                    id: InspectorInstanceId(1),
                    mode: InspectorMode::Files,
                    context: InspectorContextState::new(inspector_scope_source),
                    utility_intent: InspectorUtilityIntent::FollowInspector,
                    presentation: InspectorWorkspacePresentation::default(),
                    agent_sessions: AgentSessionsPresentation::default(),
                    files: FilesState::default(),
                    git: GitWorkspaceState::default(),
                    previews: InspectorPreviewState::default(),
                },
                InspectorPanePlacement::default(),
            ),
        }
    }

    pub fn restore(
        state: &PersistedProject,
        legacy_inspector_visible: bool,
        next_tab_id: &mut TabId,
        config: &CandidateConfig,
        warnings: &mut Vec<String>,
    ) -> Result<Self> {
        let (root, git_discovery) = if state.terminal_workspace {
            let (root, warning) = crate::persistence::default_project_directory(config);
            warnings.extend(warning);
            (root, GitRepositoryDiscovery::NotRepository)
        } else {
            let root = state.root.canonicalize().with_context(|| {
                format!("saved project is unavailable: {}", state.root.display())
            })?;
            let discovery = restored_git_discovery(state.git_root.as_deref(), &root);
            (root, discovery)
        };
        let inspector_mode = match state.inspector_mode {
            InspectorMode::Preview | InspectorMode::SkillsHooks | InspectorMode::Mcp => {
                InspectorMode::Files
            }
            mode => mode,
        };
        let mut files = FilesState::default();
        files.filter_query = state.files.filter_query.clone();
        files.expanded_directories = state
            .files
            .expanded_directories
            .iter()
            .filter_map(|path| path.canonicalize().ok())
            .filter(|path| path.starts_with(&root))
            .collect();
        let mut provisional_runtime = ProjectRootRuntime::placeholder(root.clone());
        provisional_runtime.display_name = state.name.clone();
        let mut documents = DocumentStore::default();
        let mut previews = PreviewRegistry::default();
        let mut allowed_preview_roots = vec![root.clone()];
        if let Some(custom_root) = state
            .inspector_context
            .custom_folder
            .as_ref()
            .and_then(|root| root.canonicalize().ok())
        {
            allowed_preview_roots.push(custom_root);
        }
        let restored_general = if let Some(workbench) = state.workbench.as_ref() {
            PersistedWorkbenchPersistenceAdapter::restore(
                workbench,
                &root,
                next_tab_id,
                config,
                &mut documents,
                &mut previews,
                &allowed_preview_roots,
                warnings,
            )?
        } else {
            RestoredGeneralWorkbench {
                primary_id: ProjectWorkbench::PRIMARY_GENERAL,
                primary: PrimaryPanePersistenceAdapter::restore(
                    state,
                    &root,
                    next_tab_id,
                    config,
                    warnings,
                )?,
                additional: Vec::new(),
                layout: WorkspaceLayoutNode::Leaf(ProjectWorkbench::PRIMARY_GENERAL),
                active_pane: ProjectWorkbench::PRIMARY_GENERAL,
                editor_views: EditorViewRegistry::default(),
            }
        };
        let inspector = InspectorWorkspace {
            id: InspectorInstanceId(1),
            mode: inspector_mode,
            context: InspectorContextState::new(if state.terminal_workspace {
                InspectorScopeSource::FollowTerminal
            } else {
                state.inspector_context.source.clone()
            }),
            utility_intent: state.inspector_utility_intent,
            presentation: InspectorWorkspacePresentation::default(),
            agent_sessions: AgentSessionsPresentation {
                query: state.agent_sessions.query.clone(),
                selected_target: state
                    .agent_sessions
                    .selected_session
                    .clone()
                    .map(AgentSessionTarget::Catalog),
                selected_session: state.agent_sessions.selected_session.clone(),
                expanded_providers: state
                    .agent_sessions
                    .expanded_providers
                    .iter()
                    .cloned()
                    .collect(),
                provider_expansion_initialized: !state.agent_sessions.expanded_providers.is_empty(),
                new_session_menu_open: false,
                action_menu_target: None,
            },
            files,
            git: GitWorkspaceState {
                selected_path: state.git.selected_path.clone(),
                selected_source: state.git.selected_source,
                expanded_paths: state.git.expanded_paths.iter().cloned().collect(),
                expansion_initialized: state.git.expansion_initialized,
                commit_draft: crate::git::GitCommitDraft {
                    subject: state.git.commit_message.clone(),
                    body: state.git.commit_body.clone(),
                },
                branch_input: state.git.branch_input.clone(),
                recent_branches: state.git.recent_branches.clone(),
                ..GitWorkspaceState::default()
            },
            previews: InspectorPreviewState::default(),
        };
        let workbench = ProjectWorkbench::restore(
            restored_general,
            inspector,
            PrimaryInspectorPersistenceAdapter::restore_placement(state, legacy_inspector_visible),
        )?;
        let mut project = Self {
            moved_terminal: None,
            terminal_workspace: state.terminal_workspace,
            id: state.id,
            services: ProjectServices {
                root_state: ProjectRootState::Ready(provisional_runtime),
                inspector_context: InspectorContextRuntimeState::Ready(InspectorContextRuntime {
                    generation: RootGeneration::default(),
                    browse_root: root.clone(),
                    file_index: FileIndex::loading(0),
                    file_watcher: None,
                    watchers_suspended: false,
                    git_metadata_watcher: None,
                    git_discovery: git_discovery.clone(),
                }),
                git: GitRepositoryService::default(),
                documents,
                agent_sessions: AgentSessionRegistry::default(),
                previews,
            },
            workbench,
        };
        let inspector_scope = project.inspector_scope();
        for saved in &state.inspector_previews.views {
            if project.services.previews.get(saved.view_id).is_some() {
                warnings.push(format!(
                    "ignored duplicate Preview identity {} in the Inspector",
                    saved.view_id.0
                ));
                continue;
            }
            match revalidate_persisted_location(&saved.location, &allowed_preview_roots) {
                Ok(location) => {
                    project.services.previews.insert(PreviewViewState::restore(
                        saved.view_id,
                        location,
                        Some(saved.title.clone()),
                    ));
                    project
                        .inspector_at_mut(inspector_scope)
                        .expect("restored Inspector scope must remain live")
                        .previews
                        .open(saved.view_id);
                }
                Err(error) => warnings.push(format!(
                    "could not restore Inspector Preview {}: {error}",
                    saved.title
                )),
            }
        }
        if let Some(active) = state.inspector_previews.active {
            project
                .inspector_at_mut(inspector_scope)
                .expect("restored Inspector scope must remain live")
                .previews
                .select(active);
        }
        PrimaryEditorPersistenceAdapter::restore(&mut project, state, config, warnings);
        {
            let inspector = project
                .inspector_at_mut(inspector_scope)
                .expect("restored Inspector scope must remain live");
            inspector.context.custom_folder = state.inspector_context.custom_folder.clone();
            for context in state.inspector_context.browse_contexts.iter().take(16) {
                inspector.context.browse_states.insert(
                    context.root.clone(),
                    FilesContextState {
                        filter_query: context.filter_query.clone(),
                        expanded_directories: context
                            .expanded_directories
                            .iter()
                            .cloned()
                            .collect(),
                        selected_path: context.selected_path.clone(),
                        tree_scroll: context.tree_scroll,
                    },
                );
            }
            for context in state.inspector_context.repository_contexts.iter().take(16) {
                inspector.context.repository_states.insert(
                    context.root.clone(),
                    GitContextState {
                        selected_path: context.selected_path.clone(),
                        selected_source: context.selected_source,
                        expanded_paths: context.expanded_paths.iter().cloned().collect(),
                        expansion_initialized: context.expansion_initialized,
                        review_scroll: context.review_scroll,
                        commit_subject: context.commit_message.clone(),
                        commit_body: context.commit_body.clone(),
                        branch_input: context.branch_input.clone(),
                        recent_branches: context.recent_branches.clone(),
                    },
                );
            }
        }
        Ok(project)
    }

    pub fn active_working_directory(&self) -> Option<&Path> {
        self.active_terminal_pane_scope()
            .and_then(|scope| self.general_at(scope))
            .and_then(PaneWorkspace::active_working_directory)
    }

    pub fn root(&self) -> &Path {
        &self.services.root_state.runtime().root
    }

    pub fn name(&self) -> &str {
        if self.terminal_workspace {
            "Terminal"
        } else {
            &self.services.root_state.runtime().display_name
        }
    }

    pub fn git_root(&self) -> Option<&Path> {
        self.services
            .inspector_context
            .runtime()
            .git_discovery
            .root()
    }

    pub fn git_repository_discovery(&self) -> &GitRepositoryDiscovery {
        &self.services.inspector_context.runtime().git_discovery
    }

    pub fn apply_git_repository_discovery(
        &mut self,
        generation: RootGeneration,
        inspected_path: &Path,
        discovery: GitRepositoryDiscovery,
    ) -> Result<bool, String> {
        let runtime = self.services.inspector_context.runtime_mut();
        if runtime.generation != generation || runtime.browse_root != inspected_path {
            return Ok(false);
        }
        let watcher = if discovery.root().is_some() {
            Some(GitMetadataWatcher::start(inspected_path).map_err(|error| error.to_string())?)
        } else {
            None
        };
        let preserve_initialization_error = discovery.root().is_none();
        runtime.git_discovery = discovery;
        runtime.git_metadata_watcher = watcher;
        let initialization_error = preserve_initialization_error
            .then(|| self.services.git.initialization_error.clone())
            .flatten();
        self.services.git = GitRepositoryService::default();
        self.services.git.initialization_error = initialization_error;
        Ok(true)
    }

    pub fn file_index(&self) -> &FileIndex {
        &self.services.inspector_context.runtime().file_index
    }

    pub fn file_index_mut(&mut self) -> &mut FileIndex {
        &mut self.services.inspector_context.runtime_mut().file_index
    }

    /// Terminal may be rooted at home. Only sample paths already in use.
    pub fn terminal_refresh_paths(&self) -> Vec<PathBuf> {
        if !self.terminal_workspace || self.watchers_suspended() {
            return Vec::new();
        }
        let mut paths: Vec<_> = self.services.documents.open_paths().cloned().collect();
        if self.inspector_placement().intent != InspectorIntent::Closed
            || self
                .inspector_at(self.inspector_scope())
                .is_some_and(|inspector| {
                    inspector.utility_intent == InspectorUtilityIntent::Visible
                        || inspector.files.quick_open_visible
                })
        {
            paths.extend(self.file_index().loaded_directories().cloned());
        }
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    pub fn file_watcher(&self) -> Option<&ProjectFileWatcher> {
        self.services
            .inspector_context
            .runtime()
            .file_watcher
            .as_ref()
    }

    /// Starts a search-catalog load when search needs one (never loaded,
    /// failed, or stale). Returns `None` when the current catalog is usable or
    /// a load is already in flight.
    pub fn request_search_catalog(&mut self) -> Option<CatalogLoadRequest> {
        if self.terminal_workspace
            && (self.terminal_inspector_target().is_some()
                || !matches!(
                    self.services.inspector_context,
                    InspectorContextRuntimeState::Ready(_)
                ))
        {
            return None;
        }
        let runtime = self.services.inspector_context.runtime_mut();
        if !runtime.file_index.needs_catalog() {
            return None;
        }
        let generation = runtime.file_index.begin_catalog_load();
        Some(CatalogLoadRequest {
            root: runtime.browse_root.clone(),
            generation,
        })
    }

    pub fn apply_search_catalog(
        &mut self,
        generation: u64,
        result: Result<SearchCatalog, String>,
    ) -> bool {
        self.services
            .inspector_context
            .runtime_mut()
            .file_index
            .apply_catalog(generation, result)
    }

    pub fn watchers_suspended(&self) -> bool {
        self.services.inspector_context.runtime().watchers_suspended
    }

    /// Releases this project's filesystem watchers while it is in the
    /// background. Nothing on disk is watched or indexed for it until
    /// [`Self::resume_watchers`] runs.
    pub fn suspend_watchers(&mut self) {
        let runtime = self.services.inspector_context.runtime_mut();
        if runtime.watchers_suspended {
            return;
        }
        runtime.file_watcher = None;
        runtime.git_metadata_watcher = None;
        runtime.watchers_suspended = true;
        self.services.agent_sessions.release_metadata_watchers();
    }

    /// Recreates watchers for a project that became active. Returns the
    /// loaded folders to reload, since changes while suspended were not
    /// observed; the search catalog is marked stale for the same reason.
    pub fn resume_watchers(&mut self) -> Vec<PathBuf> {
        self.services.agent_sessions.resume_metadata_watchers();
        let runtime = self.services.inspector_context.runtime_mut();
        if !runtime.watchers_suspended {
            return Vec::new();
        }
        runtime.watchers_suspended = false;
        if !self.terminal_workspace {
            runtime.file_watcher = ProjectFileWatcher::start(&runtime.browse_root).ok();
        }
        runtime.git_metadata_watcher = runtime
            .git_discovery
            .root()
            .and_then(|_| GitMetadataWatcher::start(&runtime.browse_root).ok());
        runtime.file_index.mark_catalog_stale();
        runtime.file_index.invalidate_loaded_directories()
    }

    pub fn git_metadata_watcher(&self) -> Option<&GitMetadataWatcher> {
        self.services
            .inspector_context
            .runtime()
            .git_metadata_watcher
            .as_ref()
    }

    pub fn root_generation(&self) -> RootGeneration {
        self.services.root_state.runtime().generation
    }

    pub fn inspector_context_generation(&self) -> RootGeneration {
        self.services.inspector_context.runtime().generation
    }

    pub fn inspector_browse_root(&self) -> &Path {
        &self.services.inspector_context.runtime().browse_root
    }

    pub fn requested_root_generation(&self) -> Option<RootGeneration> {
        match &self.services.root_state {
            ProjectRootState::Retargeting { generation, .. } => Some(*generation),
            ProjectRootState::Ready(_) | ProjectRootState::Error { .. } => None,
        }
    }

    pub fn begin_root_retarget(&mut self, requested_root: PathBuf) -> RootGeneration {
        let generation = self
            .requested_root_generation()
            .unwrap_or_else(|| self.root_generation())
            .next();
        let current = self.services.root_state.take_runtime();
        for (_, inspector) in self.workbench.inspector_workspaces_mut() {
            inspector.files.load_state = crate::files::LoadState::Loading;
            inspector.files.error = None;
        }
        self.services.root_state = ProjectRootState::Retargeting {
            generation,
            requested_root,
            current: Box::new(current),
        };
        generation
    }

    pub fn root_status_message(&self) -> Option<String> {
        match &self.services.root_state {
            ProjectRootState::Ready(_) => None,
            ProjectRootState::Retargeting { requested_root, .. } => {
                Some(format!("Retargeting to {}", requested_root.display()))
            }
            ProjectRootState::Error { message, .. } => Some(message.clone()),
        }
    }

    pub fn apply_root_runtime(&mut self, prepared: PreparedProjectRoot) -> bool {
        if self.requested_root_generation() != Some(prepared.identity.generation) {
            return false;
        }

        let root_changed = self.root() != prepared.identity.root;
        for (_, inspector) in self.workbench.inspector_workspaces_mut() {
            if root_changed {
                inspector.files.filter_query.clear();
                inspector.files.expanded_directories.clear();
            } else {
                inspector
                    .files
                    .expanded_directories
                    .retain(|path| path.starts_with(&prepared.identity.root));
            }
            inspector.files.selected_path = inspector
                .files
                .selected_path
                .take()
                .filter(|path| path.starts_with(&prepared.identity.root));
            inspector.files.error = match &prepared.inspector.file_index.status {
                FileIndexStatus::Error(message) => Some(message.clone()),
                FileIndexStatus::Idle
                | FileIndexStatus::Loading
                | FileIndexStatus::Ready { .. } => None,
            };
            inspector.files.load_state = crate::files::LoadState::Ready;
            inspector.git = GitWorkspaceState::default();
            inspector.context.followed_terminal = None;
            inspector.context.generation = prepared.inspector.generation;
        }
        let primary_scope = self.inspector_scope();
        let mut inspector_runtime = prepared.inspector;
        let files = &self
            .inspector_at(primary_scope)
            .expect("primary Inspector scope must remain live")
            .files;
        inspector_runtime.file_index.set_view_state(
            files.expanded_directories.clone(),
            files.filter_query.clone(),
        );
        self.services.git = GitRepositoryService::default();
        self.services.root_state = ProjectRootState::Ready(prepared.identity);
        self.services.inspector_context = InspectorContextRuntimeState::Ready(inspector_runtime);
        true
    }

    pub fn reject_root_runtime(&mut self, generation: RootGeneration, message: String) -> bool {
        if self.requested_root_generation() != Some(generation) {
            return false;
        }
        let current = self.services.root_state.take_runtime();
        for (_, inspector) in self.workbench.inspector_workspaces_mut() {
            inspector.files.error = Some(message.clone());
        }
        self.services.root_state = ProjectRootState::Error {
            current: Box::new(current),
            message,
        };
        true
    }

    fn snapshot_inspector_context(&mut self) {
        let browse_root = self.inspector_browse_root().to_path_buf();
        let git_root = self.git_root().map(Path::to_path_buf);
        let scope = self.inspector_scope();
        let inspector = self
            .inspector_at_mut(scope)
            .expect("singleton Inspector scope must remain live");
        inspector.context.browse_states.insert(
            browse_root,
            FilesContextState {
                filter_query: inspector.files.filter_query.clone(),
                expanded_directories: inspector.files.expanded_directories.clone(),
                selected_path: inspector.files.selected_path.clone(),
                tree_scroll: inspector.files.tree_scroll_y,
            },
        );
        if let Some(git_root) = git_root {
            inspector.context.repository_states.insert(
                git_root,
                GitContextState {
                    selected_path: inspector.git.selected_path.clone(),
                    selected_source: inspector.git.selected_source,
                    expanded_paths: inspector.git.expanded_paths.clone(),
                    expansion_initialized: inspector.git.expansion_initialized,
                    review_scroll: 0.0,
                    commit_subject: inspector.git.commit_draft.subject.clone(),
                    commit_body: inspector.git.commit_draft.body.clone(),
                    branch_input: inspector.git.branch_input.clone(),
                    recent_branches: inspector.git.recent_branches.clone(),
                },
            );
        }
    }

    pub fn begin_inspector_context_transition(
        &mut self,
        source: InspectorScopeSource,
        requested_root: PathBuf,
        followed_terminal: Option<TerminalTabScope>,
    ) -> RootGeneration {
        self.snapshot_inspector_context();
        let generation = match &self.services.inspector_context {
            InspectorContextRuntimeState::Retargeting { generation, .. } => generation.next(),
            InspectorContextRuntimeState::Ready(runtime) => runtime.generation.next(),
            InspectorContextRuntimeState::Error { current, .. } => current.generation.next(),
        };
        let current = self.services.inspector_context.take_runtime();
        let scope = self.inspector_scope();
        let inspector = self
            .inspector_at_mut(scope)
            .expect("singleton Inspector scope must remain live");
        if let InspectorScopeSource::Custom(path) = &source {
            inspector.context.custom_folder = Some(path.clone());
        }
        inspector.context.source = source;
        if let InspectorScopeSource::Custom(path) = &inspector.context.source {
            inspector.context.custom_folder = Some(path.clone());
        }
        inspector.context.followed_terminal = followed_terminal;
        inspector.context.last_requested_root = Some(requested_root.clone());
        inspector.context.generation = generation;
        inspector.files.load_state = crate::files::LoadState::Loading;
        inspector.files.error = None;
        self.services.inspector_context = InspectorContextRuntimeState::Retargeting {
            generation,
            requested_root,
            current: Box::new(current),
        };
        generation
    }

    pub fn requested_inspector_context_generation(&self) -> Option<RootGeneration> {
        match &self.services.inspector_context {
            InspectorContextRuntimeState::Retargeting { generation, .. } => Some(*generation),
            InspectorContextRuntimeState::Ready(_) | InspectorContextRuntimeState::Error { .. } => {
                None
            }
        }
    }

    pub fn apply_inspector_context_runtime(
        &mut self,
        mut runtime: InspectorContextRuntime,
    ) -> bool {
        if self.requested_inspector_context_generation() != Some(runtime.generation) {
            return false;
        }
        let scope = self.inspector_scope();
        let inspector = self
            .inspector_at_mut(scope)
            .expect("singleton Inspector scope must remain live");
        let files_state = inspector
            .context
            .browse_states
            .remove(&runtime.browse_root)
            .unwrap_or_default();
        inspector.files.filter_query = files_state.filter_query;
        inspector.files.expanded_directories = files_state.expanded_directories;
        inspector.files.selected_path = files_state.selected_path;
        inspector.files.tree_scroll_y = files_state.tree_scroll;
        inspector.files.load_state = crate::files::LoadState::Ready;
        inspector.files.error = match &runtime.file_index.status {
            FileIndexStatus::Error(message) => Some(message.clone()),
            FileIndexStatus::Idle | FileIndexStatus::Loading | FileIndexStatus::Ready { .. } => {
                None
            }
        };
        inspector.git = runtime
            .git_discovery
            .root()
            .map(Path::to_path_buf)
            .and_then(|root| inspector.context.repository_states.remove(&root))
            .map(|state| GitWorkspaceState {
                selected_path: state.selected_path,
                selected_source: state.selected_source,
                expanded_paths: state.expanded_paths,
                expansion_initialized: state.expansion_initialized,
                commit_draft: crate::git::GitCommitDraft {
                    subject: state.commit_subject,
                    body: state.commit_body,
                },
                branch_input: state.branch_input,
                recent_branches: state.recent_branches,
                ..GitWorkspaceState::default()
            })
            .unwrap_or_default();
        inspector.context.generation = runtime.generation;
        runtime.file_index.set_view_state(
            inspector.files.expanded_directories.clone(),
            inspector.files.filter_query.clone(),
        );
        self.services.git = GitRepositoryService::default();
        self.services.inspector_context = InspectorContextRuntimeState::Ready(runtime);
        true
    }

    pub fn reject_inspector_context_runtime(
        &mut self,
        generation: RootGeneration,
        message: String,
    ) -> bool {
        if self.requested_inspector_context_generation() != Some(generation) {
            return false;
        }
        let current = self.services.inspector_context.take_runtime();
        let scope = self.inspector_scope();
        self.inspector_at_mut(scope)
            .expect("singleton Inspector scope must remain live")
            .files
            .error = Some(message.clone());
        self.services.inspector_context = InspectorContextRuntimeState::Error {
            current: Box::new(current),
            message,
        };
        true
    }

    pub fn inspector_scope_source(&self) -> &InspectorScopeSource {
        let scope = self.inspector_scope();
        &self
            .inspector_at(scope)
            .expect("singleton Inspector scope must remain live")
            .context
            .source
    }

    pub fn set_inspector_scope_source(&mut self, source: InspectorScopeSource) {
        let scope = self.inspector_scope();
        let inspector = self
            .inspector_at_mut(scope)
            .expect("singleton Inspector scope must remain live");
        inspector.context.source = source;
        inspector.context.followed_terminal = None;
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum InspectorFeature {
    Git,
    Files,
    AgentSessions,
    Preview,
    SkillsHooks,
    Mcp,
}

pub type InspectorMode = InspectorFeature;

fn restored_git_discovery(saved: Option<&Path>, watched_root: &Path) -> GitRepositoryDiscovery {
    if let Some(saved) = saved.and_then(|path| path.canonicalize().ok()) {
        let discovery = discover_git_repository(&saved);
        if discovery.root() == Some(saved.as_path()) {
            return discovery;
        }
    }
    discover_git_repository(watched_root)
}

fn display_name(root: &Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("project")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_catalog_loads_on_demand_and_file_changes_only_mark_it_stale() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("src")).unwrap();
        std::fs::write(root.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            99,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        project.services.inspector_context = InspectorContextRuntimeState::Ready(
            InspectorContextRuntime::prepare(
                root.path().to_path_buf(),
                RootGeneration::default(),
                true,
            )
            .unwrap(),
        );
        assert_eq!(project.file_index().status, FileIndexStatus::Idle);

        let request = project
            .request_search_catalog()
            .expect("the first search loads a catalog");
        assert!(
            project.request_search_catalog().is_none(),
            "one load at a time"
        );
        let catalog = crate::files::load_search_catalog(&request.root).unwrap();
        assert!(project.apply_search_catalog(request.generation, Ok(catalog)));
        assert!(matches!(
            project.file_index().status,
            FileIndexStatus::Ready {
                files: 1,
                partial: false
            }
        ));
        assert!(
            project.request_search_catalog().is_none(),
            "fresh catalog is reused"
        );

        project.file_index_mut().mark_catalog_stale();
        assert!(
            project.request_search_catalog().is_none(),
            "stale reloads are spaced out while a folder keeps changing"
        );
        project.file_index_mut().expire_catalog_reload_interval();
        let reload = project
            .request_search_catalog()
            .expect("a stale catalog reloads on the next search");
        assert!(
            matches!(project.file_index().status, FileIndexStatus::Ready { .. }),
            "the previous catalog stays presented while reloading"
        );
        assert!(!project.apply_search_catalog(reload.generation - 1, Ok(SearchCatalog::default())));
    }

    #[test]
    fn suspended_projects_release_watchers_and_resume_with_a_bounded_refresh() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("src")).unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            98,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        project.services.inspector_context = InspectorContextRuntimeState::Ready(
            InspectorContextRuntime::prepare(
                root.path().to_path_buf(),
                RootGeneration::default(),
                true,
            )
            .unwrap(),
        );
        assert!(project.file_watcher().is_some());

        project.suspend_watchers();
        assert!(project.watchers_suspended());
        assert!(project.file_watcher().is_none());
        assert!(project.git_metadata_watcher().is_none());

        let reload = project.resume_watchers();
        assert!(!project.watchers_suspended());
        assert!(project.file_watcher().is_some());
        assert_eq!(reload, vec![root.path().canonicalize().unwrap()]);
        assert!(project.resume_watchers().is_empty(), "resume is idempotent");
    }

    #[test]
    fn pending_agent_identity_is_adopted_once_for_the_same_provider() {
        let provider = AgentProviderId::new("opencode");
        let mut tab = AgentTab::dormant(
            provider.clone(),
            None,
            "New OpenCode".to_owned(),
            PathBuf::from("/tmp/repo"),
        );
        tab.session_discovery_started_at_ms = Some(100);
        let runtime_generation = tab.runtime_generation();
        let key = AgentSessionKey {
            provider: provider.clone(),
            native_id: "session-1".to_owned(),
        };

        assert!(!tab.adopt_session_identity(
            AgentSessionKey {
                provider: AgentProviderId::new("claude"),
                native_id: "wrong-provider".to_owned(),
            },
            "Wrong provider".to_owned(),
        ));
        assert_eq!(tab.session, None);
        assert_eq!(tab.session_discovery_started_at_ms(), Some(100));
        assert!(tab.adopt_session_identity(key.clone(), "Friendly greeting".to_owned()));
        assert_eq!(tab.session, Some(key));
        assert_eq!(tab.title, "Friendly greeting");
        assert_eq!(tab.runtime_generation(), runtime_generation);
        assert_eq!(tab.session_discovery_started_at_ms(), None);
        assert!(!tab.adopt_session_identity(
            AgentSessionKey {
                provider,
                native_id: "session-2".to_owned(),
            },
            "Wrong session".to_owned(),
        ));
    }

    #[test]
    fn bound_agent_title_refreshes_from_native_session_metadata() {
        let key = AgentSessionKey {
            provider: AgentProviderId::new("claude-code"),
            native_id: "session-1".to_owned(),
        };
        let mut tab = AgentTab::dormant(
            key.provider.clone(),
            Some(key.clone()),
            "New Claude Code".to_owned(),
            PathBuf::from("/tmp/repo"),
        );

        assert!(tab.refresh_session_title(&key, "Friendly greeting"));
        assert_eq!(tab.title, "Friendly greeting");
        assert!(!tab.refresh_session_title(&key, "Friendly greeting"));
    }

    #[test]
    fn concise_command_skips_wrappers_assignments_and_options() {
        assert_eq!(
            concise_command("RUST_LOG=debug sudo -E cargo test --workspace parser"),
            "cargo test parser"
        );
        assert_eq!(concise_command("npm run dev -- --host"), "npm run dev");
        assert_eq!(concise_command("/usr/bin/git status --short"), "git status");
    }

    #[test]
    fn terminal_title_prefers_running_then_last_then_cwd() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut workspace =
            PaneWorkspace::spawn_initial(&mut next_tab_id, root.path().to_path_buf(), &config)
                .unwrap();
        let tab = workspace.tabs[0]
            .content
            .terminal_mut()
            .expect("initial pane tab must be a terminal");
        assert_eq!(tab.display_title(), root.path().display().to_string());

        tab.command_started("cargo test --workspace".to_owned());
        assert_eq!(tab.display_title(), "cargo test");
        assert_eq!(tab.title_tooltip(), "cargo test --workspace");

        tab.command_finished();
        assert_eq!(tab.display_title(), "cargo test");
        tab.command_started("git status --short".to_owned());
        assert_eq!(tab.display_title(), "git status");
    }

    #[test]
    fn terminal_active_process_tracks_commands_not_the_idle_shell() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut workspace =
            PaneWorkspace::spawn_initial(&mut next_tab_id, root.path().to_path_buf(), &config)
                .unwrap();
        let tab = workspace.tabs[0]
            .content
            .terminal_mut()
            .expect("initial pane tab must be a terminal");

        assert!(tab.is_running());
        assert!(!tab.has_active_process());

        tab.command_started("sleep 10".to_owned());
        assert!(tab.has_active_process());

        tab.command_finished();
        assert!(!tab.has_active_process());

        tab.command_started("ssh gantry".to_owned());
        tab.osc_command_started(Some("uptime".to_owned()));
        assert_eq!(tab.title_tooltip(), "uptime");
        tab.osc_command_finished();
        assert!(tab.has_active_process());
        assert_eq!(tab.attention(), None);
        tab.osc_command_started(None);
        tab.osc_command_finished();
        assert!(tab.activity.last_command.is_none());
        tab.command_finished();
        assert_eq!(tab.title_tooltip(), "ssh gantry");
        assert!(!tab.has_active_process());

        tab.command_started("sleep 10".to_owned());
        tab.mark_process_exited();

        assert!(!tab.is_running());
        assert!(!tab.has_active_process());
        assert!(tab.activity.running_command.is_none());
    }

    #[test]
    fn terminal_workspace_selection_and_closure_are_identity_based() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 10;
        let mut workspace =
            PaneWorkspace::spawn_initial(&mut next_tab_id, root.path().to_path_buf(), &config)
                .unwrap();
        let first = workspace.active_tab().unwrap().id;
        assert!(workspace.can_close_tab(first));
        let second = workspace
            .add_tab(&mut next_tab_id, root.path(), &config)
            .unwrap();
        assert!(workspace.can_close_tab(first));
        assert!(workspace.can_close_tab(second));
        assert!(!workspace.can_close_tab(999));

        assert_eq!(
            workspace.active_tab_id,
            Some(workspace.workspace_tab_id_for_terminal(second).unwrap())
        );
        assert!(workspace.select_tab(first));
        assert_eq!(
            workspace.active_tab_id,
            Some(workspace.workspace_tab_id_for_terminal(first).unwrap())
        );
        assert!(!workspace.select_tab(999));
        assert!(workspace.close_tab(second));
        assert_eq!(
            workspace.active_tab_id,
            Some(workspace.workspace_tab_id_for_terminal(first).unwrap())
        );
        assert!(workspace.can_close_tab(first));
        assert!(workspace.close_tab(first));
        assert!(workspace.tabs.is_empty());
        assert_eq!(workspace.active_tab_id, None);
    }

    #[test]
    fn terminal_tabs_keep_independent_selection_and_geometry() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 20;
        let mut workspace =
            PaneWorkspace::spawn_initial(&mut next_tab_id, root.path().to_path_buf(), &config)
                .unwrap();
        let first = workspace.active_tab().unwrap().id;
        let second = workspace
            .add_tab(&mut next_tab_id, root.path(), &config)
            .unwrap();
        let first_selection = TerminalSelection {
            alternate: false,
            start: (1, 2),
            end: (1, 5),
        };
        let second_geometry = TerminalGeometry {
            rows: 40,
            cols: 120,
            pixel_width: 960,
            pixel_height: 640,
        };

        let tab = workspace.tab_mut(first).unwrap();
        tab.begin_selection((7, 12), (7, 12));
        tab.view.pointer_capture = Some(TerminalPointerCapture {
            button: TerminalMouseButton::Left,
            last_cell: TerminalCellPoint { row: 7, col: 12 },
            kind: TerminalPointerCaptureKind::LocalSelection,
        });
        assert!(tab.visible_span().is_none());
        tab.extend_selection(7, 13);
        assert!(tab.visible_span().is_some());
        tab.view.pointer_capture = None;
        workspace.tab_mut(first).unwrap().view.selection = Some(first_selection);
        workspace.tab_mut(second).unwrap().view.last_geometry = Some(second_geometry);

        assert_eq!(
            workspace.tab(first).unwrap().view.selection,
            Some(first_selection)
        );
        assert_eq!(workspace.tab(first).unwrap().view.last_geometry, None);
        assert_eq!(workspace.tab(second).unwrap().view.selection, None);
        assert_eq!(
            workspace.tab(second).unwrap().view.last_geometry,
            Some(second_geometry)
        );
    }

    #[test]
    fn terminal_motion_coalescer_keeps_latest_cell_and_deduplicates() {
        let first = TerminalMouseEvent {
            cell: TerminalCellPoint::new(3, 8),
            button: TerminalMouseButton::Left,
            kind: ultra_terminal_core::TerminalMouseEventKind::Motion,
            modifiers: ultra_terminal_core::TerminalModifiers::default(),
        };
        let latest = TerminalMouseEvent {
            cell: TerminalCellPoint::new(3, 9),
            ..first
        };
        let mut view = TerminalTabViewState::default();
        assert_eq!(
            view.queue_application_motion(first),
            TerminalMotionQueueResult::ScheduleFlush
        );
        assert_eq!(
            view.queue_application_motion(first),
            TerminalMotionQueueResult::Duplicate
        );
        assert_eq!(
            view.queue_application_motion(latest),
            TerminalMotionQueueResult::Pending
        );
        assert_eq!(view.flush_application_motion(), Some(latest));
        assert_eq!(
            view.queue_application_motion(latest),
            TerminalMotionQueueResult::Duplicate
        );
        assert_eq!(
            view.queue_application_motion(first),
            TerminalMotionQueueResult::ScheduleFlush
        );
    }

    #[test]
    fn terminal_tabs_keep_pointer_capture_independent_and_clear_safely() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 30;
        let mut workspace =
            PaneWorkspace::spawn_initial(&mut next_tab_id, root.path().to_path_buf(), &config)
                .unwrap();
        let first = workspace.active_tab().unwrap().id;
        let second = workspace
            .add_tab(&mut next_tab_id, root.path(), &config)
            .unwrap();
        let capture = TerminalPointerCapture {
            button: TerminalMouseButton::Right,
            last_cell: TerminalCellPoint::new(4, 9),
            kind: TerminalPointerCaptureKind::Application,
        };

        workspace.tab_mut(first).unwrap().view.pointer_capture = Some(capture);
        assert_eq!(
            workspace.tab(first).unwrap().view.pointer_capture,
            Some(capture)
        );
        assert_eq!(workspace.tab(second).unwrap().view.pointer_capture, None);

        workspace.clear_pointer_captures();
        assert_eq!(workspace.tab(first).unwrap().view.pointer_capture, None);
        assert_eq!(workspace.tab(second).unwrap().view.pointer_capture, None);
    }

    #[test]
    fn project_workbench_validates_two_independent_general_workspaces() {
        let root = tempfile::tempdir().unwrap();
        let api = root.path().join("api");
        let tests = root.path().join("tests");
        std::fs::create_dir_all(&api).unwrap();
        std::fs::create_dir_all(&tests).unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            7,
            api,
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let primary = project.workbench.primary_general_id();
        let secondary = project
            .add_general_workspace_with_terminal(tests.clone(), &mut next_tab_id, &config)
            .unwrap();
        project
            .workbench
            .set_layout(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(primary)),
                second: Box::new(WorkspaceLayoutNode::Leaf(secondary)),
            })
            .unwrap();
        project.workbench.active_pane = secondary;

        assert!(project.workbench.validate().is_ok());
        assert_eq!(project.general_workspaces().count(), 2);
        assert_eq!(
            project.active_terminal_pane_scope().unwrap().pane_id,
            secondary
        );
        assert_eq!(
            project
                .general_at(project.active_terminal_pane_scope().unwrap())
                .unwrap()
                .active_working_directory(),
            Some(tests.as_path())
        );
        assert_ne!(
            project
                .general_at(project.primary_pane_scope())
                .unwrap()
                .active_tab_id,
            project
                .general_at(project.active_terminal_pane_scope().unwrap())
                .unwrap()
                .active_tab_id
        );
    }

    #[test]
    fn heterogeneous_tab_transfer_preserves_terminal_runtime_and_identity() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            71,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.primary_pane_scope();
        let moved_terminal = project
            .general_at(source)
            .expect("primary general pane must remain live")
            .active_tab()
            .expect("source pane must retain a terminal")
            .id;
        let moved_engine = Arc::clone(
            &project
                .general_at(source)
                .unwrap()
                .tab(moved_terminal)
                .unwrap()
                .engine,
        );
        let runtime = TerminalRuntimeScope {
            project_id: project.id,
            tab_id: moved_terminal,
        };
        assert_eq!(
            project.terminal_scope_for_runtime(runtime),
            Some(TerminalTabScope {
                workspace: source,
                tab_id: moved_terminal,
            })
        );
        project
            .general_at_mut(source)
            .unwrap()
            .add_tab(&mut next_tab_id, root.path(), &config)
            .unwrap();
        let target = project
            .split_general_pane(
                source,
                SplitAxis::Vertical,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        let target_index = project.general_at(target).unwrap().tabs.len();
        let moved_workspace_tab = project
            .general_at(source)
            .unwrap()
            .workspace_tab_id_for_terminal(moved_terminal)
            .unwrap();

        let moved = project
            .transfer_tab(TabTransferRequest {
                source,
                target,
                tab_id: moved_workspace_tab,
                target_index,
            })
            .unwrap();

        assert_eq!(moved.workspace, target);
        assert_eq!(moved.tab_id, moved_workspace_tab);
        assert!(
            project
                .general_at(source)
                .unwrap()
                .tab(moved_terminal)
                .is_none()
        );
        let moved_tab = project
            .general_at(target)
            .unwrap()
            .tab(moved_terminal)
            .expect("moved terminal must remain live in its target pane");
        assert!(Arc::ptr_eq(&moved_engine, &moved_tab.engine));
        assert_eq!(
            project.terminal_scope_for_runtime(runtime),
            Some(TerminalTabScope {
                workspace: target,
                tab_id: moved_terminal,
            })
        );
        assert_eq!(
            project.general_at(target).unwrap().active_tab_id,
            Some(moved_workspace_tab)
        );
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn inspector_editor_transfer_preserves_view_and_document_identity() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("movable.md");
        std::fs::write(&path, "# movable").unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            712,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.inspector_scope();
        let editor = project.open_editor_path(&path, true).unwrap();
        let document_id = project
            .workbench
            .editor_views
            .document_id(editor.view_id)
            .unwrap();
        let target = project.primary_pane_scope();
        let target_index = project.general_at(target).unwrap().tabs.len();

        let moved = project
            .transfer_inspector_editor_to_general(source, editor.view_id, target, target_index)
            .unwrap();

        assert_eq!(moved.workspace, target);
        assert_eq!(project.workbench.active_pane, target.pane_id);
        assert!(
            project
                .inspector_at(source)
                .unwrap()
                .files
                .shared_editor_views
                .is_empty()
        );
        assert_eq!(
            project
                .general_at(target)
                .unwrap()
                .workspace_tab(moved.tab_id)
                .and_then(|entry| entry.content.editor_view_id()),
            Some(editor.view_id)
        );
        assert_eq!(
            project.workbench.editor_views.document_id(editor.view_id),
            Some(document_id)
        );
        assert_eq!(
            project
                .editor_view_at(EditorViewScope {
                    project_id: project.id,
                    pane_id: target.pane_id,
                    view_id: editor.view_id,
                })
                .unwrap()
                .1
                .content(),
            "# movable"
        );
    }

    #[test]
    fn moving_a_panes_only_terminal_leaves_a_valid_editor_only_source() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("shared.md");
        std::fs::write(&file, "# shared\n").unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            711,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.primary_pane_scope();
        let moved_terminal = project
            .general_at(source)
            .unwrap()
            .preferred_terminal_tab()
            .unwrap()
            .id;
        let moved_engine = Arc::clone(
            &project
                .general_at(source)
                .unwrap()
                .tab(moved_terminal)
                .unwrap()
                .engine,
        );
        let target = project
            .split_general_pane(
                source,
                SplitAxis::Vertical,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        let editor = project
            .open_editor_path_in_pane(source, &file, true)
            .unwrap();
        assert!(
            project
                .general_at_mut(source)
                .unwrap()
                .select_tab(moved_terminal)
        );
        project.workbench.active_pane = source.pane_id;
        let moved_workspace_tab = project
            .general_at(source)
            .unwrap()
            .workspace_tab_id_for_terminal(moved_terminal)
            .unwrap();

        let moved = project
            .transfer_tab(TabTransferRequest {
                source,
                target,
                tab_id: moved_workspace_tab,
                target_index: project.general_at(target).unwrap().tabs.len(),
            })
            .unwrap();

        let source_workspace = project.general_at(source).unwrap();
        assert_eq!(source_workspace.terminal_count(), 0);
        assert_eq!(
            source_workspace.active_editor_view_id(),
            Some(editor.view_id)
        );
        assert_eq!(project.active_terminal_pane_scope(), Some(target));
        assert_eq!(
            project.active_terminal_tab_scope().unwrap().tab_id,
            moved_terminal
        );
        assert_eq!(project.persistence_pane_scope(), Some(target));
        let moved_tab = project
            .general_at(moved.workspace)
            .unwrap()
            .tab(moved_terminal)
            .unwrap();
        assert!(Arc::ptr_eq(&moved_engine, &moved_tab.engine));
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn heterogeneous_editor_views_share_documents_but_keep_distinct_view_ids() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("shared.md");
        std::fs::write(&file, "# shared\n").unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            72,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let first = project.primary_pane_scope();
        let second = project
            .split_general_pane(
                first,
                SplitAxis::Horizontal,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        let first_view = project
            .open_editor_path_in_pane(first, &file, true)
            .unwrap();
        let second_view = project
            .open_editor_path_in_pane(second, &file, true)
            .unwrap();

        assert_ne!(first_view.view_id, second_view.view_id);
        assert_eq!(
            project
                .workbench
                .editor_views
                .document_id(first_view.view_id),
            project
                .workbench
                .editor_views
                .document_id(second_view.view_id)
        );
        assert_eq!(
            project.general_at(first).unwrap().active_editor_view_id(),
            Some(first_view.view_id)
        );
        assert_eq!(
            project.general_at(second).unwrap().active_editor_view_id(),
            Some(second_view.view_id)
        );
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn standalone_refresh_detects_folder_and_document_changes_without_a_tree_walk() {
        use crate::files::{ExternalConflict, sample_terminal_paths};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let folder = root.join("expanded");
        let file = folder.join("file.txt");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(root.join("unopened")).unwrap();
        std::fs::write(&file, "before").unwrap();
        let mut project = Project::standalone(16, root.clone());
        *project.file_index_mut() = FileIndex::initial(&root, 1).unwrap();
        project.set_inspector_intent(InspectorIntent::Closed);
        assert!(project.terminal_refresh_paths().is_empty());
        project.set_inspector_intent(InspectorIntent::Open);
        assert!(project.file_index_mut().toggle_directory(&folder));
        project.file_index_mut().apply_directory_loaded(
            folder.clone(),
            Ok(crate::files::read_directory(&root, &folder).unwrap()),
        );
        let id = project.services.documents.open_path(&root, &file).unwrap();
        let paths = project.terminal_refresh_paths();
        assert_eq!(paths, [root.clone(), folder.clone(), file.clone()]);
        let mut probes = paths.into_iter().map(|p| (p, None)).collect::<Vec<_>>();
        assert_eq!(sample_terminal_paths(&mut probes).paths.len(), 3);
        assert!(sample_terminal_paths(&mut probes).paths.is_empty());
        std::fs::write(folder.join("new.txt"), "created").unwrap();
        std::fs::write(&file, "after").unwrap();
        let batch = sample_terminal_paths(&mut probes);
        assert!(batch.paths.contains(&folder));
        assert!(batch.paths.contains(&file));
        assert_eq!(
            project.file_index_mut().invalidate_paths(&batch.paths),
            [folder]
        );
        let docs = &mut project.services.documents;
        let results = docs
            .disk_checks(&batch)
            .into_iter()
            .map(crate::documents::DiskCheck::run)
            .collect();
        docs.apply_disk_checks(results);
        assert_eq!(
            docs.document(id).unwrap().external_conflict,
            Some(ExternalConflict::Modified)
        );
        project.set_inspector_intent(InspectorIntent::Closed);
        assert_eq!(project.terminal_refresh_paths(), [file.clone()]);
        std::fs::remove_file(&file).unwrap();
        assert!(sample_terminal_paths(&mut probes).paths.contains(&file));
        assert!(sample_terminal_paths(&mut probes).paths.is_empty());
        project.suspend_watchers();
        assert!(project.terminal_refresh_paths().is_empty());
        assert!(project.file_watcher().is_none());
    }

    #[test]
    fn standalone_inspector_tracks_split_and_cwd_without_recursive_watchers() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let nested = root.join("nested");
        std::fs::create_dir(&nested).unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".into(),
            ..CandidateConfig::default()
        };
        let mut project = Project::standalone(16, root.clone());
        let source = project.primary_pane_scope();
        let mut next = 1;
        project
            .general_at_mut(source)
            .unwrap()
            .add_tab_at(&mut next, root.clone(), &config)
            .unwrap();
        let split = project
            .split_general_pane(
                source,
                SplitAxis::Horizontal,
                SplitPlacement::After,
                &mut next,
                &config,
            )
            .unwrap();
        project.workbench.active_pane = split.pane_id;
        project
            .general_at_mut(split)
            .unwrap()
            .active_workspace_tab_mut()
            .unwrap()
            .content
            .terminal_mut()
            .unwrap()
            .working_directory = nested.clone();
        let (followed, path) = project.terminal_inspector_target().unwrap();
        assert_eq!(followed.unwrap().workspace, split);
        assert_eq!(path, nested);
        let generation = project.begin_inspector_context_transition(
            InspectorScopeSource::FollowTerminal,
            path.clone(),
            followed,
        );
        assert!(project.terminal_inspector_target().is_none());
        let runtime = InspectorContextRuntime::prepare(path, generation, false).unwrap();
        assert!(project.apply_inspector_context_runtime(runtime));
        project.suspend_watchers();
        project.resume_watchers();
        assert!(project.file_watcher().is_none());
        assert_eq!(project.file_index().status, FileIndexStatus::Idle);
        project.workbench.active_pane = project.inspector_pane_scope().pane_id;
        assert!(project.terminal_inspector_target().is_none());
        project.workbench.active_pane = source.pane_id;
        let (followed, path) = project.terminal_inspector_target().unwrap();
        assert_eq!(followed.unwrap().workspace, source);
        assert_eq!(path, root);
    }

    #[test]
    fn split_general_pane_uses_contextual_cwd_and_requested_axis() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            73,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.primary_pane_scope();
        project
            .general_at_mut(source)
            .unwrap()
            .active_workspace_tab_mut()
            .unwrap()
            .content
            .terminal_mut()
            .unwrap()
            .working_directory = nested.clone();

        let target = project
            .split_general_pane(
                source,
                SplitAxis::Horizontal,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();

        assert_eq!(
            project
                .general_at(target)
                .unwrap()
                .active_tab()
                .unwrap()
                .working_directory,
            nested
        );
        assert!(matches!(
            project.workbench.layout,
            WorkspaceLayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ratio,
                ..
            } if (ratio - 0.5).abs() < f32::EPSILON * 4.0
        ));
    }

    #[test]
    fn transfer_rejects_empty_source_and_inspector_targets_without_mutation() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            74,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.primary_pane_scope();
        let tab_id = project.general_at(source).unwrap().active_tab_id.unwrap();
        let inspector = PaneWorkspaceScope {
            project_id: project.id,
            pane_id: project.inspector_scope().pane_id,
        };

        let error = project
            .transfer_tab(TabTransferRequest {
                source,
                target: inspector,
                tab_id,
                target_index: 0,
            })
            .unwrap_err();

        assert!(error.to_string().contains("not a general pane"));
        assert_eq!(project.general_at(source).unwrap().tabs.len(), 1);
        assert_eq!(
            project.general_at(source).unwrap().active_tab_id,
            Some(tab_id)
        );
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn inspector_scope_requires_exact_project_pane_and_instance() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let project = Project::spawn(
            7,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let scope = project.inspector_scope();

        assert!(project.inspector_at(scope).is_some());
        assert!(
            project
                .inspector_at(InspectorWorkspaceScope {
                    project_id: 8,
                    ..scope
                })
                .is_none()
        );
        assert!(
            project
                .inspector_at(InspectorWorkspaceScope {
                    pane_id: project.workbench.primary_general_id(),
                    ..scope
                })
                .is_none()
        );
        assert!(
            project
                .inspector_at(InspectorWorkspaceScope {
                    instance_id: InspectorInstanceId(scope.instance_id.0 + 1),
                    ..scope
                })
                .is_none()
        );
    }

    #[test]
    fn agent_tab_activation_does_not_replace_explicit_inspector_selection() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            17,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let workspace = project.primary_pane_scope();
        let provider = AgentProviderId("fixture".to_owned());
        let selected_key = AgentSessionKey {
            provider: provider.clone(),
            native_id: "explicit-selection".to_owned(),
        };
        let inspector_scope = project.inspector_scope();
        project
            .inspector_at_mut(inspector_scope)
            .unwrap()
            .agent_sessions
            .selected_session = Some(selected_key.clone());
        let agent_key = AgentSessionKey {
            provider: provider.clone(),
            native_id: "focused-agent".to_owned(),
        };
        let agent = AgentTab::dormant(
            provider,
            Some(agent_key),
            "Focused Agent".to_owned(),
            root.path().to_path_buf(),
        );
        project.general_at_mut(workspace).unwrap().add_agent(agent);
        assert_eq!(
            project
                .inspector_at(project.inspector_scope())
                .unwrap()
                .agent_sessions
                .selected_session,
            Some(selected_key)
        );
    }

    #[test]
    fn agent_session_action_menu_is_single_target_and_mutually_exclusive_with_new() {
        let target = AgentSessionTarget::Catalog(AgentSessionKey {
            provider: AgentProviderId("fixture".to_owned()),
            native_id: "session".to_owned(),
        });
        let mut presentation = AgentSessionsPresentation {
            new_session_menu_open: true,
            ..AgentSessionsPresentation::default()
        };

        presentation.toggle_action_menu(target.clone());
        assert!(presentation.action_menu_open_for(&target));
        assert!(!presentation.new_session_menu_open);

        presentation.toggle_action_menu(target.clone());
        assert!(!presentation.action_menu_open_for(&target));

        presentation.toggle_action_menu(target.clone());
        presentation.dismiss_action_menu();
        assert!(!presentation.action_menu_open_for(&target));
    }

    #[test]
    fn project_workbench_rejects_a_second_inspector_workspace() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            7,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let primary_scope = project.inspector_scope();
        let primary = project
            .inspector_at_mut(primary_scope)
            .expect("primary Inspector must exist");
        primary.files.filter_query = "src".to_owned();
        primary.git.commit_draft.subject = "primary draft".to_owned();
        let secondary_pane = project.workbench.allocate_pane_id();
        let error = project
            .workbench
            .insert_pane(
                secondary_pane,
                WorkspacePane::Inspector(InspectorWorkspace {
                    id: InspectorInstanceId(2),
                    mode: InspectorMode::Git,
                    context: InspectorContextState::new(InspectorScopeSource::ProjectRoot),
                    utility_intent: InspectorUtilityIntent::Visible,
                    presentation: InspectorWorkspacePresentation::default(),
                    agent_sessions: AgentSessionsPresentation::default(),
                    files: FilesState::default(),
                    git: GitWorkspaceState::default(),
                    previews: InspectorPreviewState::default(),
                }),
            )
            .unwrap_err();

        assert!(error.to_string().contains("exactly one Inspector"));
        assert_eq!(project.workbench.inspector_workspaces().count(), 1);
        assert_eq!(
            project
                .inspector_at(primary_scope)
                .expect("primary Inspector must remain live")
                .files
                .filter_query,
            "src"
        );
    }

    #[test]
    fn workspace_layout_rejects_missing_and_duplicate_panes() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            9,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let primary = project.workbench.primary_general_id();

        let missing = project
            .workbench
            .set_layout(WorkspaceLayoutNode::Leaf(WorkspacePaneId(999)))
            .unwrap_err();
        assert!(missing.to_string().contains("missing pane"));

        let duplicate = project
            .workbench
            .set_layout(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(primary)),
                second: Box::new(WorkspaceLayoutNode::Leaf(primary)),
            })
            .unwrap_err();
        assert!(duplicate.to_string().contains("more than once"));
    }

    #[test]
    fn pane_id_allocation_is_monotonic_after_explicit_insertion() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            11,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let inserted =
            PaneWorkspace::spawn_initial(&mut next_tab_id, root.path().to_path_buf(), &config)
                .unwrap();
        project
            .workbench
            .insert_pane(WorkspacePaneId(40), WorkspacePane::General(inserted))
            .unwrap();

        assert_eq!(project.workbench.allocate_pane_id(), WorkspacePaneId(41));
        assert_eq!(project.workbench.allocate_pane_id(), WorkspacePaneId(42));
    }

    #[test]
    fn removed_terminal_scope_becomes_stale_without_reusing_its_identity() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            12,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let primary = project.workbench.primary_general_id();
        let removed = project
            .add_general_workspace_with_terminal(
                root.path().to_path_buf(),
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        project
            .workbench
            .set_layout(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(primary)),
                second: Box::new(WorkspaceLayoutNode::Leaf(removed)),
            })
            .unwrap();
        project.workbench.active_pane = removed;
        let stale_scope = PaneWorkspaceScope {
            project_id: project.id,
            pane_id: removed,
        };

        project.workbench.remove_general_pane(removed).unwrap();

        assert!(project.general_at(stale_scope).is_none());
        assert_eq!(project.workbench.active_pane, primary);
        assert!(project.workbench.validate().is_ok());
        assert!(project.workbench.allocate_pane_id().0 > removed.0);
    }

    #[test]
    fn removing_the_current_primary_promotes_a_stable_general_pane() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            13,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let primary = project.workbench.primary_general_id();
        let replacement = project
            .add_general_workspace_with_terminal(
                root.path().to_path_buf(),
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        project
            .workbench
            .set_layout(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(primary)),
                second: Box::new(WorkspaceLayoutNode::Leaf(replacement)),
            })
            .unwrap();

        project.workbench.remove_general_pane(primary).unwrap();

        assert_eq!(project.general_workspaces().count(), 1);
        assert_eq!(project.workbench.primary_general_id(), replacement);
        assert_eq!(project.workbench.active_pane, replacement);
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn moving_the_only_tab_collapses_even_the_current_primary_pane() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            131,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.primary_pane_scope();
        let moved_tab = project.general_at(source).unwrap().active_tab_id.unwrap();
        let target = project
            .split_general_pane(
                source,
                SplitAxis::Vertical,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();

        project
            .transfer_tab_collapsing_source(TabTransferRequest {
                source,
                target,
                tab_id: moved_tab,
                target_index: 1,
            })
            .unwrap();

        assert!(project.general_at(source).is_none());
        assert_eq!(project.workbench.primary_general_id(), target.pane_id);
        assert_eq!(project.workbench.active_pane, target.pane_id);
        assert_eq!(
            project.general_at(target).unwrap().active_tab_id,
            Some(moved_tab)
        );
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn moving_the_only_tab_preserves_an_empty_source_by_default() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            302,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.primary_pane_scope();
        let moved_tab = project.general_at(source).unwrap().active_tab_id.unwrap();
        let target = project
            .split_general_pane(
                source,
                SplitAxis::Vertical,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();

        project
            .transfer_tab(TabTransferRequest {
                source,
                target,
                tab_id: moved_tab,
                target_index: 1,
            })
            .unwrap();

        let source_workspace = project.general_at(source).unwrap();
        assert!(source_workspace.tabs.is_empty());
        assert_eq!(source_workspace.active_tab_id, None);
        assert_eq!(project.general_workspaces().count(), 2);
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn closing_the_projects_final_tab_leaves_a_valid_empty_pane() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            303,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let scope = project.primary_pane_scope();
        let tab_id = project.general_at(scope).unwrap().active_tab_id.unwrap();

        let removed = project
            .general_at_mut(scope)
            .unwrap()
            .close_workspace_tab(tab_id)
            .unwrap();

        assert!(matches!(removed.content, WorkspaceTab::Terminal(_)));
        assert_eq!(project.workbench.terminal_count(), 0);
        assert!(project.general_at(scope).unwrap().tabs.is_empty());
        assert_eq!(project.active_terminal_tab_scope(), None);
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn nested_split_ratios_update_by_transient_address() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            132,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let first = project.primary_pane_scope();
        let second = project
            .split_general_pane(
                first,
                SplitAxis::Vertical,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        project
            .split_general_pane(
                second,
                SplitAxis::Horizontal,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        let nested = WorkspaceSplitAddress(vec![WorkspaceSplitBranch::Second]);

        project.workbench.set_split_ratio(&nested, 0.68).unwrap();

        assert!((project.workbench.split_ratio(&nested).unwrap() - 0.68).abs() < 0.001);
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn same_pane_reorder_uses_the_visual_insertion_boundary() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            133,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let pane = project.primary_pane_scope();
        project
            .general_at_mut(pane)
            .unwrap()
            .add_tab(&mut next_tab_id, root.path(), &config)
            .unwrap();
        project
            .general_at_mut(pane)
            .unwrap()
            .add_tab(&mut next_tab_id, root.path(), &config)
            .unwrap();
        let before = project
            .general_at(pane)
            .unwrap()
            .tabs
            .iter()
            .map(|tab| tab.id)
            .collect::<Vec<_>>();

        project
            .transfer_tab(TabTransferRequest {
                source: pane,
                target: pane,
                tab_id: before[1],
                target_index: 2,
            })
            .unwrap();

        let after = project
            .general_at(pane)
            .unwrap()
            .tabs
            .iter()
            .map(|tab| tab.id)
            .collect::<Vec<_>>();
        assert_eq!(after, before);
    }

    #[test]
    fn destructive_pane_close_may_leave_a_zero_terminal_project() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("shared.md");
        std::fs::write(&file, "# shared\n").unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            134,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let source = project.primary_pane_scope();
        let editor_pane = project
            .split_general_pane(
                source,
                SplitAxis::Vertical,
                SplitPlacement::After,
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        project
            .open_editor_path_in_pane(editor_pane, &file, true)
            .unwrap();
        let terminal = project
            .general_at(editor_pane)
            .unwrap()
            .terminal_tabs()
            .next()
            .unwrap()
            .id;
        let terminal_tab = project
            .general_at(editor_pane)
            .unwrap()
            .workspace_tab_id_for_terminal(terminal)
            .unwrap();
        project
            .transfer_tab(TabTransferRequest {
                source: editor_pane,
                target: source,
                tab_id: terminal_tab,
                target_index: 1,
            })
            .unwrap();

        let removed = project.close_general_pane_contents(source, false).unwrap();

        assert_eq!(removed.terminal_count(), 2);
        assert_eq!(project.workbench.terminal_count(), 0);
        assert_eq!(project.general_workspaces().count(), 1);
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn inspector_layout_changes_preserve_the_terminal_subtree() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let mut next_tab_id = 1;
        let mut project = Project::spawn(
            12,
            root.path().to_path_buf(),
            &mut next_tab_id,
            &config,
            InspectorScopeSource::ProjectRoot,
        )
        .unwrap();
        let primary = project.workbench.primary_general_id();
        let secondary = project
            .add_general_workspace_with_terminal(
                root.path().to_path_buf(),
                &mut next_tab_id,
                &config,
            )
            .unwrap();
        project
            .workbench
            .set_layout(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(primary)),
                second: Box::new(WorkspaceLayoutNode::Leaf(secondary)),
            })
            .unwrap();

        project.set_inspector_intent(InspectorIntent::Open);
        assert_eq!(project.workbench.general_pane_ids().count(), 2);
        assert!(project.workbench.validate().is_ok());
        project.set_inspector_intent(InspectorIntent::Closed);
        assert_eq!(project.workbench.general_pane_ids().count(), 2);
        assert!(project.workbench.validate().is_ok());
    }

    #[test]
    fn legacy_terminal_persistence_falls_back_from_an_invalid_active_identity() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let state = crate::persistence::PersistedProject {
            terminal_workspace: false,
            id: 7,
            name: "fixture".to_owned(),
            root: root.path().to_path_buf(),
            git_root: None,
            active_tab_id: 999,
            inspector_mode: InspectorMode::Files,
            inspector_intent: None,
            preferred_inspector_fraction: 0.5,
            inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
            inspector_context: crate::persistence::PersistedInspectorContext::default(),
            files: crate::persistence::PersistedFiles::default(),
            git: crate::persistence::PersistedGit::default(),
            agent_sessions: crate::persistence::PersistedAgentSessionsPresentation::default(),
            inspector_previews: crate::persistence::PersistedInspectorPreviews::default(),
            workbench: None,
            tabs: vec![
                crate::persistence::PersistedTerminalTab {
                    id: 41,
                    title: "first".to_owned(),
                    working_directory: root.path().to_path_buf(),
                },
                crate::persistence::PersistedTerminalTab {
                    id: 42,
                    title: "second".to_owned(),
                    working_directory: root.path().to_path_buf(),
                },
            ],
        };
        let mut next_tab_id = 1;
        let mut warnings = Vec::new();

        let workspace = PrimaryPanePersistenceAdapter::restore(
            &state,
            root.path(),
            &mut next_tab_id,
            &config,
            &mut warnings,
        )
        .unwrap();

        assert_eq!(
            workspace.active_tab_id,
            Some(workspace.workspace_tab_id_for_terminal(41).unwrap())
        );
        assert_eq!(workspace.tabs.len(), 2);
        assert_eq!(next_tab_id, 43);
        assert!(warnings.is_empty());
    }

    #[test]
    fn persisted_git_mode_remains_selected_without_a_repository() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let state = crate::persistence::PersistedProject {
            terminal_workspace: false,
            id: 27,
            name: "plain folder".to_owned(),
            root: root.path().to_path_buf(),
            git_root: None,
            active_tab_id: 1,
            inspector_mode: InspectorMode::Git,
            inspector_intent: Some(InspectorIntent::Open),
            preferred_inspector_fraction: 0.5,
            inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
            inspector_context: crate::persistence::PersistedInspectorContext::default(),
            files: crate::persistence::PersistedFiles::default(),
            git: crate::persistence::PersistedGit::default(),
            agent_sessions: crate::persistence::PersistedAgentSessionsPresentation::default(),
            inspector_previews: crate::persistence::PersistedInspectorPreviews::default(),
            workbench: None,
            tabs: vec![crate::persistence::PersistedTerminalTab {
                id: 1,
                title: "shell".to_owned(),
                working_directory: root.path().to_path_buf(),
            }],
        };
        let mut next_tab_id = 2;
        let mut warnings = Vec::new();

        let project =
            Project::restore(&state, true, &mut next_tab_id, &config, &mut warnings).unwrap();
        assert_eq!(
            project
                .inspector_at(project.inspector_scope())
                .unwrap()
                .mode,
            InspectorMode::Git
        );
        assert_eq!(
            project.git_repository_discovery(),
            &GitRepositoryDiscovery::NotRepository
        );
    }

    #[test]
    fn schema_five_restores_an_empty_project_without_creating_a_terminal() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let state = crate::persistence::PersistedProject {
            terminal_workspace: false,
            id: 28,
            name: "empty fixture".to_owned(),
            root: root.path().to_path_buf(),
            git_root: None,
            active_tab_id: 1,
            inspector_mode: InspectorMode::Files,
            inspector_intent: Some(InspectorIntent::Open),
            preferred_inspector_fraction: 0.5,
            inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
            inspector_context: crate::persistence::PersistedInspectorContext::default(),
            files: crate::persistence::PersistedFiles::default(),
            git: crate::persistence::PersistedGit::default(),
            agent_sessions: crate::persistence::PersistedAgentSessionsPresentation::default(),
            inspector_previews: crate::persistence::PersistedInspectorPreviews::default(),
            workbench: Some(crate::persistence::PersistedProjectWorkbench {
                primary_general_pane_id: WorkspacePaneId(1),
                general_layout: crate::persistence::PersistedLayoutNode::Leaf(WorkspacePaneId(1)),
                active_pane_id: WorkspacePaneId(1),
                panes: vec![crate::persistence::PersistedGeneralPane {
                    id: WorkspacePaneId(1),
                    active_tab_id: None,
                    tabs: Vec::new(),
                }],
            }),
            tabs: Vec::new(),
        };
        let mut next_tab_id = 1;
        let mut warnings = Vec::new();

        let project =
            Project::restore(&state, true, &mut next_tab_id, &config, &mut warnings).unwrap();

        let pane = project.workbench.general_at(WorkspacePaneId(1)).unwrap();
        assert!(pane.tabs.is_empty());
        assert_eq!(pane.active_tab_id, None);
        assert_eq!(project.workbench.terminal_count(), 0);
        assert_eq!(project.workbench.active_pane, WorkspacePaneId(1));
        assert!(warnings.is_empty());
        project.workbench.validate().unwrap();
    }

    #[test]
    fn schema_three_restores_exact_general_topology_and_editor_view_identity() {
        let root = tempfile::tempdir().unwrap();
        let document_path = root.path().join("README.md");
        std::fs::write(&document_path, "# title\nsecond line\nthird line\n").unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let terminal_one = crate::persistence::PersistedTerminalTab {
            id: 11,
            title: "shell".to_owned(),
            working_directory: root.path().to_path_buf(),
        };
        let terminal_two = crate::persistence::PersistedTerminalTab {
            id: 12,
            title: "shell 2".to_owned(),
            working_directory: root.path().to_path_buf(),
        };
        let state = crate::persistence::PersistedProject {
            terminal_workspace: false,
            id: 7,
            name: "fixture".to_owned(),
            root: root.path().to_path_buf(),
            git_root: None,
            active_tab_id: 11,
            inspector_mode: InspectorMode::Files,
            inspector_intent: Some(InspectorIntent::Closed),
            preferred_inspector_fraction: 0.5,
            inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
            inspector_context: crate::persistence::PersistedInspectorContext::default(),
            files: crate::persistence::PersistedFiles::default(),
            git: crate::persistence::PersistedGit::default(),
            agent_sessions: crate::persistence::PersistedAgentSessionsPresentation::default(),
            inspector_previews: crate::persistence::PersistedInspectorPreviews::default(),
            workbench: Some(crate::persistence::PersistedProjectWorkbench {
                primary_general_pane_id: WorkspacePaneId(1),
                general_layout: crate::persistence::PersistedLayoutNode::Split {
                    axis: SplitAxis::Vertical,
                    ratio: 0.4,
                    first: Box::new(crate::persistence::PersistedLayoutNode::Leaf(
                        WorkspacePaneId(1),
                    )),
                    second: Box::new(crate::persistence::PersistedLayoutNode::Leaf(
                        WorkspacePaneId(3),
                    )),
                },
                active_pane_id: WorkspacePaneId(3),
                panes: vec![
                    crate::persistence::PersistedGeneralPane {
                        id: WorkspacePaneId(1),
                        active_tab_id: Some(WorkspaceTabId(21)),
                        tabs: vec![crate::persistence::PersistedWorkspaceTabEntry {
                            id: WorkspaceTabId(21),
                            content: crate::persistence::PersistedWorkspaceTab::Terminal(
                                terminal_one.clone(),
                            ),
                        }],
                    },
                    crate::persistence::PersistedGeneralPane {
                        id: WorkspacePaneId(3),
                        active_tab_id: Some(WorkspaceTabId(23)),
                        tabs: vec![
                            crate::persistence::PersistedWorkspaceTabEntry {
                                id: WorkspaceTabId(22),
                                content: crate::persistence::PersistedWorkspaceTab::Terminal(
                                    terminal_two,
                                ),
                            },
                            crate::persistence::PersistedWorkspaceTabEntry {
                                id: WorkspaceTabId(23),
                                content: crate::persistence::PersistedWorkspaceTab::Editor(
                                    crate::persistence::PersistedEditorView {
                                        view_id: EditorViewId(17),
                                        document_id: DocumentId(13),
                                        document_path: document_path.clone(),
                                        cursor_line: 1,
                                        cursor_column: 3,
                                        viewport_scroll: 18.0,
                                        wrap: false,
                                        markdown_presentation:
                                            crate::files::MarkdownPresentation::Raw,
                                        markdown_preview_scroll: 0.25,
                                        language_override: None,
                                    },
                                ),
                            },
                        ],
                    },
                ],
            }),
            tabs: vec![terminal_one],
        };
        let mut next_tab_id = 1;
        let mut warnings = Vec::new();

        let project =
            Project::restore(&state, true, &mut next_tab_id, &config, &mut warnings).unwrap();

        assert_eq!(project.workbench.active_pane, WorkspacePaneId(3));
        assert_eq!(
            project.workbench.general_layout(),
            WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.4,
                first: Box::new(WorkspaceLayoutNode::Leaf(WorkspacePaneId(1))),
                second: Box::new(WorkspaceLayoutNode::Leaf(WorkspacePaneId(3))),
            }
        );
        let second = project.workbench.general_at(WorkspacePaneId(3)).unwrap();
        assert_eq!(second.active_tab_id, Some(WorkspaceTabId(23)));
        assert_eq!(second.tabs.len(), 2);
        assert_eq!(
            project
                .workbench
                .editor_views
                .view(EditorViewId(17))
                .unwrap()
                .cursor_position(),
            (1, 3)
        );
        assert_eq!(next_tab_id, 13);
        assert!(warnings.is_empty());
        project.workbench.validate().unwrap();
    }

    #[test]
    fn schema_three_restores_agent_tabs_dormant_with_exact_identity() {
        let root = tempfile::tempdir().unwrap();
        let config = CandidateConfig {
            shell: "/bin/sh".to_owned(),
            ..CandidateConfig::default()
        };
        let terminal = crate::persistence::PersistedTerminalTab {
            id: 71,
            title: "shell".to_owned(),
            working_directory: root.path().to_path_buf(),
        };
        let state = crate::persistence::PersistedProject {
            terminal_workspace: false,
            id: 17,
            name: "agent fixture".to_owned(),
            root: root.path().to_path_buf(),
            git_root: None,
            active_tab_id: terminal.id,
            inspector_mode: InspectorMode::Files,
            inspector_intent: Some(InspectorIntent::Closed),
            preferred_inspector_fraction: 0.5,
            inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
            inspector_context: crate::persistence::PersistedInspectorContext::default(),
            files: crate::persistence::PersistedFiles::default(),
            git: crate::persistence::PersistedGit::default(),
            agent_sessions: crate::persistence::PersistedAgentSessionsPresentation::default(),
            inspector_previews: crate::persistence::PersistedInspectorPreviews::default(),
            workbench: Some(crate::persistence::PersistedProjectWorkbench {
                primary_general_pane_id: WorkspacePaneId(1),
                general_layout: crate::persistence::PersistedLayoutNode::Leaf(WorkspacePaneId(1)),
                active_pane_id: WorkspacePaneId(1),
                panes: vec![crate::persistence::PersistedGeneralPane {
                    id: WorkspacePaneId(1),
                    active_tab_id: Some(WorkspaceTabId(92)),
                    tabs: vec![
                        crate::persistence::PersistedWorkspaceTabEntry {
                            id: WorkspaceTabId(91),
                            content: crate::persistence::PersistedWorkspaceTab::Terminal(
                                terminal.clone(),
                            ),
                        },
                        crate::persistence::PersistedWorkspaceTabEntry {
                            id: WorkspaceTabId(92),
                            content: crate::persistence::PersistedWorkspaceTab::Agent(
                                crate::persistence::PersistedAgentTab {
                                    provider: "mock".to_owned(),
                                    native_session_id: Some("resume-me".to_owned()),
                                    title: "Dormant fixture".to_owned(),
                                    working_directory: root.path().to_path_buf(),
                                },
                            ),
                        },
                    ],
                }],
            }),
            tabs: vec![terminal],
        };
        let mut next_tab_id = 1;
        let mut warnings = Vec::new();

        let project =
            Project::restore(&state, true, &mut next_tab_id, &config, &mut warnings).unwrap();
        let pane = project
            .workbench
            .general_at(ProjectWorkbench::PRIMARY_GENERAL)
            .unwrap();
        let agent = pane
            .workspace_tab(WorkspaceTabId(92))
            .and_then(|entry| entry.content.agent())
            .unwrap();

        assert_eq!(pane.active_tab_id, Some(WorkspaceTabId(92)));
        assert_eq!(agent.provider, AgentProviderId::new("mock"));
        assert_eq!(
            agent
                .session
                .as_ref()
                .map(|session| session.native_id.as_str()),
            Some("resume-me")
        );
        assert!(matches!(agent.runtime, AgentRuntimeState::Dormant));
        assert!(warnings.is_empty());
        project.workbench.validate().unwrap();
    }

    #[test]
    fn selecting_an_inspector_editor_atomically_releases_preview_ownership() {
        let root = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());
        let scope = project.inspector_scope();
        let view_id = EditorViewId(77);
        let inspector = project.inspector_at_mut(scope).unwrap();
        inspector.files.shared_editor_views.push(view_id);
        inspector.mode = InspectorMode::Preview;
        inspector.presentation.tab_navigator_open = true;

        assert!(inspector.select_editor_view(view_id));
        assert_eq!(inspector.files.active_shared_editor_view, Some(view_id));
        assert_eq!(inspector.mode, InspectorMode::Files);
        assert!(!inspector.presentation.tab_navigator_open);
    }

    #[test]
    fn inspector_discard_survives_save_all_and_reopen() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("note.txt");
        std::fs::write(&path, "original").unwrap();
        let mut project = project_at(root.path());
        let view = project.open_editor_path(&path, false).unwrap();
        let _ = project
            .update_editor_view(view, &EditorMessage::Paste("discarded ".into()))
            .unwrap();
        assert!(project.has_modified_documents());
        project.close_inspector_editor(view.view_id, crate::files::CloseDecision::Cancel, false);
        assert!(project.editor_view_at(view).unwrap().1.is_modified());
        project.close_inspector_editor(view.view_id, crate::files::CloseDecision::Discard, false);
        assert!(!project.has_modified_documents());
        project.save_modified_documents(None).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        let reopened = project.open_editor_path(&path, false).unwrap();
        assert_eq!(
            project.editor_view_at(reopened).unwrap().1.content(),
            "original"
        );
    }

    #[test]
    fn inspector_close_preserves_shared_edits_in_another_pane() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("shared.txt");
        std::fs::write(&path, "original").unwrap();
        let mut project = project_at(root.path());
        let view = project.open_editor_path(&path, false).unwrap();
        let pane = project
            .open_editor_path_in_pane(project.primary_pane_scope(), &path, false)
            .unwrap();
        let _ = project
            .update_editor_view(view, &EditorMessage::Paste("shared ".into()))
            .unwrap();
        assert!(project.workbench.editor_views.has_other_view(view.view_id));
        project.close_inspector_editor(view.view_id, crate::files::CloseDecision::Discard, false);
        let doc = project.editor_view_at(pane).unwrap().1;
        assert!(doc.is_modified());
        assert_eq!(doc.content(), "shared original");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    }

    #[test]
    fn inspector_close_saves_only_the_requested_tab_even_after_conflict() {
        use crate::files::CloseDecision;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("note.txt");
        let other = root.path().join("other.txt");
        std::fs::write(&path, "original").unwrap();
        std::fs::write(&other, "other").unwrap();
        let mut project = project_at(root.path());
        let view = project.open_editor_path(&path, false).unwrap();
        let _ = project
            .update_editor_view(view, &EditorMessage::Paste("local ".into()))
            .unwrap();
        let active = project.open_editor_path(&other, false).unwrap();
        std::fs::write(&path, "external").unwrap();
        assert!(matches!(
            project.close_inspector_editor(view.view_id, CloseDecision::Save, false),
            SaveOutcome::NeedsOverwrite
        ));
        assert!(project.editor_view_at(view).is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "external");
        assert!(matches!(
            project.close_inspector_editor(view.view_id, CloseDecision::Save, true),
            SaveOutcome::Saved
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "local original");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "other");
        assert_eq!(project.active_editor_scope(), Some(active));
        assert!(project.editor_view_at(view).is_none());
    }

    fn project_at(root: &Path) -> Project {
        Project {
            moved_terminal: None,
            terminal_workspace: false,
            id: 1,
            services: ProjectServices {
                root_state: ProjectRootState::Ready(ProjectRootRuntime::placeholder(
                    root.to_path_buf(),
                )),
                inspector_context: InspectorContextRuntimeState::Ready(
                    InspectorContextRuntime::placeholder(root.to_path_buf()),
                ),
                git: GitRepositoryService::default(),
                documents: DocumentStore::default(),
                agent_sessions: AgentSessionRegistry::default(),
                previews: PreviewRegistry::default(),
            },
            workbench: ProjectWorkbench::new(
                PaneWorkspace {
                    tabs: Vec::new(),
                    active_tab_id: None,
                    presentation: PaneWorkspacePresentation::default(),
                },
                InspectorWorkspace {
                    id: InspectorInstanceId(1),
                    mode: InspectorMode::Files,
                    context: InspectorContextState::new(InspectorScopeSource::ProjectRoot),
                    utility_intent: InspectorUtilityIntent::FollowInspector,
                    presentation: InspectorWorkspacePresentation::default(),
                    agent_sessions: AgentSessionsPresentation::default(),
                    files: FilesState::default(),
                    git: GitWorkspaceState::default(),
                    previews: InspectorPreviewState::default(),
                },
                InspectorPanePlacement::default(),
            ),
        }
    }

    fn prepared_runtime(root: &Path, generation: RootGeneration) -> PreparedProjectRoot {
        let mut identity = ProjectRootRuntime::placeholder(root.to_path_buf());
        identity.generation = generation;
        PreparedProjectRoot {
            identity,
            inspector: InspectorContextRuntime {
                generation,
                browse_root: root.to_path_buf(),
                file_index: FileIndex::loading(generation.0),
                file_watcher: None,
                watchers_suspended: false,
                git_metadata_watcher: None,
                git_discovery: GitRepositoryDiscovery::NotRepository,
            },
        }
    }

    #[derive(Default)]
    struct TabSet {
        ids: Vec<u64>,
        active: usize,
        next: u64,
    }

    impl TabSet {
        fn add(&mut self) -> u64 {
            let id = self.next;
            self.next += 1;
            self.ids.push(id);
            self.active = self.ids.len() - 1;
            id
        }

        fn close(&mut self, id: u64) {
            if let Some(index) = self.ids.iter().position(|candidate| *candidate == id) {
                self.ids.remove(index);
                self.active = self.active.min(self.ids.len().saturating_sub(1));
            }
        }

        fn select(&mut self, id: u64) {
            if let Some(index) = self.ids.iter().position(|candidate| *candidate == id) {
                self.active = index;
            }
        }
    }

    #[test]
    fn tab_cycles_keep_active_index_valid() {
        let mut tabs = TabSet::default();
        tabs.add();
        for _ in 0..25 {
            let id = tabs.add();
            tabs.select(id);
            assert_eq!(tabs.ids[tabs.active], id);
            tabs.close(id);
            assert!(tabs.active < tabs.ids.len());
        }
    }

    #[test]
    fn project_workbench_starts_with_stable_terminal_and_inspector_identities() {
        let root = tempfile::tempdir().unwrap();
        let project = project_at(root.path());

        assert_eq!(
            project.workbench.active_pane,
            ProjectWorkbench::PRIMARY_GENERAL
        );
        assert_eq!(
            project.workbench.layout,
            WorkspaceLayoutNode::Leaf(ProjectWorkbench::PRIMARY_GENERAL)
        );
        assert!(matches!(
            project
                .workbench
                .panes
                .get(&ProjectWorkbench::PRIMARY_GENERAL),
            Some(WorkspacePane::General(_))
        ));
        assert!(matches!(
            project
                .workbench
                .panes
                .get(&ProjectWorkbench::PRIMARY_INSPECTOR),
            Some(WorkspacePane::Inspector(_))
        ));
    }

    #[test]
    fn pane_scope_must_match_the_active_project_and_a_live_pane() {
        let root = tempfile::tempdir().unwrap();
        let project = project_at(root.path());
        assert!(project.accepts_scope(project.id, project.primary_general_scope()));
        assert!(!project.accepts_scope(project.id + 1, project.primary_general_scope()));
        assert!(!project.accepts_scope(
            project.id,
            PaneScope {
                project_id: project.id,
                pane_id: WorkspacePaneId(99),
            }
        ));
    }

    #[test]
    fn primary_inspector_intent_controls_compatibility_layout() {
        let root = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());

        project.set_preferred_inspector_fraction(0.6);
        project.set_inspector_intent(InspectorIntent::Open);
        let WorkspaceLayoutNode::Split {
            axis,
            ratio,
            first,
            second,
        } = &project.workbench.layout
        else {
            panic!("opening the Inspector must split the workbench");
        };
        assert_eq!(*axis, SplitAxis::Vertical);
        assert!((*ratio - 0.4).abs() < f32::EPSILON * 4.0);
        assert_eq!(
            **first,
            WorkspaceLayoutNode::Leaf(ProjectWorkbench::PRIMARY_GENERAL)
        );
        assert_eq!(
            **second,
            WorkspaceLayoutNode::Leaf(ProjectWorkbench::PRIMARY_INSPECTOR)
        );

        project.set_inspector_intent(InspectorIntent::Closed);
        assert_eq!(
            project.workbench.layout,
            WorkspaceLayoutNode::Leaf(ProjectWorkbench::PRIMARY_GENERAL)
        );
    }

    #[test]
    fn inspector_context_caches_restore_files_and_git_presentation() {
        let root = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());
        let scope = project.inspector_scope();
        project
            .services
            .inspector_context
            .runtime_mut()
            .git_discovery = GitRepositoryDiscovery::Found {
            root: root.path().to_path_buf(),
        };
        {
            let inspector = project.inspector_at_mut(scope).unwrap();
            inspector.files.filter_query = "first".to_owned();
            inspector.files.selected_path = Some(root.path().join("src/main.rs"));
            inspector.git.commit_draft.subject = "first draft".to_owned();
        }

        let generation = project.begin_inspector_context_transition(
            InspectorScopeSource::Custom(second.path().to_path_buf()),
            second.path().to_path_buf(),
            None,
        );
        assert!(
            project.apply_inspector_context_runtime(InspectorContextRuntime {
                generation,
                browse_root: second.path().to_path_buf(),
                file_index: FileIndex::loading(generation.0),
                file_watcher: None,
                watchers_suspended: false,
                git_metadata_watcher: None,
                git_discovery: GitRepositoryDiscovery::Found {
                    root: second.path().to_path_buf(),
                },
            })
        );
        {
            let inspector = project.inspector_at_mut(scope).unwrap();
            inspector.files.filter_query = "second".to_owned();
            inspector.git.commit_draft.subject = "second draft".to_owned();
        }

        let generation = project.begin_inspector_context_transition(
            InspectorScopeSource::ProjectRoot,
            root.path().to_path_buf(),
            None,
        );
        assert!(
            project.apply_inspector_context_runtime(InspectorContextRuntime {
                generation,
                browse_root: root.path().to_path_buf(),
                file_index: FileIndex::loading(generation.0),
                file_watcher: None,
                watchers_suspended: false,
                git_metadata_watcher: None,
                git_discovery: GitRepositoryDiscovery::Found {
                    root: root.path().to_path_buf(),
                },
            })
        );

        let inspector = project.inspector_at(scope).unwrap();
        assert_eq!(inspector.files.filter_query, "first");
        assert_eq!(inspector.git.commit_draft.subject, "first draft");
    }

    #[test]
    fn repository_discovery_rejects_stale_context_generation_and_path() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());
        let generation = project.inspector_context_generation();
        let found = GitRepositoryDiscovery::Found {
            root: root.path().to_path_buf(),
        };

        assert!(
            !project
                .apply_git_repository_discovery(generation.next(), root.path(), found.clone())
                .unwrap()
        );
        assert!(
            !project
                .apply_git_repository_discovery(generation, other.path(), found)
                .unwrap()
        );
        assert_eq!(
            project.git_repository_discovery(),
            &GitRepositoryDiscovery::NotRepository
        );
        project.git_repository_mut().initialization_error = Some("git init failed".to_owned());
        assert!(
            project
                .apply_git_repository_discovery(
                    generation,
                    root.path(),
                    GitRepositoryDiscovery::NotRepository,
                )
                .unwrap()
        );
        assert_eq!(
            project.git_repository().initialization_error.as_deref(),
            Some("git init failed")
        );
    }

    #[test]
    fn context_cache_is_bounded_and_refreshes_recent_entries() {
        let mut cache = ContextCache::new(3);
        cache.insert("one", 1);
        cache.insert("two", 2);
        cache.insert("three", 3);
        cache.insert("one", 10);
        cache.insert("four", 4);

        let entries = cache
            .iter()
            .map(|(key, value)| (*key, *value))
            .collect::<Vec<_>>();
        assert_eq!(entries, vec![("four", 4), ("one", 10), ("three", 3)]);
        assert_eq!(cache.remove(&"two"), None);
    }

    #[test]
    fn inspector_context_switch_preserves_open_documents_outside_new_root() {
        let root = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let document = root.path().join("outside.md");
        std::fs::write(&document, "# retained").unwrap();
        let document = document.canonicalize().unwrap();
        let mut project = project_at(root.path());
        let scope = project.open_editor_path(&document, true).unwrap();

        let generation = project.begin_inspector_context_transition(
            InspectorScopeSource::Custom(second.path().to_path_buf()),
            second.path().to_path_buf(),
            None,
        );
        assert!(
            project.apply_inspector_context_runtime(InspectorContextRuntime {
                generation,
                browse_root: second.path().to_path_buf(),
                file_index: FileIndex::loading(generation.0),
                file_watcher: None,
                watchers_suspended: false,
                git_metadata_watcher: None,
                git_discovery: GitRepositoryDiscovery::NotRepository,
            })
        );

        assert_eq!(project.editor_view_at(scope).unwrap().1.path, document);
    }

    #[test]
    fn opening_a_different_file_creates_an_independent_view_at_line_one() {
        let root = tempfile::tempdir().unwrap();
        let first_path = root.path().join("first.md");
        let second_path = root.path().join("second.md");
        std::fs::write(&first_path, "zero\none\ntwo\nthree").unwrap();
        std::fs::write(&second_path, "fresh\ncontent").unwrap();
        let mut project = project_at(root.path());

        let first_scope = project.open_editor_path(&first_path, true).unwrap();
        let _ = project
            .update_editor_view(first_scope, &EditorMessage::GotoPosition(3, 2))
            .unwrap();
        let second_scope = project.open_editor_path(&second_path, true).unwrap();

        assert_eq!(
            project
                .editor_view_at(first_scope)
                .unwrap()
                .0
                .cursor_position(),
            (3, 2)
        );
        assert_eq!(
            project
                .editor_view_at(second_scope)
                .unwrap()
                .0
                .cursor_position(),
            (0, 0)
        );
        assert_eq!(
            project
                .inspector_at(project.inspector_scope())
                .unwrap()
                .files
                .active_shared_editor_view,
            Some(second_scope.view_id)
        );
    }

    #[test]
    fn primary_editor_persistence_maps_paths_to_shared_documents_and_view_state() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("persisted.md");
        std::fs::write(&path, "# persisted").unwrap();
        let path = path.canonicalize().unwrap();
        let mut project = project_at(root.path());
        let scope = project.open_editor_path(&path, true).unwrap();
        let view = project.editor_view_mut_at(scope).unwrap();
        view.markdown_presentation = crate::files::MarkdownPresentation::Preview;
        view.markdown_preview_scroll = 0.4;

        let inspector = project.inspector_at(project.inspector_scope()).unwrap();
        let persisted = PrimaryEditorPersistenceAdapter::persist(&project, inspector);

        assert_eq!(persisted.open_files, vec![path.clone()]);
        assert_eq!(persisted.active_file, Some(path.clone()));
        assert_eq!(persisted.buffer_states.len(), 1);
        assert_eq!(persisted.buffer_states[0].path, path);
        assert!(persisted.buffer_states[0].wrap);
        assert_eq!(
            persisted.buffer_states[0].markdown_presentation,
            crate::files::MarkdownPresentation::Preview
        );
        assert_eq!(persisted.buffer_states[0].markdown_preview_scroll, 0.4);
    }

    #[test]
    fn stale_inspector_context_preparation_is_discarded() {
        let root = tempfile::tempdir().unwrap();
        let first_root = tempfile::tempdir().unwrap();
        let second_root = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());
        let first = project.begin_inspector_context_transition(
            InspectorScopeSource::Custom(first_root.path().to_path_buf()),
            first_root.path().to_path_buf(),
            None,
        );
        let second = project.begin_inspector_context_transition(
            InspectorScopeSource::Custom(second_root.path().to_path_buf()),
            second_root.path().to_path_buf(),
            None,
        );

        assert!(
            !project.apply_inspector_context_runtime(InspectorContextRuntime {
                generation: first,
                browse_root: first_root.path().to_path_buf(),
                file_index: FileIndex::loading(first.0),
                file_watcher: None,
                watchers_suspended: false,
                git_metadata_watcher: None,
                git_discovery: GitRepositoryDiscovery::NotRepository,
            })
        );
        assert!(
            project.apply_inspector_context_runtime(InspectorContextRuntime {
                generation: second,
                browse_root: second_root.path().to_path_buf(),
                file_index: FileIndex::loading(second.0),
                file_watcher: None,
                watchers_suspended: false,
                git_metadata_watcher: None,
                git_discovery: GitRepositoryDiscovery::NotRepository,
            })
        );
        assert_eq!(project.inspector_browse_root(), second_root.path());
    }

    #[test]
    fn invalid_compatibility_split_fractions_are_clamped() {
        let root = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());

        project.set_preferred_inspector_fraction(f32::NAN);
        assert_eq!(project.inspector_placement().preferred_fraction, 0.5);
        project.set_preferred_inspector_fraction(0.9);
        assert_eq!(project.inspector_placement().preferred_fraction, 0.65);
    }

    #[test]
    fn rapid_retargets_receive_monotonic_generations() {
        let root = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());
        let first = project.begin_root_retarget(root.path().join("first"));
        let second = project.begin_root_retarget(root.path().join("second"));
        assert_eq!(first, RootGeneration(1));
        assert_eq!(second, RootGeneration(2));
        assert_eq!(project.requested_root_generation(), Some(second));
    }

    #[test]
    fn stale_root_preparation_cannot_replace_the_current_request() {
        let root = tempfile::tempdir().unwrap();
        let next = tempfile::tempdir().unwrap();
        let newest = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());
        let first = project.begin_root_retarget(next.path().to_path_buf());
        let second = project.begin_root_retarget(newest.path().to_path_buf());

        assert!(!project.accepts_generation(first));
        assert!(!project.accepts_generation(second));
        assert!(!project.apply_root_runtime(prepared_runtime(next.path(), first)));
        assert_eq!(project.root(), root.path());
        assert!(project.apply_root_runtime(prepared_runtime(newest.path(), second)));
        assert!(project.accepts_generation(second));
        assert_eq!(project.root(), newest.path());
        assert_eq!(project.root_generation(), second);
    }

    #[test]
    fn failed_retarget_keeps_the_previous_runtime_visible() {
        let root = tempfile::tempdir().unwrap();
        let mut project = project_at(root.path());
        let generation = project.begin_root_retarget(root.path().join("missing"));
        assert!(project.reject_root_runtime(generation, "unavailable".into()));
        assert_eq!(project.root(), root.path());
        let scope = project.inspector_scope();
        assert_eq!(
            project
                .inspector_at(scope)
                .expect("primary Inspector must exist")
                .files
                .error
                .as_deref(),
            Some("unavailable")
        );
    }
}
