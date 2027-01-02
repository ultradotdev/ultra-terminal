use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use directories::{ProjectDirs, UserDirs};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use ultra_terminal_theme::{DEFAULT_THEME_NAME, ThemeSpec};

use crate::agents::{AgentProviderId, AgentSessionKey};
use crate::documents::{DocumentId, EditorViewId};
use crate::files::MarkdownPresentation;
use crate::git::DiffSource;
use crate::preview::{PreviewLocation, PreviewViewId};
use crate::ui::layout::{InspectorIntent, InspectorUtilityIntent, ProjectRailIntent};
use crate::ui::metrics::{Metrics, UiDensity};
use crate::workspace::{
    InspectorMode, InspectorScopeSource, ProjectId, SplitAxis, TabId, WorkspaceLayoutNode,
    WorkspacePaneId, WorkspaceTabId,
};

pub const CONFIG_SCHEMA_VERSION: u32 = 4;
pub const WORKSPACE_SCHEMA_VERSION: u32 = 7;
pub const NORMAL_WINDOW_WIDTH_DEFAULT: f32 = 1440.0;
pub const NORMAL_WINDOW_HEIGHT_DEFAULT: f32 = 900.0;
pub const NORMAL_WINDOW_WIDTH_MIN: f32 = 1200.0;
pub const NORMAL_WINDOW_HEIGHT_MIN: f32 = 640.0;
const NORMAL_WINDOW_DIMENSION_MAX: f32 = 32_768.0;
const PRODUCT_STATE_MARKER: &str = "product-state.json";
const PRODUCT_STATE_LOCK: &str = ".product-state-migration.lock";
const PRODUCT_STATE_TRANSACTION: &str = ".product-state-migration.json";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TerminalMouseBypassModifier {
    #[default]
    Shift,
    Alt,
    Logo,
    Disabled,
}

impl TerminalMouseBypassModifier {
    pub const ALL: [Self; 4] = [Self::Shift, Self::Alt, Self::Logo, Self::Disabled];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Shift => "Shift",
            Self::Alt => "Option",
            Self::Logo => "Command",
            Self::Disabled => "Off",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TerminalScrollDirection {
    #[default]
    Natural,
    Inverted,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(default)]
pub struct ShortcutModifiersConfig {
    pub command: bool,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShortcutChordConfig {
    pub key: String,
    #[serde(flatten)]
    pub modifiers: ShortcutModifiersConfig,
}

impl ShortcutChordConfig {
    pub fn is_valid(&self) -> bool {
        !self.key.trim().is_empty()
            && !self.key.chars().any(char::is_control)
            && self.key.chars().count() <= 32
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ShortcutOverride {
    pub binding: Option<ShortcutChordConfig>,
}

impl TerminalScrollDirection {
    pub const ALL: [Self; 2] = [Self::Natural, Self::Inverted];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Natural => "Natural",
            Self::Inverted => "Inverted",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LogicalSize {
    pub width: f32,
    pub height: f32,
}

impl Default for LogicalSize {
    fn default() -> Self {
        Self {
            width: NORMAL_WINDOW_WIDTH_DEFAULT,
            height: NORMAL_WINDOW_HEIGHT_DEFAULT,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LogicalPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedWindowState {
    pub normal_size: LogicalSize,
    pub normal_position: Option<LogicalPoint>,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl Default for PersistedWindowState {
    fn default() -> Self {
        Self {
            normal_size: LogicalSize::default(),
            normal_position: None,
            maximized: false,
            fullscreen: false,
        }
    }
}

impl PersistedWindowState {
    pub fn validated(self) -> Self {
        let defaults = Self::default();
        let width = if self.normal_size.width.is_finite() {
            self.normal_size
                .width
                .clamp(NORMAL_WINDOW_WIDTH_MIN, NORMAL_WINDOW_DIMENSION_MAX)
        } else {
            defaults.normal_size.width
        };
        let height = if self.normal_size.height.is_finite() {
            self.normal_size
                .height
                .clamp(NORMAL_WINDOW_HEIGHT_MIN, NORMAL_WINDOW_DIMENSION_MAX)
        } else {
            defaults.normal_size.height
        };
        let normal_position = self
            .normal_position
            .filter(|position| position.x.is_finite() && position.y.is_finite());
        Self {
            normal_size: LogicalSize { width, height },
            normal_position,
            maximized: self.maximized,
            fullscreen: self.fullscreen,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CandidatePaths {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub workspace_file: PathBuf,
    pub themes_dir: PathBuf,
    pub preview_config_dir: Option<PathBuf>,
    pub legacy_config_file: Option<PathBuf>,
    pub legacy_workspace_file: Option<PathBuf>,
    pub persistence_blocked: bool,
}

impl CandidatePaths {
    pub fn discover() -> Self {
        if let Some(config_dir) = std::env::var_os("ULTRA_TERMINAL_CONFIG_HOME")
            .or_else(|| std::env::var_os("ULTRA_ICED_CONFIG_HOME"))
            .map(PathBuf::from)
        {
            return Self::for_config_dir(config_dir);
        }
        if !cfg!(feature = "ultra-themes") {
            let dir = ProjectDirs::from("org", "Community", "TerminalWorkspace")
                .map(|dirs| dirs.config_dir().to_path_buf())
                .unwrap_or_else(|| std::env::temp_dir().join("terminal-workspace"));
            return Self::for_config_dir(dir);
        }
        let stable = ProjectDirs::from("dev", "Ultra", "UltraTerminal")
            .map(|dirs| dirs.config_dir().to_path_buf())
            .unwrap_or_else(|| std::env::temp_dir().join("ultra-terminal"));
        let preview = ProjectDirs::from("dev", "Ultra", "UltraTerminalIcedPreview")
            .map(|dirs| dirs.config_dir().to_path_buf());
        Self::with_migration_sources(stable.clone(), preview, Some(stable))
    }

    pub fn for_config_dir(config_dir: PathBuf) -> Self {
        Self::with_migration_sources(config_dir, None, None)
    }

    pub fn with_migration_sources(
        config_dir: PathBuf,
        preview_config_dir: Option<PathBuf>,
        legacy_config_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            config_file: config_dir.join("config.json"),
            workspace_file: config_dir.join("workspace.json"),
            themes_dir: config_dir.join("themes"),
            config_dir,
            preview_config_dir,
            legacy_config_file: legacy_config_dir
                .as_ref()
                .map(|root| root.join("config.json")),
            legacy_workspace_file: legacy_config_dir.map(|root| root.join("session.json")),
            persistence_blocked: false,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        fs::create_dir_all(&self.config_dir).with_context(|| {
            format!(
                "failed to create candidate config directory {}",
                self.config_dir.display()
            )
        })?;
        fs::create_dir_all(&self.themes_dir)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ProductStateSource {
    Stable,
    IcedPreview,
    LegacyEgui,
    Defaults,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProductMigrationRecord {
    pub schema_version: u32,
    pub source: ProductStateSource,
    pub product_version: String,
    pub completed_at_unix_ms: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProductMigrationOutcome {
    ExistingStable,
    ImportedPreview,
    LegacyAvailable,
    Defaults,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductMigrationFailure {
    pub message: String,
}

impl std::fmt::Display for ProductMigrationFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ProductMigrationFailure {}

struct MigrationLock {
    path: PathBuf,
}

impl Drop for MigrationLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CandidateConfig {
    pub schema_version: u32,
    pub shell: String,
    pub theme: String,
    pub font_family: String,
    pub font_size: f32,
    pub scrollback: usize,
    pub terminal_mouse_bypass_modifier: TerminalMouseBypassModifier,
    pub terminal_scroll_direction: TerminalScrollDirection,
    pub confirm_paste: bool,
    pub activity_notifications: bool,
    pub zsh_suggestions: bool,
    pub prompt_editing: bool,
    // Earlier review builds saved true by default. Require a fresh opt-in.
    #[serde(rename = "plaintext_recovery_opt_in")]
    pub crash_recovery: bool,
    pub restore_workspace: bool,
    pub default_directory: PathBuf,
    pub project_rail_intent: ProjectRailIntent,
    pub project_rail_width_px: f32,
    pub project_rail_auto_hide_delay_ms: u64,
    pub inspector_utility_auto_hide_delay_ms: u64,
    pub inspector_utility_auto_hide_width_px: f32,
    pub command_palette_visible_rows: usize,
    pub ui_density: UiDensity,
    pub wrap_long_lines: bool,
    pub new_project_inspector_open: bool,
    pub collapse_empty_pane_after_tab_move: bool,
    pub shortcut_overrides: BTreeMap<String, ShortcutOverride>,
    pub window: PersistedWindowState,
}

impl Default for CandidateConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            shell: default_shell(),
            theme: DEFAULT_THEME_NAME.into(),
            font_family: "Automatic".into(),
            font_size: 13.0,
            scrollback: 10_000,
            terminal_mouse_bypass_modifier: TerminalMouseBypassModifier::Shift,
            terminal_scroll_direction: TerminalScrollDirection::Natural,
            confirm_paste: true,
            activity_notifications: false,
            zsh_suggestions: false,
            prompt_editing: false,
            crash_recovery: false,
            restore_workspace: true,
            default_directory: home_directory(),
            project_rail_intent: ProjectRailIntent::Pinned,
            project_rail_width_px: Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            project_rail_auto_hide_delay_ms: Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS,
            inspector_utility_auto_hide_delay_ms: Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS,
            inspector_utility_auto_hide_width_px:
                Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT,
            command_palette_visible_rows: Metrics::COMMAND_PALETTE_VISIBLE_ROWS_DEFAULT,
            ui_density: UiDensity::Standard,
            wrap_long_lines: true,
            new_project_inspector_open: false,
            collapse_empty_pane_after_tab_move: false,
            shortcut_overrides: BTreeMap::new(),
            window: PersistedWindowState::default(),
        }
    }
}

fn default_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| shell_is_available(shell))
        .unwrap_or_else(|| {
            ["/bin/zsh", "/bin/sh"]
                .into_iter()
                .find(|shell| Path::new(shell).is_file())
                .unwrap_or("/bin/sh")
                .to_owned()
        })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedWorkspace {
    pub schema_version: u32,
    pub active_project_id: ProjectId,
    #[serde(default = "default_inspector_visible")]
    pub inspector_visible: bool,
    pub projects: Vec<PersistedProject>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedProject {
    #[serde(default)]
    pub terminal_workspace: bool,
    pub id: ProjectId,
    pub name: String,
    pub root: PathBuf,
    pub git_root: Option<PathBuf>,
    pub active_tab_id: TabId,
    pub inspector_mode: InspectorMode,
    #[serde(default)]
    pub inspector_intent: Option<InspectorIntent>,
    #[serde(default = "default_inspector_fraction")]
    pub preferred_inspector_fraction: f32,
    #[serde(default)]
    pub inspector_utility_intent: InspectorUtilityIntent,
    #[serde(default)]
    pub inspector_context: PersistedInspectorContext,
    #[serde(default)]
    pub files: PersistedFiles,
    #[serde(default)]
    pub git: PersistedGit,
    #[serde(default)]
    pub agent_sessions: PersistedAgentSessionsPresentation,
    #[serde(default)]
    pub inspector_previews: PersistedInspectorPreviews,
    #[serde(default)]
    pub workbench: Option<PersistedProjectWorkbench>,
    pub tabs: Vec<PersistedTerminalTab>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PersistedAgentSessionsPresentation {
    pub query: String,
    pub selected_session: Option<AgentSessionKey>,
    pub expanded_providers: Vec<AgentProviderId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PersistedInspectorPreviews {
    pub active: Option<PreviewViewId>,
    pub views: Vec<PersistedPreviewView>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedProjectWorkbench {
    #[serde(default = "default_primary_general_pane_id")]
    pub primary_general_pane_id: WorkspacePaneId,
    pub general_layout: PersistedLayoutNode,
    pub active_pane_id: WorkspacePaneId,
    pub panes: Vec<PersistedGeneralPane>,
}

const fn default_primary_general_pane_id() -> WorkspacePaneId {
    WorkspacePaneId(1)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum PersistedLayoutNode {
    Leaf(WorkspacePaneId),
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<PersistedLayoutNode>,
        second: Box<PersistedLayoutNode>,
    },
}

impl From<&WorkspaceLayoutNode> for PersistedLayoutNode {
    fn from(node: &WorkspaceLayoutNode) -> Self {
        match node {
            WorkspaceLayoutNode::Leaf(pane_id) => Self::Leaf(*pane_id),
            WorkspaceLayoutNode::Split {
                axis,
                ratio,
                first,
                second,
            } => Self::Split {
                axis: *axis,
                ratio: *ratio,
                first: Box::new(Self::from(first.as_ref())),
                second: Box::new(Self::from(second.as_ref())),
            },
        }
    }
}

impl From<&PersistedLayoutNode> for WorkspaceLayoutNode {
    fn from(node: &PersistedLayoutNode) -> Self {
        match node {
            PersistedLayoutNode::Leaf(pane_id) => Self::Leaf(*pane_id),
            PersistedLayoutNode::Split {
                axis,
                ratio,
                first,
                second,
            } => Self::Split {
                axis: *axis,
                ratio: *ratio,
                first: Box::new(Self::from(first.as_ref())),
                second: Box::new(Self::from(second.as_ref())),
            },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedGeneralPane {
    pub id: WorkspacePaneId,
    #[serde(default)]
    pub active_tab_id: Option<WorkspaceTabId>,
    pub tabs: Vec<PersistedWorkspaceTabEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedWorkspaceTabEntry {
    pub id: WorkspaceTabId,
    pub content: PersistedWorkspaceTab,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "state")]
pub enum PersistedWorkspaceTab {
    Terminal(PersistedTerminalTab),
    Editor(PersistedEditorView),
    Agent(PersistedAgentTab),
    Preview(PersistedPreviewView),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedPreviewView {
    pub view_id: PreviewViewId,
    pub title: String,
    pub location: PreviewLocation,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedEditorView {
    pub view_id: EditorViewId,
    pub document_id: DocumentId,
    pub document_path: PathBuf,
    pub cursor_line: usize,
    pub cursor_column: usize,
    pub viewport_scroll: f32,
    pub wrap: bool,
    pub markdown_presentation: MarkdownPresentation,
    pub markdown_preview_scroll: f32,
    #[serde(default)]
    pub language_override: Option<crate::language::LanguageSelection>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedAgentTab {
    pub provider: String,
    pub native_session_id: Option<String>,
    pub title: String,
    pub working_directory: PathBuf,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedInspectorContext {
    pub source: InspectorScopeSource,
    pub custom_folder: Option<PathBuf>,
    pub browse_contexts: Vec<PersistedFilesContext>,
    pub repository_contexts: Vec<PersistedGitContext>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedFilesContext {
    pub root: PathBuf,
    pub filter_query: String,
    pub expanded_directories: Vec<PathBuf>,
    pub selected_path: Option<PathBuf>,
    pub tree_scroll: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedGitContext {
    pub root: PathBuf,
    pub selected_path: Option<PathBuf>,
    pub selected_source: Option<DiffSource>,
    pub expanded_paths: Vec<PathBuf>,
    pub expansion_initialized: bool,
    pub review_scroll: f32,
    pub commit_message: String,
    pub commit_body: String,
    pub branch_input: String,
    pub recent_branches: Vec<String>,
}

fn default_inspector_visible() -> bool {
    true
}

fn default_inspector_fraction() -> f32 {
    0.5
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PersistedFiles {
    pub filter_query: String,
    pub open_files: Vec<PathBuf>,
    pub active_file: Option<PathBuf>,
    pub expanded_directories: Vec<PathBuf>,
    #[serde(default)]
    pub buffer_states: Vec<PersistedBufferState>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedBufferState {
    pub path: PathBuf,
    pub wrap: bool,
    pub markdown_presentation: MarkdownPresentation,
    pub markdown_preview_scroll: f32,
    pub language_override: Option<crate::language::LanguageSelection>,
}

impl Default for PersistedBufferState {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            wrap: true,
            markdown_presentation: MarkdownPresentation::Raw,
            markdown_preview_scroll: 0.0,
            language_override: None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PersistedGit {
    pub selected_path: Option<PathBuf>,
    pub selected_source: Option<DiffSource>,
    #[serde(default)]
    pub expanded_paths: Vec<PathBuf>,
    #[serde(default)]
    pub expansion_initialized: bool,
    pub commit_message: String,
    #[serde(default)]
    pub commit_body: String,
    pub branch_input: String,
    #[serde(default)]
    pub recent_branches: Vec<String>,
    #[serde(default)]
    pub diff_states: Vec<PersistedDiffState>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedDiffState {
    pub path: PathBuf,
    pub source: DiffSource,
    pub wrap: bool,
}

impl Default for PersistedDiffState {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            source: DiffSource::Unstaged,
            wrap: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PersistedTerminalTab {
    pub id: TabId,
    pub title: String,
    pub working_directory: PathBuf,
}

impl PersistedWorkspace {
    pub fn validate(&self) -> Result<()> {
        if self.schema_version != WORKSPACE_SCHEMA_VERSION {
            bail!("unsupported workspace schema {}", self.schema_version);
        }
        if self.projects.is_empty() {
            bail!("workspace contains no projects");
        }
        if self
            .projects
            .iter()
            .filter(|p| p.terminal_workspace)
            .count()
            > 1
        {
            bail!("duplicate Terminal workspace");
        }
        let mut project_ids = HashSet::new();
        let mut terminal_tab_ids = HashSet::new();
        for project in &self.projects {
            if !project_ids.insert(project.id) {
                bail!("duplicate project id {}", project.id);
            }
            let workbench = project.workbench.as_ref().ok_or_else(|| {
                anyhow::anyhow!("project {} has no persisted workbench", project.name)
            })?;
            validate_persisted_workbench(workbench, &mut terminal_tab_ids)?;
        }
        if !project_ids.contains(&self.active_project_id) {
            bail!("workspace has a missing active project");
        }
        Ok(())
    }
}

fn validate_persisted_workbench(
    workbench: &PersistedProjectWorkbench,
    terminal_tab_ids: &mut HashSet<TabId>,
) -> Result<()> {
    if workbench.panes.is_empty() {
        bail!("persisted workbench contains no general panes");
    }
    let mut pane_ids = HashSet::new();
    let mut workspace_tab_ids = HashSet::new();
    for pane in &workbench.panes {
        if pane.id == WorkspacePaneId(2) {
            bail!("general pane id 2 is reserved for the singleton Inspector");
        }
        if !pane_ids.insert(pane.id) {
            bail!("duplicate general pane id {}", pane.id.0);
        }
        match pane.active_tab_id {
            None if pane.tabs.is_empty() => {}
            Some(active_tab_id) if pane.tabs.iter().any(|tab| tab.id == active_tab_id) => {}
            None => bail!("general pane {} has no active tab", pane.id.0),
            Some(_) => bail!("general pane {} has a missing active tab", pane.id.0),
        }
        for tab in &pane.tabs {
            if !workspace_tab_ids.insert(tab.id) {
                bail!("duplicate workspace tab id {}", tab.id.0);
            }
            if let PersistedWorkspaceTab::Terminal(terminal) = &tab.content {
                if !terminal_tab_ids.insert(terminal.id) {
                    bail!("duplicate terminal tab id {}", terminal.id);
                }
            }
        }
    }
    if !pane_ids.contains(&workbench.active_pane_id) {
        bail!("persisted workbench has a missing active pane");
    }
    if !pane_ids.contains(&workbench.primary_general_pane_id) {
        bail!("persisted workbench has a missing primary general pane");
    }
    let mut layout_leaves = HashSet::new();
    validate_persisted_layout(&workbench.general_layout, &pane_ids, &mut layout_leaves)?;
    if layout_leaves != pane_ids {
        bail!("persisted layout does not contain every general pane exactly once");
    }
    Ok(())
}

fn validate_persisted_layout(
    node: &PersistedLayoutNode,
    pane_ids: &HashSet<WorkspacePaneId>,
    leaves: &mut HashSet<WorkspacePaneId>,
) -> Result<()> {
    match node {
        PersistedLayoutNode::Leaf(pane_id) => {
            if !pane_ids.contains(pane_id) {
                bail!("persisted layout references missing pane {}", pane_id.0);
            }
            if !leaves.insert(*pane_id) {
                bail!("persisted layout repeats pane {}", pane_id.0);
            }
        }
        PersistedLayoutNode::Split {
            ratio,
            first,
            second,
            ..
        } => {
            if !ratio.is_finite() || !(0.0..=1.0).contains(ratio) {
                bail!("persisted split ratio must be finite and between zero and one");
            }
            validate_persisted_layout(first, pane_ids, leaves)?;
            validate_persisted_layout(second, pane_ids, leaves)?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct StartupState {
    pub paths: CandidatePaths,
    pub config: CandidateConfig,
    pub workspace: Option<PersistedWorkspace>,
    pub first_launch: bool,
    pub legacy_available: bool,
    pub migration_outcome: ProductMigrationOutcome,
    pub migration_failure: Option<ProductMigrationFailure>,
    pub warnings: Vec<String>,
}

pub fn load_startup() -> StartupState {
    load_startup_from(CandidatePaths::discover())
}

pub fn load_startup_from(mut paths: CandidatePaths) -> StartupState {
    let (migration_outcome, migration_failure) = match prepare_product_state(&paths) {
        Ok(outcome) => (outcome, None),
        Err(error) => {
            paths.persistence_blocked = true;
            (ProductMigrationOutcome::Defaults, Some(error))
        }
    };
    if matches!(migration_outcome, ProductMigrationOutcome::LegacyAvailable)
        && let Some(backup) = latest_legacy_backup(&paths)
    {
        paths.legacy_config_file = Some(backup.join("config.json"));
        paths.legacy_workspace_file = Some(backup.join("session.json"));
    }
    let first_launch = matches!(migration_outcome, ProductMigrationOutcome::LegacyAvailable)
        || !paths.config_file.exists() && !paths.workspace_file.exists();
    let mut warnings = Vec::new();
    if !paths.persistence_blocked
        && let Err(error) = paths.ensure()
    {
        warnings.push(error.to_string());
    }
    let mut config = load_json::<CandidateConfig>(&paths.config_file, &mut warnings)
        .unwrap_or_else(CandidateConfig::default);
    let clamped_auto_hide_delay =
        Metrics::clamp_project_rail_auto_hide_delay_ms(config.project_rail_auto_hide_delay_ms);
    let clamped_inspector_utility_auto_hide_delay =
        Metrics::clamp_project_rail_auto_hide_delay_ms(config.inspector_utility_auto_hide_delay_ms);
    let clamped_inspector_utility_auto_hide_width =
        Metrics::clamp_inspector_utility_auto_hide_width_px(
            config.inspector_utility_auto_hide_width_px,
        );
    let clamped_command_palette_visible_rows =
        Metrics::clamp_command_palette_visible_rows(config.command_palette_visible_rows);
    let clamped_project_rail_width =
        Metrics::clamp_project_rail_width_px(config.project_rail_width_px);
    let validated_window = config.window.validated();
    let configured_shell_available = shell_is_available(&config.shell);
    let shortcut_count = config.shortcut_overrides.len();
    config.shortcut_overrides.retain(|command_id, shortcut| {
        !command_id.trim().is_empty()
            && shortcut
                .binding
                .as_ref()
                .is_none_or(ShortcutChordConfig::is_valid)
    });
    let config_needs_write = !paths.config_file.exists()
        || config.schema_version != CONFIG_SCHEMA_VERSION
        || config.default_directory.as_os_str().is_empty()
        || !configured_shell_available
        || config.project_rail_width_px != clamped_project_rail_width
        || config.project_rail_auto_hide_delay_ms != clamped_auto_hide_delay
        || config.inspector_utility_auto_hide_delay_ms != clamped_inspector_utility_auto_hide_delay
        || config.inspector_utility_auto_hide_width_px != clamped_inspector_utility_auto_hide_width
        || config.command_palette_visible_rows != clamped_command_palette_visible_rows
        || config.shortcut_overrides.len() != shortcut_count
        || config.window != validated_window;
    config.schema_version = CONFIG_SCHEMA_VERSION;
    config.project_rail_width_px = clamped_project_rail_width;
    config.project_rail_auto_hide_delay_ms = clamped_auto_hide_delay;
    config.inspector_utility_auto_hide_delay_ms = clamped_inspector_utility_auto_hide_delay;
    config.inspector_utility_auto_hide_width_px = clamped_inspector_utility_auto_hide_width;
    config.command_palette_visible_rows = clamped_command_palette_visible_rows;
    config.window = validated_window;
    if config.default_directory.as_os_str().is_empty() {
        config.default_directory = home_directory();
    }
    if !configured_shell_available {
        let unavailable = config.shell.clone();
        config.shell = CandidateConfig::default().shell;
        warnings.push(format!(
            "Configured shell {unavailable} is unavailable; using {} instead.",
            config.shell
        ));
    }
    if !paths.persistence_blocked
        && config_needs_write
        && let Err(error) = save_config(&paths, &config)
    {
        warnings.push(error.to_string());
    }
    let workspace = if paths.persistence_blocked {
        None
    } else {
        load_workspace(&paths, config.restore_workspace, &mut warnings)
    };
    let legacy_available = matches!(migration_outcome, ProductMigrationOutcome::LegacyAvailable)
        || first_launch
            && paths
                .legacy_workspace_file
                .as_ref()
                .is_some_and(|path| path.is_file());
    if matches!(migration_outcome, ProductMigrationOutcome::ImportedPreview) {
        warnings.push("Imported settings and workspace from Ultra Terminal Iced Preview.".into());
    }
    StartupState {
        paths,
        config,
        workspace,
        first_launch,
        legacy_available,
        migration_outcome,
        migration_failure,
        warnings,
    }
}

pub fn prepare_product_state(
    paths: &CandidatePaths,
) -> std::result::Result<ProductMigrationOutcome, ProductMigrationFailure> {
    prepare_product_state_inner(paths).map_err(|error| ProductMigrationFailure {
        message: error.to_string(),
    })
}

fn prepare_product_state_inner(paths: &CandidatePaths) -> Result<ProductMigrationOutcome> {
    let migration_enabled = paths.preview_config_dir.is_some()
        || paths.legacy_config_file.is_some()
        || paths.legacy_workspace_file.is_some();
    if !migration_enabled {
        return Ok(if valid_stable_iced_state(paths)? {
            ProductMigrationOutcome::ExistingStable
        } else {
            ProductMigrationOutcome::Defaults
        });
    }

    fs::create_dir_all(&paths.config_dir).with_context(|| {
        format!(
            "failed to prepare stable data directory {}",
            paths.config_dir.display()
        )
    })?;
    let marker_path = paths.config_dir.join(PRODUCT_STATE_MARKER);
    let transaction_path = paths.config_dir.join(PRODUCT_STATE_TRANSACTION);
    if let Some(record) = load_migration_marker(&marker_path)? {
        if matches!(record.source, ProductStateSource::Defaults) {
            return Ok(ProductMigrationOutcome::Defaults);
        }
        if valid_stable_iced_state(paths)? {
            return Ok(ProductMigrationOutcome::ExistingStable);
        }
    }
    if !transaction_path.exists() && valid_stable_iced_state(paths)? {
        write_migration_marker(paths, ProductStateSource::Stable)?;
        return Ok(ProductMigrationOutcome::ExistingStable);
    }

    if let Some(preview) = paths.preview_config_dir.as_ref()
        && valid_preview_state(preview)?
    {
        let _lock = acquire_migration_lock(paths)?;
        atomic_json_write(
            &transaction_path,
            &serde_json::json!({
                "schema_version": 1,
                "source": "iced-preview",
                "source_path": preview,
            }),
        )?;
        let backup = backup_legacy_state(paths)?;
        import_preview_state(paths, preview, backup.as_deref())?;
        write_migration_marker(paths, ProductStateSource::IcedPreview)?;
        archive_transaction(&transaction_path, paths)?;
        return Ok(ProductMigrationOutcome::ImportedPreview);
    }

    let legacy_available = paths
        .legacy_workspace_file
        .as_ref()
        .is_some_and(|path| path.is_file());
    if legacy_available {
        backup_legacy_state(paths)?;
        return Ok(ProductMigrationOutcome::LegacyAvailable);
    }
    Ok(ProductMigrationOutcome::Defaults)
}

fn load_migration_marker(path: &Path) -> Result<Option<ProductMigrationRecord>> {
    if !path.is_file() {
        return Ok(None);
    }
    let marker = serde_json::from_slice(&fs::read(path)?)
        .with_context(|| format!("failed to read migration marker {}", path.display()))?;
    Ok(Some(marker))
}

pub fn start_fresh_product_state(paths: &CandidatePaths) -> Result<()> {
    fs::create_dir_all(&paths.config_dir)?;
    let _lock = acquire_migration_lock(paths)?;
    let backup = paths.config_dir.join("migration-backups").join(format!(
        "start-fresh-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    ));
    fs::create_dir_all(&backup)?;
    let targets = [
        paths.config_file.clone(),
        paths.workspace_file.clone(),
        paths.themes_dir.clone(),
        paths.config_dir.join(PRODUCT_STATE_MARKER),
        paths.config_dir.join(PRODUCT_STATE_TRANSACTION),
    ];
    let mut preserved = Vec::new();
    for target in &targets {
        if target.exists() {
            let destination = backup.join(entry_file_name(target)?);
            fs::rename(target, &destination)?;
            preserved.push((target.to_path_buf(), destination));
        }
    }
    if let Err(error) = write_migration_marker(paths, ProductStateSource::Defaults) {
        for (target, source) in preserved.iter().rev() {
            if source.exists() {
                let _ = fs::rename(source, target);
            }
        }
        return Err(error);
    }
    Ok(())
}

fn acquire_migration_lock(paths: &CandidatePaths) -> Result<MigrationLock> {
    let path = paths.config_dir.join(PRODUCT_STATE_LOCK);
    if path.is_file() && !migration_lock_owner_is_alive(&path) {
        let archived = paths.config_dir.join("migration-backups").join(format!(
            "stale-lock-{}.txt",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        ));
        if let Some(parent) = archived.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&path, archived).context("failed to preserve stale migration lock")?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| {
            format!(
                "another Ultra Terminal state migration is active ({})",
                path.display()
            )
        })?;
    writeln!(file, "pid={}", std::process::id())?;
    file.sync_all()?;
    Ok(MigrationLock { path })
}

fn migration_lock_owner_is_alive(path: &Path) -> bool {
    let Some(pid) = fs::read_to_string(path).ok().and_then(|contents| {
        contents
            .trim()
            .strip_prefix("pid=")
            .and_then(|value| value.parse::<i32>().ok())
    }) else {
        return false;
    };
    #[cfg(unix)]
    unsafe {
        libc::kill(pid, 0) == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

fn valid_stable_iced_state(paths: &CandidatePaths) -> Result<bool> {
    let config = validate_config_file(&paths.config_file)?;
    let workspace = validate_workspace_file(&paths.workspace_file)?;
    Ok(config || workspace)
}

fn valid_preview_state(root: &Path) -> Result<bool> {
    if !root.is_dir() {
        return Ok(false);
    }
    let config = validate_config_file(&root.join("config.json"))?;
    let workspace = validate_workspace_file(&root.join("workspace.json"))?;
    validate_theme_directory(&root.join("themes"))?;
    Ok(config || workspace)
}

fn validate_config_file(path: &Path) -> Result<bool> {
    if !path.is_file() {
        return Ok(false);
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read product config {}", path.display()))?;
    let value: Value = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse product config {}", path.display()))?;
    if value
        .get("schema_version")
        .and_then(Value::as_u64)
        .is_none()
    {
        return Ok(false);
    }
    serde_json::from_value::<CandidateConfig>(value)
        .with_context(|| format!("failed to validate product config {}", path.display()))?;
    Ok(true)
}

fn validate_workspace_file(path: &Path) -> Result<bool> {
    if !path.is_file() {
        return Ok(false);
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read product workspace {}", path.display()))?;
    let workspace: PersistedWorkspace = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse product workspace {}", path.display()))?;
    let workspace = migrate_workspace_for_validation(workspace).with_context(|| {
        format!(
            "failed to migrate product workspace {} for validation",
            path.display()
        )
    })?;
    workspace
        .validate()
        .with_context(|| format!("failed to validate product workspace {}", path.display()))?;
    Ok(true)
}

fn migrate_workspace_for_validation(workspace: PersistedWorkspace) -> Result<PersistedWorkspace> {
    match workspace.schema_version {
        2 => migrate_workspace_v2(workspace),
        3 => migrate_workspace_v3(workspace),
        4 => migrate_workspace_v4(workspace),
        5 => migrate_workspace_v5(workspace),
        6 => migrate_workspace_v6(workspace),
        WORKSPACE_SCHEMA_VERSION => Ok(workspace),
        schema_version => bail!(
            "workspace schema {schema_version} cannot migrate to schema {WORKSPACE_SCHEMA_VERSION}"
        ),
    }
}

fn validate_theme_directory(directory: &Path) -> Result<()> {
    if !directory.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let theme: ThemeSpec = serde_json::from_slice(&fs::read(&path)?)
            .with_context(|| format!("failed to parse preview theme {}", path.display()))?;
        theme
            .validate()
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("failed to validate preview theme {}", path.display()))?;
    }
    Ok(())
}

struct MigrationInstallGuard {
    backup_dir: PathBuf,
    installed: Vec<PathBuf>,
    replaced: Vec<(PathBuf, PathBuf)>,
    committed: bool,
}

impl MigrationInstallGuard {
    fn new(backup_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(backup_dir.join("replaced"))?;
        fs::create_dir_all(backup_dir.join("failed-new"))?;
        Ok(Self {
            backup_dir,
            installed: Vec::new(),
            replaced: Vec::new(),
            committed: false,
        })
    }

    fn install(&mut self, staged: &Path, target: &Path) -> Result<()> {
        if !staged.exists() {
            return Ok(());
        }
        if target.exists() {
            let preserved = self
                .backup_dir
                .join("replaced")
                .join(entry_file_name(target)?);
            fs::rename(target, &preserved).with_context(|| {
                format!("failed to preserve existing state {}", target.display())
            })?;
            self.replaced.push((target.to_path_buf(), preserved));
        }
        fs::rename(staged, target)
            .with_context(|| format!("failed to install migrated state {}", target.display()))?;
        self.installed.push(target.to_path_buf());
        Ok(())
    }

    fn commit(mut self) {
        self.committed = true;
    }
}

impl Drop for MigrationInstallGuard {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for installed in self.installed.iter().rev() {
            if installed.exists()
                && let Ok(name) = entry_file_name(installed)
            {
                let _ = fs::rename(installed, self.backup_dir.join("failed-new").join(name));
            }
        }
        for (target, preserved) in self.replaced.iter().rev() {
            if preserved.exists() {
                let _ = fs::rename(preserved, target);
            }
        }
    }
}

fn import_preview_state(
    paths: &CandidatePaths,
    preview: &Path,
    backup: Option<&Path>,
) -> Result<()> {
    let stage = paths
        .config_dir
        .join(format!(".migration-stage-{}", std::process::id()));
    fs::create_dir_all(&stage)?;
    for filename in ["config.json", "workspace.json"] {
        let source = preview.join(filename);
        if source.is_file() {
            fs::copy(&source, stage.join(filename))
                .with_context(|| format!("failed to stage preview state {}", source.display()))?;
        }
    }
    copy_flat_directory(&preview.join("themes"), &stage.join("themes"))?;
    validate_config_file(&stage.join("config.json"))?;
    validate_workspace_file(&stage.join("workspace.json"))?;
    validate_theme_directory(&stage.join("themes"))?;

    let backup_root = backup.map(Path::to_path_buf).unwrap_or_else(|| {
        paths
            .config_dir
            .join("migration-backups")
            .join("preview-import")
    });
    let backup = backup_root.join(format!(
        "install-attempt-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    ));
    let mut install = MigrationInstallGuard::new(backup)?;
    install.install(&stage.join("config.json"), &paths.config_file)?;
    install.install(&stage.join("workspace.json"), &paths.workspace_file)?;
    install.install(&stage.join("themes"), &paths.themes_dir)?;
    install.commit();
    Ok(())
}

fn entry_file_name(path: &Path) -> Result<&std::ffi::OsStr> {
    path.file_name()
        .ok_or_else(|| anyhow::anyhow!("path has no filename: {}", path.display()))
}

fn backup_legacy_state(paths: &CandidatePaths) -> Result<Option<PathBuf>> {
    if let Some(existing) = latest_legacy_backup(paths) {
        return Ok(Some(existing));
    }
    let legacy_files = [
        paths.legacy_config_file.as_deref(),
        paths.legacy_workspace_file.as_deref(),
    ];
    if !legacy_files.iter().flatten().any(|path| path.is_file()) && !paths.themes_dir.is_dir() {
        return Ok(None);
    }
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let backup = paths
        .config_dir
        .join("migration-backups")
        .join(format!("legacy-egui-{timestamp}"));
    fs::create_dir_all(&backup)?;
    let mut checksums = BTreeMap::new();
    for source in legacy_files.into_iter().flatten() {
        if source.is_file() {
            let name = entry_file_name(source)?;
            let target = backup.join(name);
            fs::copy(source, &target)?;
            checksums.insert(name.to_string_lossy().into_owned(), sha256_file(&target)?);
        }
    }
    if paths.themes_dir.is_dir() {
        let target = backup.join("themes-copy");
        copy_flat_directory(&paths.themes_dir, &target)?;
        for entry in fs::read_dir(&target)? {
            let path = entry?.path();
            if path.is_file() {
                checksums.insert(
                    format!("themes/{}", entry_file_name(&path)?.to_string_lossy()),
                    sha256_file(&path)?,
                );
            }
        }
    }
    atomic_json_write(&backup.join("checksums.json"), &checksums)?;
    atomic_json_write(
        &paths.config_dir.join("legacy-source.json"),
        &serde_json::json!({ "backup": backup }),
    )?;
    Ok(Some(backup))
}

fn copy_flat_directory(source: &Path, target: &Path) -> Result<()> {
    if !source.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let source_path = entry?.path();
        if source_path.is_file() {
            fs::copy(&source_path, target.join(entry_file_name(&source_path)?))?;
        }
    }
    Ok(())
}

fn latest_legacy_backup(paths: &CandidatePaths) -> Option<PathBuf> {
    let raw = fs::read(paths.config_dir.join("legacy-source.json")).ok()?;
    let value: Value = serde_json::from_slice(&raw).ok()?;
    value.get("backup")?.as_str().map(PathBuf::from)
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(fs::read(path)?);
    Ok(format!("{:x}", digest.finalize()))
}

fn write_migration_marker(paths: &CandidatePaths, source: ProductStateSource) -> Result<()> {
    atomic_json_write(
        &paths.config_dir.join(PRODUCT_STATE_MARKER),
        &ProductMigrationRecord {
            schema_version: 1,
            source,
            product_version: crate::product::VERSION.to_owned(),
            completed_at_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
        },
    )
}

fn archive_transaction(transaction: &Path, paths: &CandidatePaths) -> Result<()> {
    if transaction.is_file() {
        let receipt = paths.config_dir.join("migration-backups").join(format!(
            "completed-{}.json",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        ));
        if let Some(parent) = receipt.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(transaction, receipt)?;
    }
    Ok(())
}

fn shell_is_available(shell: &str) -> bool {
    let path = Path::new(shell);
    if path.components().count() > 1 {
        return path.is_file();
    }
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|directory| directory.join(path).is_file())
    })
}

fn load_workspace(
    paths: &CandidatePaths,
    restore_workspace: bool,
    warnings: &mut Vec<String>,
) -> Option<PersistedWorkspace> {
    if restore_workspace {
        match load_json::<PersistedWorkspace>(&paths.workspace_file, warnings) {
            Some(workspace) if workspace.schema_version < 2 => {
                warnings.push("Reset the pre-stabilization Iced Preview workspace at home.".into());
                archive_workspace_version(
                    &paths.workspace_file,
                    workspace.schema_version,
                    warnings,
                );
                None
            }
            Some(workspace) if workspace.schema_version == 2 => {
                match migrate_workspace_v2(workspace) {
                    Ok(workspace) => {
                        warnings
                            .push("Migrated the saved workspace to complete pane topology.".into());
                        match workspace.validate() {
                            Ok(()) => Some(workspace),
                            Err(error) => {
                                warnings.push(format!("invalid migrated workspace: {error}"));
                                backup_invalid(&paths.workspace_file, warnings);
                                None
                            }
                        }
                    }
                    Err(error) => {
                        warnings.push(format!("failed to migrate saved workspace: {error}"));
                        backup_invalid(&paths.workspace_file, warnings);
                        None
                    }
                }
            }
            Some(workspace) if workspace.schema_version == 3 => {
                match migrate_workspace_v3(workspace) {
                    Ok(workspace) => {
                        warnings.push("Migrated the saved workspace primary pane identity.".into());
                        match workspace.validate() {
                            Ok(()) => Some(workspace),
                            Err(error) => {
                                warnings.push(format!("invalid migrated workspace: {error}"));
                                backup_invalid(&paths.workspace_file, warnings);
                                None
                            }
                        }
                    }
                    Err(error) => {
                        warnings.push(format!("failed to migrate saved workspace: {error}"));
                        backup_invalid(&paths.workspace_file, warnings);
                        None
                    }
                }
            }
            Some(workspace) if workspace.schema_version == 4 => {
                match migrate_workspace_v4(workspace) {
                    Ok(workspace) => {
                        warnings.push("Migrated saved panes to optional active tabs.".into());
                        match workspace.validate() {
                            Ok(()) => Some(workspace),
                            Err(error) => {
                                warnings.push(format!("invalid migrated workspace: {error}"));
                                backup_invalid(&paths.workspace_file, warnings);
                                None
                            }
                        }
                    }
                    Err(error) => {
                        warnings.push(format!("failed to migrate saved workspace: {error}"));
                        backup_invalid(&paths.workspace_file, warnings);
                        None
                    }
                }
            }
            Some(workspace) if workspace.schema_version == 5 => {
                match migrate_workspace_v5(workspace) {
                    Ok(workspace) => match workspace.validate() {
                        Ok(()) => Some(workspace),
                        Err(error) => {
                            warnings.push(format!("invalid migrated workspace: {error}"));
                            backup_invalid(&paths.workspace_file, warnings);
                            None
                        }
                    },
                    Err(error) => {
                        warnings.push(format!("failed to migrate saved workspace: {error}"));
                        backup_invalid(&paths.workspace_file, warnings);
                        None
                    }
                }
            }
            Some(workspace) if workspace.schema_version == 6 => {
                match migrate_workspace_v6(workspace) {
                    Ok(workspace) => match workspace.validate() {
                        Ok(()) => Some(workspace),
                        Err(error) => {
                            warnings.push(format!("invalid migrated workspace: {error}"));
                            backup_invalid(&paths.workspace_file, warnings);
                            None
                        }
                    },
                    Err(error) => {
                        warnings.push(format!("failed to migrate saved workspace: {error}"));
                        backup_invalid(&paths.workspace_file, warnings);
                        None
                    }
                }
            }
            Some(workspace) => match workspace.validate() {
                Ok(()) => Some(workspace),
                Err(error) => {
                    warnings.push(format!("invalid saved workspace: {error}"));
                    backup_invalid(&paths.workspace_file, warnings);
                    None
                }
            },
            None => None,
        }
    } else {
        None
    }
}

fn migrate_workspace_v2(mut workspace: PersistedWorkspace) -> Result<PersistedWorkspace> {
    if workspace.schema_version != 2 {
        bail!(
            "workspace schema {} cannot use the version 2 migration",
            workspace.schema_version
        );
    }
    let mut next_workspace_tab_id = 1_u64;
    for project in &mut workspace.projects {
        project.workbench = Some(primary_workbench_from_legacy_tabs(
            &project.tabs,
            project.active_tab_id,
            &mut next_workspace_tab_id,
        )?);
    }
    workspace.schema_version = WORKSPACE_SCHEMA_VERSION;
    Ok(workspace)
}

fn migrate_workspace_v3(mut workspace: PersistedWorkspace) -> Result<PersistedWorkspace> {
    if workspace.schema_version != 3 {
        bail!(
            "workspace schema {} cannot use the version 3 migration",
            workspace.schema_version
        );
    }
    for project in &mut workspace.projects {
        let workbench = project.workbench.as_mut().ok_or_else(|| {
            anyhow::anyhow!("project {} has no persisted workbench", project.name)
        })?;
        workbench.primary_general_pane_id = WorkspacePaneId(1);
    }
    workspace.schema_version = WORKSPACE_SCHEMA_VERSION;
    Ok(workspace)
}

fn migrate_workspace_v4(mut workspace: PersistedWorkspace) -> Result<PersistedWorkspace> {
    if workspace.schema_version != 4 {
        bail!(
            "workspace schema {} cannot use the version 4 migration",
            workspace.schema_version
        );
    }
    workspace.schema_version = WORKSPACE_SCHEMA_VERSION;
    Ok(workspace)
}

fn migrate_workspace_v5(mut workspace: PersistedWorkspace) -> Result<PersistedWorkspace> {
    if workspace.schema_version != 5 {
        bail!(
            "workspace schema {} cannot use the version 5 migration",
            workspace.schema_version
        );
    }
    workspace.schema_version = WORKSPACE_SCHEMA_VERSION;
    Ok(workspace)
}

fn migrate_workspace_v6(mut workspace: PersistedWorkspace) -> Result<PersistedWorkspace> {
    if workspace.schema_version != 6 {
        bail!(
            "workspace schema {} cannot use the version 6 migration",
            workspace.schema_version
        );
    }
    workspace.schema_version = WORKSPACE_SCHEMA_VERSION;
    Ok(workspace)
}

fn primary_workbench_from_legacy_tabs(
    terminal_tabs: &[PersistedTerminalTab],
    active_terminal_tab_id: TabId,
    next_workspace_tab_id: &mut u64,
) -> Result<PersistedProjectWorkbench> {
    let pane_id = WorkspacePaneId(1);
    let mut tabs = Vec::new();
    let mut active_workspace_tab_id = None;
    for terminal in terminal_tabs {
        let workspace_tab_id = WorkspaceTabId(*next_workspace_tab_id);
        *next_workspace_tab_id = next_workspace_tab_id.saturating_add(1);
        if terminal.id == active_terminal_tab_id {
            active_workspace_tab_id = Some(workspace_tab_id);
        }
        tabs.push(PersistedWorkspaceTabEntry {
            id: workspace_tab_id,
            content: PersistedWorkspaceTab::Terminal(terminal.clone()),
        });
    }
    if tabs.is_empty() {
        bail!("legacy project contains no terminal tabs");
    }
    let active_tab_id = active_workspace_tab_id.unwrap_or(tabs[0].id);
    Ok(PersistedProjectWorkbench {
        primary_general_pane_id: pane_id,
        general_layout: PersistedLayoutNode::Leaf(pane_id),
        active_pane_id: pane_id,
        panes: vec![PersistedGeneralPane {
            id: pane_id,
            active_tab_id: Some(active_tab_id),
            tabs,
        }],
    })
}

pub fn save_config(paths: &CandidatePaths, config: &CandidateConfig) -> Result<()> {
    if paths.persistence_blocked {
        bail!("product-state migration must be resolved before settings can be saved");
    }
    atomic_json_write(&paths.config_file, config)
}

pub fn save_theme_spec(directory: &Path, theme: &ThemeSpec) -> Result<PathBuf> {
    anyhow::ensure!(
        !ultra_terminal_theme::is_ultra_theme(&theme.name),
        "Official Ultra themes cannot be saved as standalone JSON."
    );
    theme.validate().map_err(anyhow::Error::msg)?;
    fs::create_dir_all(directory)?;
    let filename = theme
        .name
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, ' ' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    let path = directory.join(format!("{filename}.json"));
    atomic_json_write(&path, &theme.normalized())?;
    Ok(path)
}

pub fn export_theme_spec(path: &Path, theme: &ThemeSpec) -> Result<()> {
    anyhow::ensure!(
        !ultra_terminal_theme::is_ultra_theme(&theme.name),
        "Official Ultra themes cannot be saved as standalone JSON."
    );
    theme.validate().map_err(anyhow::Error::msg)?;
    atomic_json_write(path, &theme.normalized())
}

pub fn save_workspace(paths: &CandidatePaths, workspace: &PersistedWorkspace) -> Result<()> {
    if paths.persistence_blocked {
        bail!("product-state migration must be resolved before workspace state can be saved");
    }
    workspace.validate()?;
    atomic_json_write(&paths.workspace_file, workspace)
}

fn atomic_json_write(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("json.tmp");
    let contents = serde_json::to_vec_pretty(value)?;
    let mut file = fs::File::create(&temporary)
        .with_context(|| format!("failed to create {}", temporary.display()))?;
    file.write_all(&contents)?;
    file.sync_all()?;
    fs::rename(&temporary, path).with_context(|| format!("failed to replace {}", path.display()))
}

fn load_json<T: for<'de> Deserialize<'de>>(path: &Path, warnings: &mut Vec<String>) -> Option<T> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            warnings.push(format!("failed to read {}: {error}", path.display()));
            return None;
        }
    };
    match serde_json::from_str(&raw) {
        Ok(value) => Some(value),
        Err(error) => {
            warnings.push(format!("failed to parse {}: {error}", path.display()));
            backup_invalid(path, warnings);
            None
        }
    }
}

fn backup_invalid(path: &Path, warnings: &mut Vec<String>) {
    if !path.exists() {
        return;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let backup = path.with_extension(format!("invalid-{stamp}.json"));
    if let Err(error) = fs::rename(path, &backup) {
        warnings.push(format!(
            "failed to preserve invalid state {}: {error}",
            path.display()
        ));
    }
}

fn archive_workspace_version(path: &Path, version: u32, warnings: &mut Vec<String>) {
    if !path.exists() {
        return;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let backup = path.with_file_name(format!("workspace.v{version}-{stamp}.json"));
    if let Err(error) = fs::rename(path, &backup) {
        warnings.push(format!(
            "failed to archive workspace {}: {error}",
            path.display()
        ));
    }
}

pub fn home_directory() -> PathBuf {
    UserDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn default_project_directory(config: &CandidateConfig) -> (PathBuf, Option<String>) {
    if config.default_directory.is_dir() {
        return (config.default_directory.clone(), None);
    }
    let home = home_directory();
    (
        home,
        Some(format!(
            "Default directory {} is unavailable; opened the home directory instead.",
            config.default_directory.display()
        )),
    )
}

#[derive(Clone, Debug, Default)]
pub struct LegacyImport {
    pub config: CandidateConfig,
    pub workspace: Option<PersistedWorkspace>,
    pub warnings: Vec<String>,
}

pub fn read_legacy(paths: &CandidatePaths) -> LegacyImport {
    let mut import = LegacyImport {
        config: CandidateConfig::default(),
        ..LegacyImport::default()
    };
    if let Some(path) = paths.legacy_config_file.as_ref()
        && let Ok(raw) = fs::read_to_string(path)
        && let Ok(value) = serde_json::from_str::<Value>(&raw)
    {
        if let Some(shell) = value.get("shell").and_then(Value::as_str) {
            import.config.shell = shell.to_owned();
        }
        if let Some(theme) = value.get("theme").and_then(Value::as_str) {
            import.config.theme = theme.to_owned();
        }
        if let Some(font) = value.get("font_family").and_then(Value::as_str) {
            import.config.font_family = font.to_owned();
        }
        if let Some(size) = value.get("font_size").and_then(Value::as_f64) {
            import.config.font_size = size as f32;
        }
        if let Some(scrollback) = value.get("scrollback").and_then(Value::as_u64) {
            import.config.scrollback = scrollback as usize;
        }
    }
    let Some(path) = paths.legacy_workspace_file.as_ref() else {
        return import;
    };
    match fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|value| import_legacy_workspace(&value, &mut import.warnings))
    {
        Some(workspace) => import.workspace = Some(workspace),
        None => import
            .warnings
            .push("Existing workspace could not be imported; starting clean.".into()),
    }
    import
}

fn import_legacy_workspace(
    value: &Value,
    warnings: &mut Vec<String>,
) -> Option<PersistedWorkspace> {
    let projects = value.get("projects")?.as_array()?;
    let mut imported = Vec::new();
    let mut next_tab_id = 1_u64;
    let mut next_workspace_tab_id = 1_u64;
    for (project_index, project) in projects.iter().enumerate() {
        let root = project
            .get("root_dir")
            .and_then(Value::as_str)
            .map(PathBuf::from)?;
        if !root.is_dir() {
            warnings.push(format!("Skipped unavailable project {}", root.display()));
            continue;
        }
        let id = project
            .get("id")
            .and_then(Value::as_u64)
            .unwrap_or(project_index as u64 + 1);
        let name = project
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("project")
            .to_owned();
        let mut tabs = Vec::new();
        if let Some(legacy_tabs) = project.get("tabs").and_then(Value::as_array) {
            for tab in legacy_tabs {
                let working_directory = tab
                    .get("panes")
                    .and_then(Value::as_array)
                    .and_then(|panes| panes.first())
                    .and_then(|pane| pane.get("working_directory"))
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
                    .filter(|path| path.is_dir())
                    .unwrap_or_else(|| root.clone());
                let title = tab
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("shell")
                    .to_owned();
                tabs.push(PersistedTerminalTab {
                    id: next_tab_id,
                    title,
                    working_directory,
                });
                next_tab_id += 1;
            }
        }
        if tabs.is_empty() {
            tabs.push(PersistedTerminalTab {
                id: next_tab_id,
                title: "shell".into(),
                working_directory: root.clone(),
            });
            next_tab_id += 1;
        }
        let active_index = project
            .get("active_tab")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let active_tab_id = tabs
            .get(active_index)
            .or_else(|| tabs.first())
            .map(|tab| tab.id)
            .unwrap_or(0);
        let workbench =
            primary_workbench_from_legacy_tabs(&tabs, active_tab_id, &mut next_workspace_tab_id)
                .ok()?;
        imported.push(PersistedProject {
            terminal_workspace: false,
            id,
            name,
            root: root.clone(),
            git_root: project
                .get("git_root")
                .and_then(Value::as_str)
                .map(PathBuf::from),
            active_tab_id,
            inspector_mode: project
                .get("inspector")
                .and_then(|inspector| inspector.get("active_tab"))
                .and_then(Value::as_str)
                .map(|tab| match tab.to_ascii_lowercase().as_str() {
                    "git" => InspectorMode::Git,
                    "preview" => InspectorMode::Preview,
                    _ => InspectorMode::Files,
                })
                .unwrap_or(InspectorMode::Files),
            inspector_intent: None,
            preferred_inspector_fraction: default_inspector_fraction(),
            inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
            inspector_context: PersistedInspectorContext::default(),
            files: PersistedFiles::default(),
            git: PersistedGit::default(),
            agent_sessions: PersistedAgentSessionsPresentation::default(),
            inspector_previews: PersistedInspectorPreviews::default(),
            workbench: Some(workbench),
            tabs,
        });
    }
    if imported.is_empty() {
        return None;
    }
    let active_index = value
        .get("active_project")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let active_project_id = imported
        .get(active_index)
        .or_else(|| imported.first())
        .map(|project| project.id)?;
    Some(PersistedWorkspace {
        schema_version: WORKSPACE_SCHEMA_VERSION,
        active_project_id,
        inspector_visible: true,
        projects: imported,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn protected_palettes_never_write_json() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("export.json");
        for theme in ultra_terminal_theme::builtin_themes() {
            let locked = ultra_terminal_theme::is_ultra_theme(&theme.name);
            assert_eq!(export_theme_spec(&file, &theme).is_err(), locked);
            assert_eq!(save_theme_spec(dir.path(), &theme).is_err(), locked);
        }
        let mut custom = ultra_terminal_theme::builtin_themes().pop().unwrap();
        custom.name = "Custom".into();
        export_theme_spec(&file, &custom).unwrap();
        let before = std::fs::read(&file).unwrap();
        for name in ["Ultra Dusk", "Ultra Vivid", "Ultra Broadcast"] {
            custom.name = name.into();
            assert!(export_theme_spec(&file, &custom).is_err());
            assert_eq!(std::fs::read(&file).unwrap(), before);
        }
    }

    use super::*;

    #[test]
    fn plaintext_recovery_requires_explicit_opt_in() {
        assert!(!CandidateConfig::default().crash_recovery);
        for json in [
            r#"{}"#,
            r#"{"crash_recovery":true}"#,
            r#"{"crash_recovery":false}"#,
        ] {
            let config: CandidateConfig = serde_json::from_str(json).unwrap();
            assert!(!config.crash_recovery);
        }
        let config = CandidateConfig {
            crash_recovery: true,
            ..CandidateConfig::default()
        };
        let saved = serde_json::to_vec(&config).unwrap();
        let restored: CandidateConfig = serde_json::from_slice(&saved).unwrap();
        assert!(restored.crash_recovery);
    }

    fn migration_workspace(root: &Path) -> PersistedWorkspace {
        let terminal = PersistedTerminalTab {
            id: 2,
            title: "migrated shell".into(),
            working_directory: root.to_path_buf(),
        };
        let workbench =
            primary_workbench_from_legacy_tabs(std::slice::from_ref(&terminal), 2, &mut 1).unwrap();
        PersistedWorkspace {
            schema_version: WORKSPACE_SCHEMA_VERSION,
            active_project_id: 1,
            inspector_visible: true,
            projects: vec![PersistedProject {
                terminal_workspace: false,
                id: 1,
                name: "Migrated Project".into(),
                root: root.to_path_buf(),
                git_root: None,
                active_tab_id: 2,
                inspector_mode: InspectorMode::Files,
                inspector_intent: Some(InspectorIntent::Open),
                preferred_inspector_fraction: default_inspector_fraction(),
                inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
                inspector_context: PersistedInspectorContext::default(),
                files: PersistedFiles::default(),
                git: PersistedGit::default(),
                agent_sessions: PersistedAgentSessionsPresentation::default(),
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: Some(workbench),
                tabs: vec![terminal],
            }],
        }
    }

    #[test]
    fn standalone_identity_is_optional_for_old_workspaces_and_unique() {
        let mut state = migration_workspace(Path::new("/tmp"));
        let mut json = serde_json::to_value(&state).unwrap();
        json["projects"][0]
            .as_object_mut()
            .unwrap()
            .remove("terminal_workspace");
        let old: PersistedWorkspace = serde_json::from_value(json).unwrap();
        assert!(!old.projects[0].terminal_workspace);
        state.projects[0].terminal_workspace = true;
        state.validate().unwrap();
        state.projects.push(state.projects[0].clone());
        assert!(
            state
                .validate()
                .unwrap_err()
                .to_string()
                .contains("duplicate Terminal")
        );
    }

    fn migration_paths(stable: &Path, preview: Option<&Path>) -> CandidatePaths {
        CandidatePaths::with_migration_sources(
            stable.to_path_buf(),
            preview.map(Path::to_path_buf),
            Some(stable.to_path_buf()),
        )
    }

    #[test]
    fn preview_state_import_is_complete_source_preserving_and_idempotent() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("stable");
        let preview = root.path().join("preview");
        fs::create_dir_all(&stable).unwrap();
        fs::create_dir_all(&preview).unwrap();
        fs::write(stable.join("config.json"), r#"{"theme":"Legacy"}"#).unwrap();
        fs::write(stable.join("session.json"), r#"{"projects":[]}"#).unwrap();
        let preview_config = CandidateConfig {
            theme: "Catppuccin Latte".into(),
            command_palette_visible_rows: 7,
            ..CandidateConfig::default()
        };
        atomic_json_write(&preview.join("config.json"), &preview_config).unwrap();
        let workspace = migration_workspace(root.path());
        atomic_json_write(&preview.join("workspace.json"), &workspace).unwrap();
        let preview_config_before = fs::read(preview.join("config.json")).unwrap();
        let preview_workspace_before = fs::read(preview.join("workspace.json")).unwrap();

        let paths = migration_paths(&stable, Some(&preview));
        assert_eq!(
            prepare_product_state(&paths).unwrap(),
            ProductMigrationOutcome::ImportedPreview
        );
        assert_eq!(
            serde_json::from_slice::<CandidateConfig>(&fs::read(&paths.config_file).unwrap())
                .unwrap(),
            preview_config
        );
        assert_eq!(
            serde_json::from_slice::<PersistedWorkspace>(&fs::read(&paths.workspace_file).unwrap())
                .unwrap(),
            workspace
        );
        assert_eq!(
            fs::read(preview.join("config.json")).unwrap(),
            preview_config_before
        );
        assert_eq!(
            fs::read(preview.join("workspace.json")).unwrap(),
            preview_workspace_before
        );
        let backup = latest_legacy_backup(&paths).unwrap();
        assert!(backup.join("config.json").is_file());
        assert!(backup.join("session.json").is_file());
        assert!(backup.join("checksums.json").is_file());
        assert_eq!(
            prepare_product_state(&paths).unwrap(),
            ProductMigrationOutcome::ExistingStable
        );
    }

    #[test]
    fn existing_stable_iced_state_wins_over_preview() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("stable");
        let preview = root.path().join("preview");
        fs::create_dir_all(&stable).unwrap();
        fs::create_dir_all(&preview).unwrap();
        let stable_config = CandidateConfig {
            theme: "Catppuccin Frappe".into(),
            ..CandidateConfig::default()
        };
        let preview_config = CandidateConfig {
            theme: "Catppuccin Latte".into(),
            ..CandidateConfig::default()
        };
        atomic_json_write(&stable.join("config.json"), &stable_config).unwrap();
        atomic_json_write(&preview.join("config.json"), &preview_config).unwrap();
        let paths = migration_paths(&stable, Some(&preview));

        assert_eq!(
            prepare_product_state(&paths).unwrap(),
            ProductMigrationOutcome::ExistingStable
        );
        let loaded: CandidateConfig =
            serde_json::from_slice(&fs::read(paths.config_file).unwrap()).unwrap();
        assert_eq!(loaded.theme, stable_config.theme);
    }

    #[test]
    fn existing_schema_four_workspace_reaches_the_normal_startup_migrator() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("stable");
        let preview = root.path().join("preview");
        fs::create_dir_all(&stable).unwrap();
        fs::create_dir_all(&preview).unwrap();

        atomic_json_write(&stable.join("config.json"), &CandidateConfig::default()).unwrap();
        let mut stable_workspace = migration_workspace(root.path());
        stable_workspace.schema_version = 4;
        atomic_json_write(&stable.join("workspace.json"), &stable_workspace).unwrap();

        let preview_config = CandidateConfig {
            theme: "Catppuccin Latte".into(),
            ..CandidateConfig::default()
        };
        atomic_json_write(&preview.join("config.json"), &preview_config).unwrap();

        let paths = migration_paths(&stable, Some(&preview));
        let startup = load_startup_from(paths.clone());

        assert!(!startup.paths.persistence_blocked);
        assert!(startup.migration_failure.is_none());
        assert_eq!(
            startup.migration_outcome,
            ProductMigrationOutcome::ExistingStable
        );
        let migrated = startup.workspace.unwrap();
        assert_eq!(migrated.schema_version, WORKSPACE_SCHEMA_VERSION);
        assert_eq!(startup.config.theme, CandidateConfig::default().theme);

        let persisted_before_save: PersistedWorkspace =
            serde_json::from_slice(&fs::read(&paths.workspace_file).unwrap()).unwrap();
        assert_eq!(persisted_before_save.schema_version, 4);

        save_workspace(&paths, &migrated).unwrap();
        let persisted_after_save: PersistedWorkspace =
            serde_json::from_slice(&fs::read(&paths.workspace_file).unwrap()).unwrap();
        assert_eq!(
            persisted_after_save.schema_version,
            WORKSPACE_SCHEMA_VERSION
        );
    }

    #[test]
    fn explicit_config_root_disables_ambient_migration_sources() {
        let root = tempfile::tempdir().unwrap();
        let paths = CandidatePaths::for_config_dir(root.path().join("exact-root"));
        assert!(paths.preview_config_dir.is_none());
        assert!(paths.legacy_config_file.is_none());
        assert!(paths.legacy_workspace_file.is_none());
        assert_eq!(
            prepare_product_state(&paths).unwrap(),
            ProductMigrationOutcome::Defaults
        );
    }

    #[test]
    fn corrupt_preview_blocks_persistence_without_touching_source() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("stable");
        let preview = root.path().join("preview");
        fs::create_dir_all(&preview).unwrap();
        fs::write(preview.join("config.json"), "not-json").unwrap();
        let paths = migration_paths(&stable, Some(&preview));
        let startup = load_startup_from(paths);
        assert!(startup.paths.persistence_blocked);
        assert!(startup.migration_failure.is_some());
        assert_eq!(
            fs::read_to_string(preview.join("config.json")).unwrap(),
            "not-json"
        );
        assert!(!stable.join("config.json").exists());
    }

    #[test]
    fn live_migration_lock_is_reported_without_mutation() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("stable");
        let preview = root.path().join("preview");
        fs::create_dir_all(&stable).unwrap();
        fs::create_dir_all(&preview).unwrap();
        atomic_json_write(&preview.join("config.json"), &CandidateConfig::default()).unwrap();
        fs::write(
            stable.join(PRODUCT_STATE_LOCK),
            format!("pid={}\n", std::process::id()),
        )
        .unwrap();
        let paths = migration_paths(&stable, Some(&preview));
        let error = prepare_product_state(&paths).unwrap_err();
        assert!(
            error
                .message
                .contains("another Ultra Terminal state migration")
        );
        assert!(!stable.join("config.json").exists());
    }

    #[test]
    fn confirmed_start_fresh_preserves_failed_state_and_suppresses_reimport() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("stable");
        let preview = root.path().join("preview");
        fs::create_dir_all(&stable).unwrap();
        fs::create_dir_all(&preview).unwrap();
        fs::write(stable.join("config.json"), "corrupt-stable").unwrap();
        fs::write(preview.join("config.json"), "corrupt-preview").unwrap();
        let paths = migration_paths(&stable, Some(&preview));
        assert!(prepare_product_state(&paths).is_err());

        start_fresh_product_state(&paths).unwrap();
        assert_eq!(
            prepare_product_state(&paths).unwrap(),
            ProductMigrationOutcome::Defaults
        );
        assert_eq!(
            fs::read_to_string(preview.join("config.json")).unwrap(),
            "corrupt-preview"
        );
        assert!(
            fs::read_dir(stable.join("migration-backups"))
                .unwrap()
                .flatten()
                .any(|entry| entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("start-fresh-"))
        );
    }

    #[test]
    fn candidate_config_defaults_missing_fields() {
        let config: CandidateConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.theme, DEFAULT_THEME_NAME);
        assert_eq!(
            config.theme,
            if cfg!(feature = "ultra-themes") {
                "Ultra Dusk"
            } else {
                "Catppuccin Mocha"
            }
        );
        assert_eq!(config.schema_version, CONFIG_SCHEMA_VERSION);
        assert!(!config.default_directory.as_os_str().is_empty());
        assert!(config.wrap_long_lines);
        assert_eq!(
            config.project_rail_auto_hide_delay_ms,
            Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS
        );
        assert_eq!(
            config.inspector_utility_auto_hide_delay_ms,
            Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS
        );
        assert_eq!(
            config.inspector_utility_auto_hide_width_px,
            Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT
        );
        assert_eq!(
            config.command_palette_visible_rows,
            Metrics::COMMAND_PALETTE_VISIBLE_ROWS_DEFAULT
        );
        assert_eq!(
            config.project_rail_width_px,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT
        );
        assert_eq!(config.window, PersistedWindowState::default());
        assert!(!config.new_project_inspector_open);
        assert!(!config.collapse_empty_pane_after_tab_move);
        assert!(config.shortcut_overrides.is_empty());
    }

    #[test]
    fn schema_two_config_deserializes_with_schema_four_additive_defaults() {
        let config: CandidateConfig =
            serde_json::from_str(r#"{"schema_version":2,"theme":"Catppuccin Frappe"}"#).unwrap();
        assert_eq!(config.schema_version, 2);
        assert!(config.shortcut_overrides.is_empty());
        assert!(!config.new_project_inspector_open);
        assert!(!config.collapse_empty_pane_after_tab_move);
        assert_eq!(
            config.inspector_utility_auto_hide_delay_ms,
            Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS
        );
        assert_eq!(
            config.inspector_utility_auto_hide_width_px,
            Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT
        );
        assert_eq!(
            config.command_palette_visible_rows,
            Metrics::COMMAND_PALETTE_VISIBLE_ROWS_DEFAULT
        );
    }

    #[test]
    fn schema_three_config_defaults_to_preserving_empty_panes_after_moves() {
        let config: CandidateConfig =
            serde_json::from_str(r#"{"schema_version":3,"theme":"Catppuccin Frappe"}"#).unwrap();
        assert_eq!(config.schema_version, 3);
        assert!(!config.collapse_empty_pane_after_tab_move);
    }

    #[test]
    fn schema_three_shortcut_overrides_round_trip_bound_unbound_and_conflicts() {
        let root = tempfile::tempdir().unwrap();
        let paths = CandidatePaths {
            config_dir: root.path().to_path_buf(),
            config_file: root.path().join("config.json"),
            workspace_file: root.path().join("workspace.json"),
            themes_dir: root.path().join("themes"),
            preview_config_dir: None,
            legacy_config_file: None,
            legacy_workspace_file: None,
            persistence_blocked: false,
        };
        let mut config = CandidateConfig::default();
        config.new_project_inspector_open = true;
        config.inspector_utility_auto_hide_delay_ms = 700;
        config.inspector_utility_auto_hide_width_px = 640.0;
        config.command_palette_visible_rows = 7;
        config.collapse_empty_pane_after_tab_move = true;
        let shared = ShortcutChordConfig {
            key: "d".into(),
            modifiers: ShortcutModifiersConfig {
                control: true,
                ..ShortcutModifiersConfig::default()
            },
        };
        config.shortcut_overrides.insert(
            "pane.split.right".into(),
            ShortcutOverride {
                binding: Some(shared.clone()),
            },
        );
        config.shortcut_overrides.insert(
            "pane.split.down".into(),
            ShortcutOverride {
                binding: Some(shared),
            },
        );
        config.shortcut_overrides.insert(
            "files.quick-open".into(),
            ShortcutOverride { binding: None },
        );

        save_config(&paths, &config).unwrap();
        let loaded: CandidateConfig =
            serde_json::from_slice(&fs::read(&paths.config_file).unwrap()).unwrap();
        assert_eq!(loaded, config);
        assert_eq!(loaded.shortcut_overrides.len(), 3);
        assert!(loaded.new_project_inspector_open);
        assert_eq!(loaded.inspector_utility_auto_hide_delay_ms, 700);
        assert_eq!(loaded.inspector_utility_auto_hide_width_px, 640.0);
        assert_eq!(loaded.command_palette_visible_rows, 7);
        assert!(loaded.collapse_empty_pane_after_tab_move);
    }

    #[test]
    fn custom_theme_storage_is_normalized_and_builtin_shadowing_is_rejected_on_load() {
        let root = tempfile::tempdir().unwrap();
        let mut custom = ultra_terminal_theme::builtin_themes().remove(0);
        custom.name = "Fixture / Twilight".into();
        let path = save_theme_spec(root.path(), &custom).unwrap();
        assert_eq!(path.file_name().unwrap(), "Fixture _ Twilight.json");
        let stored = ultra_terminal_theme::ThemeLibrary::read_file(&path).unwrap();
        assert_eq!(stored.name, custom.name);
        assert_eq!(
            stored.schema_version,
            ultra_terminal_theme::THEME_SCHEMA_VERSION
        );
        assert!(stored.workbench.is_some());
        assert!(stored.editor.is_some());
        assert!(stored.chrome.is_some());
        assert!(stored.controls.is_some());
        assert!(stored.state.is_some());
        assert!(stored.diagnostics.is_some());
        assert!(stored.vcs.is_some());
        assert!(stored.agent.is_some());

        let mut shadow = custom.clone();
        shadow.name = "Catppuccin Frappe".into();
        save_theme_spec(root.path(), &shadow).unwrap();
        let (library, warnings) = ultra_terminal_theme::ThemeLibrary::load(root.path());
        assert_eq!(
            library.resolve("Catppuccin Frappe").unwrap().background,
            ultra_terminal_theme::ThemeLibrary::builtins()
                .resolve("Catppuccin Frappe")
                .unwrap()
                .background
        );
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("cannot shadow"))
        );
    }

    #[test]
    fn persisted_window_state_validates_bounds_without_rejecting_negative_positions() {
        let state = PersistedWindowState {
            normal_size: LogicalSize {
                width: 800.0,
                height: f32::NAN,
            },
            normal_position: Some(LogicalPoint {
                x: -1920.0,
                y: -80.0,
            }),
            maximized: true,
            fullscreen: false,
        }
        .validated();
        assert_eq!(state.normal_size.width, NORMAL_WINDOW_WIDTH_MIN);
        assert_eq!(state.normal_size.height, NORMAL_WINDOW_HEIGHT_DEFAULT);
        assert_eq!(
            state.normal_position,
            Some(LogicalPoint {
                x: -1920.0,
                y: -80.0
            })
        );
        assert!(state.maximized);
    }

    #[test]
    fn persisted_window_state_round_trips_additively() {
        let config = CandidateConfig {
            window: PersistedWindowState {
                normal_size: LogicalSize {
                    width: 1728.0,
                    height: 1080.0,
                },
                normal_position: Some(LogicalPoint { x: 48.0, y: 72.0 }),
                maximized: false,
                fullscreen: true,
            },
            ..CandidateConfig::default()
        };
        let encoded = serde_json::to_string(&config).unwrap();
        let decoded: CandidateConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.window, config.window);
    }

    #[test]
    fn terminal_mouse_bypass_defaults_and_round_trips_additively() {
        let legacy: CandidateConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(
            legacy.terminal_mouse_bypass_modifier,
            TerminalMouseBypassModifier::Shift
        );

        let configured = CandidateConfig {
            terminal_mouse_bypass_modifier: TerminalMouseBypassModifier::Alt,
            ..CandidateConfig::default()
        };
        let encoded = serde_json::to_string(&configured).unwrap();
        let decoded: CandidateConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(
            decoded.terminal_mouse_bypass_modifier,
            TerminalMouseBypassModifier::Alt
        );
    }

    #[test]
    fn terminal_scroll_direction_defaults_and_round_trips_additively() {
        let legacy: CandidateConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(
            legacy.terminal_scroll_direction,
            TerminalScrollDirection::Natural
        );
        let configured = CandidateConfig {
            terminal_scroll_direction: TerminalScrollDirection::Inverted,
            ..CandidateConfig::default()
        };
        let encoded = serde_json::to_string(&configured).unwrap();
        let decoded: CandidateConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(
            decoded.terminal_scroll_direction,
            TerminalScrollDirection::Inverted
        );
    }

    #[test]
    fn legacy_project_rail_intent_names_migrate_to_pin_semantics() {
        let pinned: ProjectRailIntent = serde_json::from_str("\"Auto\"").unwrap();
        let unpinned: ProjectRailIntent = serde_json::from_str("\"Hidden\"").unwrap();
        assert_eq!(pinned, ProjectRailIntent::Pinned);
        assert_eq!(unpinned, ProjectRailIntent::Unpinned);
        assert_eq!(
            serde_json::to_string(&ProjectRailIntent::Pinned).unwrap(),
            "\"Pinned\""
        );
    }

    #[test]
    fn legacy_pinned_inspector_utility_migrates_to_follow_inspector() {
        let intent: InspectorUtilityIntent = serde_json::from_str("\"Pinned\"").unwrap();
        assert_eq!(intent, InspectorUtilityIntent::FollowInspector);
        assert_eq!(
            serde_json::to_string(&InspectorUtilityIntent::FollowInspector).unwrap(),
            "\"FollowInspector\""
        );
    }

    #[test]
    fn shell_availability_accepts_files_and_rejects_missing_absolute_paths() {
        let root = tempfile::tempdir().unwrap();
        let available = root.path().join("fixture-shell");
        fs::write(&available, "#!/bin/sh\n").unwrap();

        assert!(shell_is_available(available.to_str().unwrap()));
        assert!(!shell_is_available(
            root.path().join("missing-shell").to_str().unwrap()
        ));
    }

    #[test]
    fn default_project_directory_prefers_config_and_falls_back_home() {
        let root = tempfile::tempdir().unwrap();
        let configured = CandidateConfig {
            default_directory: root.path().to_path_buf(),
            ..CandidateConfig::default()
        };
        assert_eq!(
            default_project_directory(&configured),
            (root.path().to_path_buf(), None)
        );

        let missing = CandidateConfig {
            default_directory: root.path().join("missing"),
            ..CandidateConfig::default()
        };
        let (fallback, warning) = default_project_directory(&missing);
        assert_eq!(fallback, home_directory());
        assert!(warning.is_some());
    }

    #[test]
    fn pre_stabilization_workspace_is_archived_and_reset() {
        let root = tempfile::tempdir().unwrap();
        let paths = CandidatePaths {
            config_dir: root.path().to_path_buf(),
            config_file: root.path().join("config.json"),
            workspace_file: root.path().join("workspace.json"),
            themes_dir: root.path().join("themes"),
            preview_config_dir: None,
            legacy_config_file: None,
            legacy_workspace_file: None,
            persistence_blocked: false,
        };
        let workspace = PersistedWorkspace {
            schema_version: 1,
            active_project_id: 1,
            inspector_visible: true,
            projects: vec![PersistedProject {
                terminal_workspace: false,
                id: 1,
                name: "project".into(),
                root: "/".into(),
                git_root: None,
                active_tab_id: 1,
                inspector_mode: InspectorMode::Files,
                inspector_intent: None,
                preferred_inspector_fraction: default_inspector_fraction(),
                inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
                inspector_context: PersistedInspectorContext::default(),
                files: PersistedFiles::default(),
                git: PersistedGit::default(),
                agent_sessions: PersistedAgentSessionsPresentation::default(),
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: None,
                tabs: vec![PersistedTerminalTab {
                    id: 1,
                    title: "shell".into(),
                    working_directory: "/".into(),
                }],
            }],
        };
        atomic_json_write(&paths.workspace_file, &workspace).unwrap();

        let mut warnings = Vec::new();
        assert!(load_workspace(&paths, true, &mut warnings).is_none());
        assert!(!paths.workspace_file.exists());
        assert!(warnings.iter().any(|warning| warning.contains("home")));
        assert!(fs::read_dir(root.path()).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("workspace.v1-")
        }));
    }

    #[test]
    fn workspace_round_trips() {
        let root = tempfile::tempdir().unwrap();
        let paths = CandidatePaths {
            config_dir: root.path().to_path_buf(),
            config_file: root.path().join("config.json"),
            workspace_file: root.path().join("workspace.json"),
            themes_dir: root.path().join("themes"),
            preview_config_dir: None,
            legacy_config_file: None,
            legacy_workspace_file: None,
            persistence_blocked: false,
        };
        let terminal = PersistedTerminalTab {
            id: 2,
            title: "shell".into(),
            working_directory: root.path().into(),
        };
        let workbench =
            primary_workbench_from_legacy_tabs(std::slice::from_ref(&terminal), 2, &mut 1).unwrap();
        let workspace = PersistedWorkspace {
            schema_version: WORKSPACE_SCHEMA_VERSION,
            active_project_id: 1,
            inspector_visible: true,
            projects: vec![PersistedProject {
                terminal_workspace: false,
                id: 1,
                name: "test".into(),
                root: root.path().into(),
                git_root: None,
                active_tab_id: 2,
                inspector_mode: InspectorMode::Files,
                inspector_intent: Some(InspectorIntent::Open),
                preferred_inspector_fraction: default_inspector_fraction(),
                inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
                inspector_context: PersistedInspectorContext::default(),
                files: PersistedFiles::default(),
                git: PersistedGit {
                    selected_path: Some(PathBuf::from("src/main.rs")),
                    selected_source: Some(DiffSource::Staged),
                    expanded_paths: vec![PathBuf::from("src/main.rs")],
                    expansion_initialized: true,
                    commit_message: "Persist this draft".into(),
                    commit_body: "Preserve the complete commit body.".into(),
                    branch_input: "feature/iced-git".into(),
                    recent_branches: vec!["feature/recent".into()],
                    diff_states: vec![PersistedDiffState {
                        path: PathBuf::from("src/main.rs"),
                        source: DiffSource::Staged,
                        wrap: false,
                    }],
                },
                agent_sessions: PersistedAgentSessionsPresentation {
                    query: "routing".into(),
                    selected_session: Some(AgentSessionKey {
                        provider: AgentProviderId::new("mock"),
                        native_id: "session-7".into(),
                    }),
                    expanded_providers: vec![AgentProviderId::new("mock")],
                },
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: Some(workbench),
                tabs: vec![terminal],
            }],
        };
        save_workspace(&paths, &workspace).unwrap();
        let loaded: PersistedWorkspace =
            serde_json::from_str(&fs::read_to_string(paths.workspace_file).unwrap()).unwrap();
        assert_eq!(workspace, loaded);
    }

    #[test]
    fn version_two_workspace_migrates_into_one_primary_general_pane() {
        let terminal = PersistedTerminalTab {
            id: 9,
            title: "shell".into(),
            working_directory: "/tmp".into(),
        };
        let workspace = PersistedWorkspace {
            schema_version: 2,
            active_project_id: 7,
            inspector_visible: true,
            projects: vec![PersistedProject {
                terminal_workspace: false,
                id: 7,
                name: "legacy".into(),
                root: "/tmp".into(),
                git_root: None,
                active_tab_id: terminal.id,
                inspector_mode: InspectorMode::Files,
                inspector_intent: Some(InspectorIntent::Open),
                preferred_inspector_fraction: default_inspector_fraction(),
                inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
                inspector_context: PersistedInspectorContext::default(),
                files: PersistedFiles::default(),
                git: PersistedGit::default(),
                agent_sessions: PersistedAgentSessionsPresentation::default(),
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: None,
                tabs: vec![terminal.clone()],
            }],
        };

        let migrated = migrate_workspace_v2(workspace).unwrap();
        assert_eq!(migrated.schema_version, WORKSPACE_SCHEMA_VERSION);
        let workbench = migrated.projects[0].workbench.as_ref().unwrap();
        assert_eq!(workbench.primary_general_pane_id, WorkspacePaneId(1));
        assert_eq!(workbench.active_pane_id, WorkspacePaneId(1));
        assert_eq!(
            workbench.general_layout,
            PersistedLayoutNode::Leaf(WorkspacePaneId(1))
        );
        assert_eq!(workbench.panes.len(), 1);
        assert_eq!(
            workbench.panes[0].tabs[0].content,
            PersistedWorkspaceTab::Terminal(terminal)
        );
        migrated.validate().unwrap();
    }

    #[test]
    fn version_three_workspace_promotes_pane_one_as_schema_four_primary() {
        let terminal = PersistedTerminalTab {
            id: 9,
            title: "shell".into(),
            working_directory: "/tmp".into(),
        };
        let mut next_workspace_tab_id = 1;
        let workbench = primary_workbench_from_legacy_tabs(
            std::slice::from_ref(&terminal),
            terminal.id,
            &mut next_workspace_tab_id,
        )
        .unwrap();
        let workspace = PersistedWorkspace {
            schema_version: 3,
            active_project_id: 7,
            inspector_visible: true,
            projects: vec![PersistedProject {
                terminal_workspace: false,
                id: 7,
                name: "legacy".into(),
                root: "/tmp".into(),
                git_root: None,
                active_tab_id: terminal.id,
                inspector_mode: InspectorMode::Files,
                inspector_intent: Some(InspectorIntent::Open),
                preferred_inspector_fraction: default_inspector_fraction(),
                inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
                inspector_context: PersistedInspectorContext::default(),
                files: PersistedFiles::default(),
                git: PersistedGit::default(),
                agent_sessions: PersistedAgentSessionsPresentation::default(),
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: Some(workbench),
                tabs: vec![terminal],
            }],
        };

        let migrated = migrate_workspace_v3(workspace).unwrap();

        assert_eq!(migrated.schema_version, WORKSPACE_SCHEMA_VERSION);
        assert_eq!(
            migrated.projects[0]
                .workbench
                .as_ref()
                .unwrap()
                .primary_general_pane_id,
            WorkspacePaneId(1)
        );
        migrated.validate().unwrap();
    }

    #[test]
    fn version_four_workspace_migrates_to_optional_active_tabs() {
        let terminal = PersistedTerminalTab {
            id: 9,
            title: "shell".into(),
            working_directory: "/tmp".into(),
        };
        let mut next_workspace_tab_id = 1;
        let workbench = primary_workbench_from_legacy_tabs(
            std::slice::from_ref(&terminal),
            terminal.id,
            &mut next_workspace_tab_id,
        )
        .unwrap();
        let workspace = PersistedWorkspace {
            schema_version: 4,
            active_project_id: 7,
            inspector_visible: true,
            projects: vec![PersistedProject {
                terminal_workspace: false,
                id: 7,
                name: "schema-four".into(),
                root: "/tmp".into(),
                git_root: None,
                active_tab_id: terminal.id,
                inspector_mode: InspectorMode::Files,
                inspector_intent: Some(InspectorIntent::Open),
                preferred_inspector_fraction: default_inspector_fraction(),
                inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
                inspector_context: PersistedInspectorContext::default(),
                files: PersistedFiles::default(),
                git: PersistedGit::default(),
                agent_sessions: PersistedAgentSessionsPresentation::default(),
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: Some(workbench),
                tabs: vec![terminal],
            }],
        };

        let migrated = migrate_workspace_v4(workspace).unwrap();
        assert_eq!(migrated.schema_version, WORKSPACE_SCHEMA_VERSION);
        assert!(
            migrated.projects[0].workbench.as_ref().unwrap().panes[0]
                .active_tab_id
                .is_some()
        );
        migrated.validate().unwrap();
    }

    #[test]
    fn zero_tab_workspace_round_trips_with_no_active_tab_or_terminal() {
        let root = tempfile::tempdir().unwrap();
        let paths = CandidatePaths::for_config_dir(root.path().join("state"));
        paths.ensure().unwrap();
        let pane_id = WorkspacePaneId(1);
        let workspace = PersistedWorkspace {
            schema_version: WORKSPACE_SCHEMA_VERSION,
            active_project_id: 1,
            inspector_visible: true,
            projects: vec![PersistedProject {
                terminal_workspace: false,
                id: 1,
                name: "empty".into(),
                root: root.path().into(),
                git_root: None,
                active_tab_id: 0,
                inspector_mode: InspectorMode::Files,
                inspector_intent: Some(InspectorIntent::Open),
                preferred_inspector_fraction: default_inspector_fraction(),
                inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
                inspector_context: PersistedInspectorContext::default(),
                files: PersistedFiles::default(),
                git: PersistedGit::default(),
                agent_sessions: PersistedAgentSessionsPresentation::default(),
                inspector_previews: PersistedInspectorPreviews::default(),
                workbench: Some(PersistedProjectWorkbench {
                    primary_general_pane_id: pane_id,
                    general_layout: PersistedLayoutNode::Leaf(pane_id),
                    active_pane_id: pane_id,
                    panes: vec![PersistedGeneralPane {
                        id: pane_id,
                        active_tab_id: None,
                        tabs: Vec::new(),
                    }],
                }),
                tabs: Vec::new(),
            }],
        };

        workspace.validate().unwrap();
        save_workspace(&paths, &workspace).unwrap();
        let restored: PersistedWorkspace =
            serde_json::from_str(&fs::read_to_string(paths.workspace_file).unwrap()).unwrap();
        assert_eq!(restored, workspace);
        restored.validate().unwrap();
    }

    #[test]
    fn workspace_defaults_additive_git_fields() {
        let workspace: PersistedWorkspace = serde_json::from_value(serde_json::json!({
            "schema_version": WORKSPACE_SCHEMA_VERSION,
            "active_project_id": 1,
            "inspector_visible": true,
            "projects": [{
                "id": 1,
                "name": "legacy",
                "root": "/tmp",
                "git_root": null,
                "active_tab_id": 2,
                "inspector_mode": "Files",
                "tabs": [{
                    "id": 2,
                    "title": "shell",
                    "working_directory": "/tmp"
                }]
            }]
        }))
        .unwrap();
        assert_eq!(workspace.projects[0].git, PersistedGit::default());
        assert!(workspace.projects[0].files.buffer_states.is_empty());
        assert_eq!(
            workspace.projects[0].preferred_inspector_fraction,
            default_inspector_fraction()
        );
    }

    #[test]
    fn file_buffer_presentation_defaults_and_round_trips() {
        let legacy: PersistedBufferState = serde_json::from_value(serde_json::json!({
            "path": "/tmp/README.md"
        }))
        .unwrap();
        assert!(legacy.wrap);
        assert_eq!(legacy.markdown_presentation, MarkdownPresentation::Raw);
        assert_eq!(legacy.markdown_preview_scroll, 0.0);

        let preview = PersistedBufferState {
            path: PathBuf::from("/tmp/README.md"),
            wrap: false,
            markdown_presentation: MarkdownPresentation::Preview,
            markdown_preview_scroll: 0.75,
            language_override: None,
        };
        let restored: PersistedBufferState =
            serde_json::from_value(serde_json::to_value(&preview).unwrap()).unwrap();
        assert_eq!(restored, preview);
    }

    #[test]
    fn invalid_duplicate_ids_are_rejected() {
        let duplicate_terminal_tabs = vec![
            PersistedTerminalTab {
                id: 2,
                title: "one".into(),
                working_directory: "/tmp".into(),
            },
            PersistedTerminalTab {
                id: 2,
                title: "two".into(),
                working_directory: "/tmp".into(),
            },
        ];
        let mut workbench =
            primary_workbench_from_legacy_tabs(&duplicate_terminal_tabs, 2, &mut 1).unwrap();
        workbench.panes[0].tabs[1].id = WorkspaceTabId(2);
        let project = PersistedProject {
            terminal_workspace: false,
            id: 1,
            name: "test".into(),
            root: "/tmp".into(),
            git_root: None,
            active_tab_id: 2,
            inspector_mode: InspectorMode::Files,
            inspector_intent: None,
            preferred_inspector_fraction: default_inspector_fraction(),
            inspector_utility_intent: InspectorUtilityIntent::FollowInspector,
            inspector_context: PersistedInspectorContext::default(),
            files: PersistedFiles::default(),
            git: PersistedGit::default(),
            agent_sessions: PersistedAgentSessionsPresentation::default(),
            inspector_previews: PersistedInspectorPreviews::default(),
            workbench: Some(workbench),
            tabs: duplicate_terminal_tabs,
        };
        let workspace = PersistedWorkspace {
            schema_version: WORKSPACE_SCHEMA_VERSION,
            active_project_id: 1,
            inspector_visible: true,
            projects: vec![project],
        };
        assert!(workspace.validate().is_err());
    }

    #[test]
    fn invalid_json_is_preserved_as_a_timestamped_backup() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("workspace.json");
        fs::write(&path, "{not json").unwrap();
        let mut warnings = Vec::new();
        assert!(load_json::<PersistedWorkspace>(&path, &mut warnings).is_none());
        assert!(!path.exists());
        assert!(fs::read_dir(root.path()).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("workspace.invalid-")
        }));
        assert!(!warnings.is_empty());
    }

    #[test]
    fn legacy_import_is_read_only_and_skips_unavailable_projects() {
        let candidate = tempfile::tempdir().unwrap();
        let legacy = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let config_path = legacy.path().join("config.json");
        let workspace_path = legacy.path().join("session.json");
        let config_json = r#"{"shell":"/bin/zsh","theme":"Catppuccin Frappe","font_size":16}"#;
        let workspace_json = serde_json::json!({
            "active_project": 0,
            "projects": [
                {
                    "id": 7,
                    "name": "valid",
                    "root_dir": project.path(),
                    "active_tab": 0,
                    "tabs": [{
                        "title": "shell",
                        "panes": [{"working_directory": project.path()}]
                    }]
                },
                {
                    "id": 8,
                    "name": "missing",
                    "root_dir": legacy.path().join("missing"),
                    "tabs": []
                }
            ]
        });
        fs::write(&config_path, config_json).unwrap();
        fs::write(&workspace_path, workspace_json.to_string()).unwrap();
        let config_before = fs::read(&config_path).unwrap();
        let workspace_before = fs::read(&workspace_path).unwrap();
        let paths = CandidatePaths {
            config_dir: candidate.path().to_path_buf(),
            config_file: candidate.path().join("config.json"),
            workspace_file: candidate.path().join("workspace.json"),
            themes_dir: candidate.path().join("themes"),
            preview_config_dir: None,
            legacy_config_file: Some(config_path.clone()),
            legacy_workspace_file: Some(workspace_path.clone()),
            persistence_blocked: false,
        };

        let import = read_legacy(&paths);
        assert_eq!(import.config.font_size, 16.0);
        let workspace = import.workspace.unwrap();
        assert_eq!(workspace.projects.len(), 1);
        assert_eq!(workspace.projects[0].id, 7);
        assert_eq!(fs::read(config_path).unwrap(), config_before);
        assert_eq!(fs::read(workspace_path).unwrap(), workspace_before);
        assert!(!paths.workspace_file.exists());
    }

    #[test]
    fn schema_five_migrates_additively_to_current_workspace_schema() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = migration_workspace(root.path());
        workspace.schema_version = 5;
        let migrated = migrate_workspace_v5(workspace).unwrap();
        assert_eq!(migrated.schema_version, WORKSPACE_SCHEMA_VERSION);
        assert!(migrated.projects[0].inspector_previews.views.is_empty());
        assert!(
            migrated.projects[0]
                .workbench
                .as_ref()
                .unwrap()
                .panes
                .iter()
                .all(|pane| pane
                    .tabs
                    .iter()
                    .all(|tab| !matches!(&tab.content, PersistedWorkspaceTab::Preview(_))))
        );
        migrated.validate().unwrap();
    }

    #[test]
    fn schema_six_migrates_additively_to_language_schema_seven() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = migration_workspace(root.path());
        workspace.schema_version = 6;
        let migrated = migrate_workspace_v6(workspace).unwrap();
        assert_eq!(migrated.schema_version, 7);
        assert!(
            migrated
                .projects
                .iter()
                .flat_map(|project| &project.files.buffer_states)
                .all(|buffer| buffer.language_override.is_none())
        );
        migrated.validate().unwrap();
    }
}
