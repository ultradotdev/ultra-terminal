use std::cell::Cell;
#[cfg(test)]
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use futures::SinkExt;
use iced::{
    Alignment, Element, Length, Padding, Point, Rectangle, Size, Subscription, Task, Theme, Vector,
    event, keyboard, mouse, time, window,
};
use ultra_terminal_core::{
    TerminalCellPoint, TerminalEvent, TerminalInput, TerminalModifiers, TerminalMouseButton,
    TerminalMouseEvent, TerminalMouseEventKind, TerminalMouseMode, TerminalSnapshot,
};

use crate::agents::{
    AgentLaunchSpec, AgentProviderError, AgentProviderId, AgentProviderRegistry,
    AgentRepositoryContext, AgentRuntimeEnvironmentSnapshot, AgentSessionKey, AgentSessionRecord,
    resolve_login_shell_environment,
};
use crate::documents::EditorViewId;
use crate::files::{
    CloseDecision, ExternalConflict, ExternalDecision, FileError, FileIndexStatus, FileOperation,
    FileOperationResult, MarkdownPresentation, PendingFileOperation, SaveOutcome,
};
use crate::fixture::{
    EDITOR_DOCUMENT_VIEWS_README, EDITOR_DOCUMENT_VIEWS_SOURCE, FixtureInspector, FixtureSurface,
    FixtureWorkspacePaneKind, LaunchMode, WorkbenchPreviewScenario,
};
use crate::git::{
    DiffHunk, DiffLine, DiffLineKind, DiffSource, GitAction, GitActionResult, GitConfirmation,
    GitDiff, GitMutation, GitMutationResult, GitSnapshot, LineRange,
};
use crate::language::{LanguageDefinition, LanguageRegistry, LanguageSelection};
#[cfg(target_os = "macos")]
use crate::macos_window::{MacWindowChrome, MacWindowChromeReport};
use crate::persistence::{
    CandidateConfig, CandidatePaths, LogicalPoint, LogicalSize, PersistedFilesContext,
    PersistedGeneralPane, PersistedGit, PersistedGitContext, PersistedInspectorContext,
    PersistedProject, PersistedProjectWorkbench, PersistedTerminalTab, PersistedWindowState,
    PersistedWorkspace, PersistedWorkspaceTab, PersistedWorkspaceTabEntry, StartupState,
    TerminalMouseBypassModifier, TerminalScrollDirection,
};
use crate::preview::{PreviewGeneration, PreviewLocation, PreviewNativeEvent, PreviewViewId};
use crate::terminal_canvas::{TerminalCanvas, TerminalCanvasMessage};
use crate::terminal_input;
use crate::ui::anchored_popover::AnchoredPopover;
use crate::ui::code_surface::{
    AnnotationBlock, AnnotationTone, CodeAnnotation, CodeSurface, CodeSurfaceConfig,
    CodeSurfaceMode, DiffHunkActions, DiffViewer, GitChangeKind, LineNumberMode, SyntaxId,
    WrapMode,
};
use crate::ui::controls;
use crate::ui::controls::ActionKind;
use crate::ui::focus::{FocusAddress, FocusController, FocusTarget};
use crate::ui::icons::{self, Icon};
use crate::ui::layout::{
    HoverRevealTransition, InspectorIntent, InspectorUtilityIntent, InspectorUtilityPresentation,
    InspectorUtilityReveal, InspectorUtilityRevealState, PanelPresentation, ProjectRailIntent,
    ProjectRailPresentation, ProjectRailReveal, ProjectRailRevealState, ShellLayout, WindowMetrics,
};
use crate::ui::menus::ProjectRowMenu;
use crate::ui::metrics::{self, Metrics, Typography, UiDensity};
use crate::ui::motion::{SlideMotion, ToggleMotion, system_reduced_motion};
use crate::ui::pane_frame::PaneFrameContent;
use crate::ui::primitives::{
    self, BorderRole, ContentAlignment, DrawerEdge, EmbeddedActionRole, OverlayHost, PaddingRole,
    RadiusRole, SurfaceStyle, SurfaceTone, TextTone, UiContext,
};
use crate::ui::tab_strip::{
    AdaptiveTabBarPlan, PaneTabKind, PaneTabPresentation, PaneTabStripAction, TabNavigator,
    TabNavigatorItem, TabNavigatorSection, WorkbenchHeader, pane_tab_scroll_id,
};
use crate::ui::workbench_shell::{
    BoundaryInteraction, ForegroundOverlayPolicy, ForegroundSlot, GlobalOverlaySlots,
    ProjectNavigationSlots, ProjectWorkbenchSlots, ResizeBoundaryState, ShellPolicy,
    ShellPresentationSnapshot, StructuralBoundary, StructuralBoundaryId, StructuralBoundaryRole,
    TopEdgePaneHeader, WorkbenchBaseSlots, WorkbenchFramePlan, WorkbenchShellRegionPlan,
    WorkbenchShellSlots, WorkbenchTopChromeSlots,
};
use crate::ui::workspace_grid::{
    PaneHeaderPlacement, PaneMinimum, WorkspaceGrid, WorkspaceRegionPlan,
};
use crate::window_state::{
    CompletedGeometrySample, GeometrySamplePart, GeometrySamplePurpose, WindowStateController,
};
use crate::workspace::{
    AgentRuntimeScope, AgentRuntimeState, AgentSessionDetailsProjection, AgentSessionStatus,
    AgentSessionTarget, AgentTabScope, EditorViewScope, InspectorContextRuntime, InspectorMode,
    InspectorScopeSource, InspectorWorkspace, InspectorWorkspaceScope, PaneCloseRisk, PaneScope,
    PaneWorkspaceMessage, PaneWorkspaceScope, PreparedProjectRoot, PrimaryEditorPersistenceAdapter,
    Project, ProjectId, ProjectRootRuntime, PtyTabScope, RootGeneration, ScopedTerminalMouseEvent,
    SplitAxis, SplitPlacement, TabId, TabTransferRequest, TerminalGeometry,
    TerminalMotionQueueResult, TerminalPointerCapture, TerminalPointerCaptureKind,
    TerminalRuntimeScope, TerminalTabScope, WorkspacePane, WorkspacePaneId, WorkspaceSplitAddress,
    WorkspaceTab, WorkspaceTabId,
};
use crate::{font, palette, persistence, workspace};

#[derive(Clone, Copy)]
enum PaneFocusTarget {
    Terminal(TerminalTabScope),
    Editor(EditorViewScope),
    Agent(AgentTabScope),
    Preview(PaneWorkspaceScope, PreviewViewId),
}

impl PaneFocusTarget {
    fn from_tab(scope: PaneWorkspaceScope, entry: &workspace::WorkspaceTabEntry) -> Self {
        match &entry.content {
            WorkspaceTab::Terminal(tab) => Self::Terminal(TerminalTabScope {
                workspace: scope,
                tab_id: tab.id,
            }),
            WorkspaceTab::Editor(view_id) => Self::Editor(EditorViewScope {
                project_id: scope.project_id,
                pane_id: scope.pane_id,
                view_id: *view_id,
            }),
            WorkspaceTab::Agent(tab) => Self::Agent(AgentTabScope {
                workspace: scope,
                workspace_tab_id: entry.id,
                agent_tab_id: tab.id,
            }),
            WorkspaceTab::Preview(view_id) => Self::Preview(scope, *view_id),
        }
    }
}

pub(crate) mod commands;
mod compatibility;
mod controllers;
mod effects;
mod helpers;
mod latency;
mod messages;
mod routing;
mod shell_compatibility;
mod subscriptions;
mod shell_config;
mod terminal_tools;
mod tour;
pub(crate) use tour::Action as TourAction;
mod views;

use effects::*;
use helpers::*;

use commands::*;
use controllers::capture::CaptureController;
use controllers::design_lab::DesignLabController;
use controllers::preferences::{PreferencesCategory, PreferencesController};
use controllers::shell::{
    ConfirmationAvailability, ConfirmationSurface, ForegroundView, Notification, NotificationKind,
    OverlayState, ProjectPickerEntry, ProjectPickerGeneration, ShellController, ShellForeground,
    WorkbenchShell,
};
use controllers::window::WindowController;
use controllers::workbench::{
    PaneCommandRoute, PaneTabDrag, PaneTabDragSource, PaneTabDropDestination, PaneTabDropTarget,
    PendingProjectAction, QuickOpenDestination, WorkbenchController,
    resolve_quick_open_destination,
};
pub(crate) use messages::{
    AgentSessionsMessage, CaptureMessage, DesignLabMessage, EditorViewMessage,
    InspectorUtilityMessage, InspectorWorkspaceMessage, Message, NativeContextMenuTarget,
    PreferencesMessage, ShellMessage, WindowMessage, WorkbenchMessage,
};

static STARTUP: OnceLock<StartupState> = OnceLock::new();
static LAUNCH_MODE: OnceLock<LaunchMode> = OnceLock::new();

fn language_selector_input_id(view_id: EditorViewId) -> iced::widget::Id {
    iced::widget::Id::from(format!("editor-language-selector-{}", view_id.0))
}

fn inspector_split_release_event(
    event: iced::Event,
    _status: event::Status,
    _window: window::Id,
) -> Option<Message> {
    matches!(
        event,
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    )
    .then_some(Message::InspectorSplitEnded)
}

fn pane_interaction_release_event(
    event: iced::Event,
    _status: event::Status,
    _window: window::Id,
) -> Option<Message> {
    matches!(
        event,
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    )
    .then_some(Message::Workbench(WorkbenchMessage::PaneSplitResizeEnded))
}

fn pane_tab_drag_event(
    event: iced::Event,
    _status: event::Status,
    _window: window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::Workbench(
            WorkbenchMessage::PaneTabDragMoved(position),
        )),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::Workbench(WorkbenchMessage::PaneTabDragReleased))
        }
        _ => None,
    }
}

fn workspace_preview_editor_activates(event: &iced_code_editor::Message) -> bool {
    matches!(
        event,
        iced_code_editor::Message::MouseClick(..) | iced_code_editor::Message::CanvasFocusGained
    )
}

fn pane_activation_preserves_child_focus(address: FocusAddress, scope: PaneScope) -> bool {
    if address.scope != Some(scope) {
        return false;
    }

    match address.target {
        FocusTarget::Terminal => address.terminal_tab_id.is_some(),
        FocusTarget::Agent => address.agent_tab_id.is_some(),
        FocusTarget::Editor => address.editor_view_id.is_some(),
        FocusTarget::Preview | FocusTarget::PreviewLocation => address.preview_view_id.is_some(),
        FocusTarget::Inspector | FocusTarget::InspectorUtility => true,
        FocusTarget::Pane => address.editor_view_id.is_some(),
        FocusTarget::Preferences
        | FocusTarget::QuickOpen
        | FocusTarget::LanguageSelector
        | FocusTarget::ProjectPicker
        | FocusTarget::CommandPalette
        | FocusTarget::ProjectMenu
        | FocusTarget::Dialog => false,
    }
}

pub fn run() -> iced::Result {
    let launch_mode = LaunchMode::from_args().unwrap_or(LaunchMode::Normal);
    let startup =
        if let LaunchMode::UiFixture {
            root,
            workbench_scenario: Some(WorkbenchPreviewScenario::StableReleaseProductization),
        } = &launch_mode
        {
            let mut startup_warnings = Vec::new();
            if let Err(error) = crate::fixture::prepare_stable_release_productization(root) {
                startup_warnings.push(error.to_string());
            }
            let scenario = std::env::var("ULTRA_GATE_E_MIGRATION_SCENARIO")
                .unwrap_or_else(|_| "preview-only".into());
            let migration_root = root.join("migration").join(&scenario);
            let (stable, preview) = if scenario == "legacy-only" {
                (migration_root.clone(), None)
            } else {
                (
                    migration_root.join("stable"),
                    Some(migration_root.join("preview")),
                )
            };
            let mut startup = persistence::load_startup_from(
                CandidatePaths::with_migration_sources(stable.clone(), preview, Some(stable)),
            );
            startup.warnings.splice(0..0, startup_warnings);
            startup
        } else if let LaunchMode::UiFixture {
            root,
            workbench_scenario: Some(WorkbenchPreviewScenario::PreferencesCommandConfiguration),
        } = &launch_mode
        {
            let mut startup_warnings = Vec::new();
            if let Err(error) = crate::fixture::prepare_preferences_command_configuration(
                root,
                crate::fixture::requested_theme().as_deref(),
            ) {
                startup_warnings.push(error.to_string());
            }
            let mut startup = persistence::load_startup_from(CandidatePaths::for_config_dir(
                root.join("config-home"),
            ));
            startup.warnings.splice(0..0, startup_warnings);
            startup
        } else if launch_mode.allows_fixture_workspace_persistence() {
            // This narrowly scoped fixture uses an explicit isolated config root
            // and exists to exercise the production workspace persistence path.
            persistence::load_startup_from(CandidatePaths::discover())
        } else if launch_mode.is_fixture() {
            StartupState {
                paths: CandidatePaths::discover(),
                config: CandidateConfig::default(),
                workspace: None,
                first_launch: false,
                legacy_available: false,
                migration_outcome: persistence::ProductMigrationOutcome::Defaults,
                migration_failure: None,
                warnings: Vec::new(),
            }
        } else {
            persistence::load_startup()
        };
    for warning in palette::initialize(&startup.config.theme, &startup.paths.themes_dir) {
        eprintln!("Theme warning: {warning}");
    }
    eprintln!(
        "{} {} ({}, macOS {}+, {}, {}) state: {:?}",
        crate::product::NAME,
        crate::product::VERSION,
        crate::product::BUNDLE_IDENTIFIER,
        crate::product::MINIMUM_MACOS_VERSION,
        crate::product::RELEASE_TARGET,
        crate::product::RELEASE_ARCHITECTURE,
        startup.migration_outcome,
    );
    let _ = LAUNCH_MODE.set(launch_mode.clone());
    let initial_window_state = startup.config.window.validated();
    let configured_font_family = startup.config.font_family.clone();
    let _ = STARTUP.set(startup);
    let loaded_font = font::load(&configured_font_family);
    eprintln!("Font: {}", loaded_font.label);
    let initial_size = initial_window_size(initial_window_state);
    let mut window_settings = window::Settings {
        size: initial_size,
        position: initial_window_position(initial_window_state, &launch_mode),
        maximized: !launch_mode.is_fixture()
            && !initial_window_state.fullscreen
            && initial_window_state.maximized,
        fullscreen: !launch_mode.is_fixture() && initial_window_state.fullscreen,
        min_size: Some(Size::new(1200.0, 640.0)),
        ..window::Settings::default()
    };
    #[cfg(target_os = "macos")]
    {
        window_settings.platform_specific.title_hidden = true;
        window_settings.platform_specific.titlebar_transparent = true;
        window_settings.platform_specific.fullsize_content_view = true;
    }
    let mut application = iced::application(App::boot, App::update, App::view)
        .executor::<CompactExecutor>()
        .title(app_title)
        .theme(app_theme)
        .subscription(App::subscription)
        .window(window_settings)
        .exit_on_close_request(false);
    if let Some(bytes) = loaded_font.bytes {
        application = application.font(bytes);
    }
    application = application.font(icons::FONT_BYTES);
    application.run()
}

/// iced's default tokio runtime starts one async worker per CPU core. This
/// app's async work is light (timers and short tasks); anything that blocks
/// runs on tokio's on-demand blocking pool. Two workers are plenty.
struct CompactExecutor(tokio::runtime::Runtime);

impl iced::Executor for CompactExecutor {
    fn new() -> Result<Self, futures::io::Error> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ultra-async")
            .enable_all()
            .build()
            .map(Self)
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        let _ = self.0.spawn(future);
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.0.enter();
        f()
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.0.block_on(future)
    }
}

pub(crate) struct App {
    paths: CandidatePaths,
    config: CandidateConfig,
    launch_mode: LaunchMode,
    window: WindowController,
    shell: ShellController,
    workbench: WorkbenchController,
    focus: FocusController,
    preferences: PreferencesController,
    capture: CaptureController,
    design_lab: DesignLabController,
}

impl App {
    fn boot() -> (Self, Task<Message>) {
        let startup = STARTUP
            .get()
            .cloned()
            .unwrap_or_else(persistence::load_startup);
        let launch_mode = LAUNCH_MODE
            .get()
            .cloned()
            .unwrap_or_else(|| LaunchMode::from_args().unwrap_or(LaunchMode::Normal));
        Self::boot_from(startup, launch_mode, system_reduced_motion())
    }

    fn boot_from(
        startup: persistence::StartupState,
        launch_mode: LaunchMode,
        reduced_motion: bool,
    ) -> (Self, Task<Message>) {
        let initial_size = initial_window_size(startup.config.window.validated());
        let font_size = configured_font_size()
            .unwrap_or(startup.config.font_size)
            .clamp(Metrics::FONT_SIZE_MIN, Metrics::FONT_SIZE_MAX);
        let project_rail_intent = startup.config.project_rail_intent;
        metrics::set_density(startup.config.ui_density);
        let font_metrics = font::terminal_metrics();
        let (theme_names, theme_warnings) = palette::theme_names(&startup.paths.themes_dir);
        let custom_theme_names = palette::custom_theme_names(&startup.paths.themes_dir);
        let startup_status = startup
            .warnings
            .iter()
            .cloned()
            .chain(theme_warnings)
            .collect::<Vec<_>>()
            .join("  ");
        let scrollback_draft = startup.config.scrollback.to_string();
        let project_rail_width_draft = format!("{:.0}", startup.config.project_rail_width_px);
        let project_rail_auto_hide_draft =
            startup.config.project_rail_auto_hide_delay_ms.to_string();
        let inspector_utility_auto_hide_draft = startup
            .config
            .inspector_utility_auto_hide_delay_ms
            .to_string();
        let inspector_utility_auto_hide_width_draft =
            format!("{:.0}", startup.config.inspector_utility_auto_hide_width_px);
        let command_palette_visible_rows_draft =
            startup.config.command_palette_visible_rows.to_string();
        let recovery_notice =
            !launch_mode.is_fixture() && crate::recovery::available(&startup.paths.config_dir);
        let offer_tour = startup.first_launch
            && !startup.legacy_available
            && matches!(launch_mode, LaunchMode::Normal | LaunchMode::Project(_));
        let mut app = Self {
            paths: startup.paths.clone(),
            config: startup.config,
            launch_mode: launch_mode.clone(),
            window: WindowController {
                pending_close: None,
                closing_after_geometry_sample: None,
                state: WindowStateController::default(),
                preview_window_id: None,
                #[cfg(target_os = "macos")]
                native_chrome_refresh_due: None,
                last_reported_size: initial_size,
                backing_scale: 1.0,
                focused: false,
            },
            shell: ShellController {
                tour: None,
                state: WorkbenchShell::new(
                    project_rail_intent,
                    reduced_motion,
                    matches!(launch_mode, LaunchMode::DesignLab),
                    startup_status,
                ),
                git_commit_body_editor: iced::widget::text_editor::Content::new(),
                product_migration_failure: startup.migration_failure,
                product_migration_start_fresh_confirmation: false,
            },
            workbench: WorkbenchController {
                last_notice: None,
                terminal_find: None,
                pending_paste: None,
                recovery_notice,
                command_registry: CommandRegistry::new(),
                agent_providers: AgentProviderRegistry::with_builtins(persistence::home_directory()),
                live_agent_sessions: HashMap::new(),
                pending_agent_close: None,
                pending_pane_close: None,
                pending_website_data_clear: false,
                pane_tab_drag: None,
                pane_tab_pointer: None,
                pane_tab_viewport_offsets: HashMap::new(),
                inspector_tab_viewport_offsets: HashMap::new(),
                pane_split_hovered: None,
                pane_split_drag: None,
                grids: HashMap::new(),
                preview_grid: None,
                preview_active: None,
                native_preview_projection: Vec::new(),
                preview_snapshots: HashMap::new(),
                live_frame_size: Cell::new(initial_size),
                persistence_due: None,
                pending_legacy_import: startup.first_launch
                    && startup.legacy_available
                    && matches!(launch_mode, LaunchMode::Normal),
                pending_project_action: None,
                projects: Vec::new(),
                active_project: 0,
                next_project_id: 1,
                next_tab_id: 1,
                pending_project_close: None,
                keyboard_modifiers: keyboard::Modifiers::default(),
                forwarded_terminal_key_presses: HashMap::new(),
                host_owned_key_presses: HashSet::new(),
                cursor_visible: true,
                cursor_blink_activity_at: Instant::now(),
                cursor_blink_resting: false,
                font_size,
                cell_width: font_size * font_metrics.advance_ratio,
                row_height: font_size * font_metrics.line_ratio,
            },
            focus: FocusController::default(),
            preferences: PreferencesController {
                shell_config:shell_config::State::new(startup.paths.config_dir),
                category: PreferencesCategory::General,
                theme_names,
                custom_theme_names,
                pending_theme_import: None,
                font_family_names: font::installed_monospaced_families(),
                font_load_generation: 0,
                font_loading: None,
                keybinding_query: String::new(),
                recording_command: None,
                pending_shortcut: None,
                shortcut_error: None,
                reset_all_requested: false,
                font_size_draft: format!("{font_size:.0}"),
                scrollback_draft,
                project_rail_width_draft,
                project_rail_auto_hide_draft,
                inspector_utility_auto_hide_draft,
                inspector_utility_auto_hide_width_draft,
                command_palette_visible_rows_draft,
                numeric_draft_generation: 0,
                dirty_numeric_drafts: 0,
            },
            capture: CaptureController {
                latency: latency::Probe::new(&launch_mode),
                path: std::env::var_os("ULTRA_ICED_CAPTURE_PATH").map(PathBuf::from),
                ticks: 0,
            },
            design_lab: DesignLabController {
                text: "Editable value".to_owned(),
                editor: design_lab_editor(),
                markdown: crate::ui::markdown_preview::MarkdownPreview::parse(
                    "# Markdown Preview\n\nProportional prose with highlighted code:\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n",
                ),
                diff: design_lab_diff(),
                files_mode_selected: true,
            },
        };
        if let LaunchMode::UiFixture {
            root,
            workbench_scenario: Some(scenario),
        } = &launch_mode
            && scenario.is_agent_tabs_candidate()
        {
            if scenario.is_agent_sessions_candidate() {
                app.workbench.agent_providers.clear();
            }
            app.workbench
                .agent_providers
                .register(crate::agents::providers::fixture_mock(
                    root.join(".mock-agent-metadata"),
                    root.join(".mock-agent-cli"),
                ));
            if scenario.is_agent_sessions_candidate() {
                app.workbench.agent_providers.register(
                    crate::agents::providers::fixture_mock_named(
                        "mock-review",
                        "Fixture Review",
                        root.join(".mock-review-metadata"),
                        root.join(".mock-agent-cli"),
                    ),
                );
                app.workbench.agent_providers.register(
                    crate::agents::providers::fixture_mock_named(
                        "mock-unavailable",
                        "Unavailable Fixture",
                        root.join(".mock-unavailable-metadata"),
                        root.join(".missing-agent-cli"),
                    ),
                );
            }
        }
        if let Some(scenario) = launch_mode.workbench_scenario()
            && let Some(layout) = scenario.workspace_grid_layout()
        {
            app.workbench.preview_active = scenario.workspace_grid_initial_pane();
            app.workbench.preview_grid = Some(WorkspaceGrid::new(layout));
        }
        if let Some(scenario) = launch_mode.workbench_scenario() {
            app.shell.state.project_rail_intent =
                if scenario == WorkbenchPreviewScenario::ScalableProjectFiles {
                    ProjectRailIntent::Unpinned
                } else {
                    ProjectRailIntent::Pinned
                };
        }
        app.design_lab
            .editor
            .set_wrap_enabled(app.config.wrap_long_lines);
        if let Some(shell) = launch_mode.fixture_shell() {
            app.config.shell = shell.to_string_lossy().into_owned();
            app.config.default_directory = PathBuf::from("/tmp/ultra-terminal-fixture");
        }
        if let LaunchMode::UiFixture {
            root,
            workbench_scenario: Some(WorkbenchPreviewScenario::FinalCommandAccess),
        } = &launch_mode
        {
            app.config.default_directory = root.join("default-projects");
        }
        let mut boot_tasks = Vec::new();
        if matches!(launch_mode, LaunchMode::Normal) {
            let home = persistence::home_directory();
            let shell = PathBuf::from(&app.config.shell);
            boot_tasks.push(Task::perform(
                resolve_login_shell_environment(home, shell),
                Message::AgentEnvironmentResolved,
            ));
        }
        let restored_persistent_fixture =
            launch_mode.allows_fixture_workspace_persistence() && startup.workspace.is_some();
        if (matches!(launch_mode, LaunchMode::Normal)
            || launch_mode.workbench_scenario()
                == Some(WorkbenchPreviewScenario::StableReleaseProductization)
            || launch_mode.allows_fixture_workspace_persistence())
            && let Some(workspace) = startup.workspace
        {
            boot_tasks.push(app.restore_workspace(workspace));
        }
        if !restored_persistent_fixture {
            match launch_mode.initial_projects() {
                Ok(roots) => {
                    for root in roots {
                        boot_tasks.push(app.open_project(root, true));
                    }
                }
                Err(error) => app.shell.state.status = error.to_string(),
            }
        }
        if !matches!(
            launch_mode,
            LaunchMode::DesignLab
                | LaunchMode::UiFixture {
                    workbench_scenario: Some(_),
                    ..
                }
        ) {
            app.ensure_terminal_workspace();
        }
        if app.workbench.projects.is_empty() {
            let (root, warning) = persistence::default_project_directory(&app.config);
            if let Some(warning) = warning {
                app.shell.state.status = warning;
            }
            boot_tasks.push(app.open_project_with_scope(
                root,
                false,
                InspectorScopeSource::FollowTerminal,
            ));
        }
        if let Some(project_directory) = launch_mode
            .workbench_scenario()
            .and_then(WorkbenchPreviewScenario::project_directory)
            && let Some(index) = app.workbench.projects.iter().position(|project| {
                project.root().file_name().and_then(|name| name.to_str()) == Some(project_directory)
            })
        {
            app.workbench.active_project = index;
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_multi_terminal_workspace_candidate)
            && let Err(error) = app.configure_multi_terminal_workspace_candidate()
        {
            app.shell.state.status = error.to_string();
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_inspector_workspace_ownership_candidate)
        {
            app.configure_inspector_workspace_ownership_candidate();
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_inspector_context_following_candidate)
            && let Err(error) = app.configure_inspector_context_following_candidate()
        {
            app.shell.state.status = error.to_string();
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_editor_document_views_candidate)
            && let Err(error) = app.configure_editor_document_views_candidate()
        {
            app.shell.state.status = error.to_string();
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_comprehensive_command_surfaces_candidate)
        {
            if let Err(error) = app.configure_comprehensive_command_surfaces_candidate() {
                app.shell.state.status = error.to_string();
            }
        } else if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_empty_pane_lifecycle_candidate)
        {
            if let Err(error) = app.configure_empty_pane_lifecycle_candidate() {
                app.shell.state.status = error.to_string();
            }
        } else if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_pane_interaction_lifecycle_candidate)
        {
            match app.configure_pane_interaction_lifecycle_candidate() {
                Ok(task) => boot_tasks.push(task),
                Err(error) => app.shell.state.status = error.to_string(),
            }
        } else if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_preview_tabs_candidate)
        {
            if let Err(error) = app.configure_preview_tabs_candidate() {
                app.shell.state.status = error.to_string();
            }
        } else if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_heterogeneous_pane_tabs_candidate)
            && let Err(error) = app.configure_heterogeneous_pane_tabs_candidate()
        {
            app.shell.state.status = error.to_string();
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_agent_tabs_candidate)
        {
            match app.configure_agent_tabs_candidate() {
                Ok(task) => boot_tasks.push(task),
                Err(error) => app.shell.state.status = error.to_string(),
            }
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_agent_sessions_candidate)
        {
            let project = app.active_project_mut();
            project.set_inspector_intent(InspectorIntent::Open);
            let scope = project.inspector_scope();
            let inspector = project
                .inspector_at_mut(scope)
                .expect("fixture Inspector scope must remain live");
            inspector.mode = InspectorMode::AgentSessions;
            inspector.utility_intent = InspectorUtilityIntent::Visible;
            boot_tasks.push(app.refresh_agent_sessions(scope));
        }
        let fixture_inspector = crate::fixture::requested_inspector().or_else(|| {
            launch_mode
                .workbench_scenario()
                .and_then(WorkbenchPreviewScenario::inspector)
        });
        let files_review_scenario = launch_mode.workbench_scenario().filter(|scenario| {
            matches!(
                scenario,
                WorkbenchPreviewScenario::WorkbenchShellFilesReview
            )
        });
        if let Some(scenario) = files_review_scenario {
            let wrap = app.config.wrap_long_lines;
            let inspector_fraction = crate::fixture::requested_inspector_fraction();
            for project in &mut app.workbench.projects {
                let root = project.root().to_path_buf();
                let project_name = root
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                let Some(files) = scenario.files_for_project(project_name) else {
                    continue;
                };
                project.set_inspector_intent(InspectorIntent::Open);
                let scope = project.inspector_scope();
                project
                    .inspector_at_mut(scope)
                    .expect("fixture Inspector scope must remain live")
                    .mode = InspectorMode::Files;
                if let Some(fraction) = inspector_fraction {
                    project.set_preferred_inspector_fraction(fraction.clamp(
                        Metrics::INSPECTOR_FRACTION_MIN,
                        Metrics::INSPECTOR_FRACTION_MAX,
                    ));
                }
                for relative in files {
                    let path = root.join(relative);
                    if path.is_file() {
                        let _ = project.open_editor_path_from(&root, &path, wrap);
                    }
                }
            }
        } else if let Some(inspector) = fixture_inspector {
            let project = app.active_project_mut();
            project.set_inspector_intent(InspectorIntent::Open);
            let scope = project.inspector_scope();
            let mode = fixture_inspector_mode(inspector, project.git_root().is_some());
            project
                .inspector_at_mut(scope)
                .expect("fixture Inspector scope must remain live")
                .mode = mode;
            if let Some(fraction) = crate::fixture::requested_inspector_fraction() {
                project.set_preferred_inspector_fraction(fraction.clamp(
                    Metrics::INSPECTOR_FRACTION_MIN,
                    Metrics::INSPECTOR_FRACTION_MAX,
                ));
            }
            if inspector == FixtureInspector::Files && app.launch_mode.is_fixture() {
                let root = app.active_project().root().to_path_buf();
                let scenario_files = launch_mode
                    .workbench_scenario()
                    .map(WorkbenchPreviewScenario::files_to_open);
                let files = scenario_files.unwrap_or(&["README.md"]);
                for relative in files {
                    let path = root.join(relative);
                    if path.is_file() {
                        let wrap = app.config.wrap_long_lines;
                        let _ = app
                            .active_project_mut()
                            .open_editor_path_from(&root, &path, wrap);
                    }
                }
            }
        }
        if let Some(scenario) = launch_mode
            .workbench_scenario()
            .filter(|scenario| scenario.is_workspace_grid())
        {
            let root = app.active_project().root().to_path_buf();
            let wrap = app.config.wrap_long_lines;
            for relative in scenario.files_to_open() {
                let path = root.join(relative);
                if path.is_file() {
                    let _ = app
                        .active_project_mut()
                        .open_editor_path_from(&root, &path, wrap);
                }
            }
        }
        match crate::fixture::requested_surface() {
            Some(FixtureSurface::InspectorUtility) => {
                app.routed_inspector_mut().utility_intent = InspectorUtilityIntent::Visible;
                app.inspector_utility_reveal_state_mut()
                    .open(InspectorUtilityReveal::InteractivePreview);
                app.focus.set(FocusTarget::InspectorUtility);
            }
            Some(FixtureSurface::CommandPalette) => {
                app.shell.state.command_palette_open = true;
                app.focus.set(FocusTarget::CommandPalette);
            }
            Some(FixtureSurface::Confirmation) => {
                let path = app.active_project().root().join("UNTRACKED.md");
                let inspector = app.active_project().inspector_scope();
                if let Some(scope) = app.git_mutation_scope(inspector) {
                    app.routed_inspector_mut().git.pending_confirmation =
                        Some(crate::git::GitPendingConfirmation {
                            scope,
                            confirmation: GitConfirmation::DeleteUntrackedFile(path),
                        });
                }
                app.focus.set(FocusTarget::Dialog);
            }
            Some(FixtureSurface::Preferences) => {
                app.shell.state.foreground_view = Some(ForegroundView::Preferences);
                app.focus.set(FocusTarget::Preferences);
            }
            Some(FixtureSurface::Projects) => {
                app.shell
                    .state
                    .project_rail_reveal
                    .open(ProjectRailReveal::HoverPreview);
            }
            Some(FixtureSurface::QuickOpen) => {
                app.routed_inspector_mut().files.quick_open_visible = true;
                let scope = app.active_project().inspector_scope();
                app.capture_inspector_focus_target(FocusTarget::QuickOpen, scope);
            }
            Some(FixtureSurface::ProjectPicker) => {
                boot_tasks.push(app.open_project_picker());
            }
            None => {}
        }
        if launch_mode
            .workbench_scenario()
            .is_some_and(WorkbenchPreviewScenario::is_comprehensive_command_surfaces_candidate)
        {
            app.prepare_command_surface_capture_state();
        }
        if launch_mode.workbench_scenario().is_some_and(|scenario| {
            scenario == WorkbenchPreviewScenario::PreferencesCommandConfiguration
        }) {
            app.prepare_preferences_capture_state();
        }
        app.refresh_shell_layout();
        app.shell
            .state
            .motion
            .project_drawer
            .set_visible(app.shell.state.project_rail_reveal.reveal().is_open());
        let utility_is_overlay = app.inspector_utility_layout().presentation
            == InspectorUtilityPresentation::WorkspaceOverlay;
        app.shell
            .state
            .motion
            .utility_drawer
            .set_visible(utility_is_overlay);
        let layout = app.workbench_layout();
        let project_toggle_on = layout.project_rail != ProjectRailPresentation::Hidden;
        let inspector_toggle_on = layout.inspector == PanelPresentation::Docked;
        let utility_toggle_on = app.inspector_utility_toggle_is_on();
        app.shell.state.motion.snap_toggles(
            project_toggle_on,
            inspector_toggle_on,
            utility_toggle_on,
        );
        if app.shell.product_migration_failure.is_some() || app.confirmation_surface().is_some() {
            app.focus.set(FocusTarget::Dialog);
        } else if app.shell.state.command_palette_open {
            app.focus.set(FocusTarget::CommandPalette);
        } else if app.shell.state.project_picker.open {
            app.focus.set(FocusTarget::ProjectPicker);
        } else if app.routed_inspector().files.quick_open_visible {
            app.focus.set(FocusTarget::QuickOpen);
        } else if app.routed_inspector().utility_intent == InspectorUtilityIntent::Visible
            && utility_is_overlay
        {
            app.focus.set(FocusTarget::InspectorUtility);
        } else if app.active_project().inspector_placement().intent == InspectorIntent::Open {
            app.focus.set(FocusTarget::Inspector);
        }
        let target = app.focus.address().target;
        if target == FocusTarget::Terminal {
            app.focus_visible_general_tab();
        } else if matches!(target, FocusTarget::Inspector | FocusTarget::Editor) {
            app.focus_inspector_content(app.active_project().inspector_scope());
        } else if matches!(
            target,
            FocusTarget::InspectorUtility | FocusTarget::QuickOpen
        ) {
            app.focus
                .set_inspector(target, app.active_project().inspector_scope());
        } else if target == FocusTarget::Dialog
            && matches!(
                app.confirmation_surface(),
                Some(
                    ConfirmationSurface::EditorClose
                        | ConfirmationSurface::FileOverwrite
                        | ConfirmationSurface::DirtyDelete
                        | ConfirmationSurface::FileDelete
                        | ConfirmationSurface::Git
                )
            )
        {
            app.focus
                .set_inspector(target, app.active_project().inspector_scope());
        }
        if app.workbench.recovery_notice {
            app.capture_focus_target(FocusTarget::Dialog);
        }
        app.resize_visible_general_workspaces();
        if offer_tour {
            app.start_tour();
        }
        boot_tasks.push(app.sync_terminal_inspector());
        (app, Task::batch(boot_tasks))
    }
}

#[cfg(test)]
mod tests;
